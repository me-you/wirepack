//! WirePack Schema and the decode limits: single values, timestamps and filled-in defaults

use serde_json::json;
use wirepack::DecodeLimits;
use wirepack::schema::{from_slice_with_limits, to_vec};
use wirepack::schema_dyn::Schema;

#[derive(Debug, Default, PartialEq)]
struct One {
    name: String,
}
wirepack::wirepack_struct!(One { 1 => name: String });

fn bytes(max_bytes: usize) -> DecodeLimits {
    DecodeLimits { max_bytes, ..Default::default() }
}

#[test]
fn single_string_counts_against_the_byte_budget() {
    // Typed structs
    let b = to_vec(&One { name: "abc".into() });
    assert!(from_slice_with_limits::<One>(&b, &bytes(2)).is_err());
    assert_eq!(from_slice_with_limits::<One>(&b, &bytes(3)).unwrap().name, "abc");
    // Run-time schema
    let s = Schema::parse("message One { name: string = 1; }").unwrap();
    let b = s.encode("One", &json!({"name": "abc"})).unwrap();
    assert!(s.decode_with_limits("One", &b, &bytes(2)).is_err());
    assert!(s.decode_with_limits("One", &b, &bytes(3)).is_ok());
}

#[test]
fn single_timestamp_counts_its_formatted_length() {
    let ts = "2026-12-13T12:00:00.123Z"; // stored as an integer, rebuilt as 24 bytes
    let b = to_vec(&One { name: ts.into() });
    assert!(b.len() < ts.len());
    assert!(from_slice_with_limits::<One>(&b, &bytes(ts.len() - 1)).is_err());
    assert_eq!(from_slice_with_limits::<One>(&b, &bytes(ts.len())).unwrap().name, ts);
    let s = Schema::parse("message One { name: string = 1; }").unwrap();
    let b = s.encode("One", &json!({"name": ts})).unwrap();
    assert!(s.decode_with_limits("One", &b, &bytes(ts.len() - 1)).is_err());
    assert_eq!(s.decode_with_limits("One", &b, &bytes(ts.len())).unwrap(), json!({"name": ts}));
}

#[derive(Debug, PartialEq)]
struct Inner {
    name: String,
    n: i32,
}
// A custom default: a missing Inner must come back as this, not as a struct of zero values
impl Default for Inner {
    fn default() -> Self {
        Inner { name: "unnamed".into(), n: 42 }
    }
}
wirepack::wirepack_struct!(Inner { 1 => name: String, 2 => n: i32 });

#[derive(Debug, Default, PartialEq)]
struct Old {}
wirepack::wirepack_struct!(Old {});

#[derive(Debug, Default, PartialEq)]
struct New {
    inner: Inner,
}
wirepack::wirepack_struct!(New { 1 => inner: Inner });

#[test]
fn filled_in_defaults_count_like_decoded_values() {
    // An empty message of the old schema, read with a schema that added a required message field
    let b = to_vec(&Old {});
    let tight = DecodeLimits { max_depth: 1, ..Default::default() };
    assert!(from_slice_with_limits::<New>(&b, &tight).is_err(), "the filled-in message is a nesting level");
    let few = DecodeLimits { max_elements: 1, ..Default::default() };
    assert!(from_slice_with_limits::<New>(&b, &few).is_err(), "the filled-in message counts as a row");
    // Custom defaults are kept: the filled-in Inner is Inner::default()
    let got = from_slice_with_limits::<New>(&b, &DecodeLimits::default()).unwrap();
    assert_eq!(got.inner, Inner { name: "unnamed".into(), n: 42 });
    // Two rows (New and the filled-in Inner). The contract (SPEC.md §5): strings supplied by defaults,
    // custom ones included, are not counted against the byte budget, which bounds the text decoded
    // from the input. So "unnamed" comes back even with max_bytes = 0
    let exact = DecodeLimits { max_depth: 2, max_elements: 2, max_bytes: 0 };
    assert_eq!(from_slice_with_limits::<New>(&b, &exact).unwrap().inner, Inner { name: "unnamed".into(), n: 42 });

    let old = Schema::parse("message Outer { }").unwrap();
    let new = Schema::parse("message Inner { name: string = 1; } message Outer { inner: Inner = 1; }").unwrap();
    let b = old.encode("Outer", &json!({})).unwrap();
    assert!(new.decode_with_limits("Outer", &b, &tight).is_err());
    assert!(new.decode_with_limits("Outer", &b, &few).is_err());
    // Field names come from the schema, not the input: they are not counted as string bytes
    assert_eq!(new.decode_with_limits("Outer", &b, &bytes(0)).unwrap(), json!({"inner": {"name": ""}}));
    let enough = DecodeLimits { max_depth: 2, max_elements: 2, max_bytes: 0 };
    assert!(new.decode_with_limits("Outer", &b, &enough).is_ok());
}

#[derive(Debug, Default, PartialEq)]
struct Num {
    n: i32,
    x: f64,
    s: String,
}
wirepack::wirepack_struct!(Num { 1 => n: i32, 2 => x: f64, 3 => s: String });

#[test]
fn omitted_and_written_values_count_the_same() {
    // A message row counts as one value; the scalar values inside it do not count separately.
    // 0 / 0.0 / "" are omitted by the encoder and filled in by the decoder: same count as written values
    let one = DecodeLimits { max_elements: 1, ..Default::default() };
    for v in [Num::default(), Num { n: 1, x: 1.5, s: "".into() }] {
        assert_eq!(from_slice_with_limits::<Num>(&to_vec(&v), &one).unwrap(), v);
    }
    let s = Schema::parse("message One { n: i32 = 1; x: f64 = 2; }").unwrap();
    for v in [json!({"n": 0, "x": 0.0}), json!({"n": 1, "x": 1.5})] {
        assert!(s.decode_with_limits("One", &s.encode("One", &v).unwrap(), &one).is_ok(), "{v}");
    }
    // Columns of several rows: each row counts once, whatever is omitted
    #[derive(Debug, Default, PartialEq)]
    struct Rows {
        rows: Vec<Num>,
    }
    wirepack::wirepack_struct!(Rows { 1 => rows: Vec<Num> });
    let full = Rows { rows: (0..10).map(|i| Num { n: i, x: i as f64 + 0.5, s: format!("s{i}") }).collect() };
    let zero = Rows { rows: (0..10).map(|_| Num::default()).collect() };
    // 1 (Rows) + 10 (list elements) + 10 (Num rows)
    let lim = DecodeLimits { max_elements: 21, ..Default::default() };
    let less = DecodeLimits { max_elements: 20, ..Default::default() };
    for v in [&full, &zero] {
        let b = to_vec(v);
        assert_eq!(&from_slice_with_limits::<Rows>(&b, &lim).unwrap(), v);
        assert!(from_slice_with_limits::<Rows>(&b, &less).is_err());
    }
}
