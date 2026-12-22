//! Newtype structs and maps with non-string keys through the serde API (`to_vec` → `from_slice`),
//! in every place a value can be stored.

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Debug;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct Id(u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Name(String);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Point {
    x: i32,
    y: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Wrapped(Point);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Maybe(Option<Id>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct List(Vec<Id>);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Target {
    User(Id),
    Group { id: Id },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Color {
    Red,
    Blue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Holder<T> {
    n: u32,
    value: T,
}

fn roundtrip<T: Serialize + DeserializeOwned + PartialEq + Debug>(v: &T) {
    let bytes = wirepack::to_vec(v).unwrap();
    let back: T = wirepack::from_slice(&bytes).unwrap();
    assert_eq!(&back, v);
}

/// On its own, in a struct, in a list (column), in a list of structs (table) and as an optional field
fn everywhere<T: Serialize + DeserializeOwned + PartialEq + Debug + Clone>(values: &[T]) {
    let pick = |i: usize| values[i % values.len()].clone();
    for v in values {
        roundtrip(v);
        roundtrip(&Holder { n: 1, value: v.clone() });
        roundtrip(&vec![v.clone(); 20]);
    }
    roundtrip(&(0..40).map(pick).collect::<Vec<_>>());
    roundtrip(&(0..40).map(|i| Holder { n: i as u32, value: pick(i) }).collect::<Vec<_>>());
    roundtrip(&(0..40).map(|i| Holder { n: i as u32, value: (i % 3 != 0).then(|| pick(i)) }).collect::<Vec<_>>());
}

#[test]
fn newtype_structs() {
    everywhere(&[Id(0), Id(5), Id(u64::MAX)]);
    everywhere(&[Name("a".into()), Name("b".into())]);
    everywhere(&[Wrapped(Point { x: 1, y: None }), Wrapped(Point { x: -2, y: Some(3) })]);
    everywhere(&[List(vec![]), List(vec![Id(1), Id(2)])]);
    everywhere(&[Target::User(Id(1)), Target::Group { id: Id(2) }]);
    roundtrip(&vec![Maybe(None), Maybe(Some(Id(1)))]);
}

/// Few entries (an object) and many entries (a column of keys), with values that form a table or not
fn map_keys<K: Serialize + DeserializeOwned + Ord + Debug + Clone>(keys: impl Iterator<Item = K>) {
    let keys: Vec<K> = keys.collect();
    let few: BTreeMap<K, u32> = keys.iter().take(2).cloned().zip(0..).collect();
    let many: BTreeMap<K, u32> = keys.iter().cloned().zip(0..).collect();
    let structs: BTreeMap<K, Point> = keys.iter().cloned().zip((0..).map(|x| Point { x, y: None })).collect();
    everywhere(&[few, many]);
    roundtrip(&structs);
    roundtrip(&vec![structs; 5]);
}

#[test]
fn maps_with_non_string_keys() {
    map_keys(0..100u8);
    map_keys((0..100u16).map(|i| i * 600));
    map_keys((0..100u32).map(|i| i * 7));
    map_keys((0..100).map(|i| u64::MAX - i));
    map_keys(-50..50i8);
    map_keys((-50..50i16).map(|i| i * 600));
    map_keys((-50..50i32).map(|i| i * 7));
    map_keys([i64::MIN, -1, 0, 1, i64::MAX].into_iter());
    map_keys([false, true].into_iter());
    map_keys('a'..='z');
    map_keys((0..100).map(Id));
    map_keys([Color::Red, Color::Blue].into_iter());
    map_keys((0..100).map(|i| format!("{i}")));
    roundtrip(&(0..100u32).map(|i| (i, i * 2)).collect::<HashMap<_, _>>());
}

#[test]
fn bad_keys_are_errors() {
    for key in ["", "-", "x", "1x", " 1", "1.0", "+1", "01", "-0", "-01", "256"] {
        let bytes = wirepack::encode(&serde_json::json!({ key: 1 }));
        assert!(wirepack::from_slice::<BTreeMap<u8, u8>>(&bytes).is_err(), "u8 key {key:?}");
        assert!(wirepack::from_slice::<BTreeMap<i8, u8>>(&bytes).is_err(), "i8 key {key:?}");
    }
    let negative = wirepack::encode(&serde_json::json!({"-1": 1}));
    assert!(wirepack::from_slice::<BTreeMap<u32, u8>>(&negative).is_err());
    let word = wirepack::encode(&serde_json::json!({"yes": 1}));
    assert!(wirepack::from_slice::<BTreeMap<bool, u8>>(&word).is_err());
}

#[test]
fn arrays_must_have_the_right_length() {
    use serde_json::{Value, json};
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Pair(u8, u8);
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Shape {
        Pair(u8, u8),
    }
    /// Reads `value` on its own, in a list, in a table and in a list inside a table
    fn check<T: DeserializeOwned + Debug>(value: &Value, ok: bool) {
        fn read<T: DeserializeOwned>(v: &Value) -> bool {
            let same_as_json = serde_json::from_value::<T>(v.clone()).is_ok();
            let read = wirepack::from_slice::<T>(&wirepack::encode(v)).is_ok();
            assert_eq!(read, same_as_json, "{v}");
            read
        }
        let list = vec![value.clone(); 30];
        assert_eq!(read::<T>(value), ok, "{value}");
        assert_eq!(read::<Vec<T>>(&json!(list)), ok, "list of {value}");
        let table: Vec<Value> = (0..30).map(|n| json!({"n": n, "value": value})).collect();
        assert_eq!(read::<Vec<Holder<T>>>(&json!(table)), ok, "table of {value}");
        let nested: Vec<Value> = (0..30).map(|n| json!({"n": n, "value": [value, value]})).collect();
        assert_eq!(read::<Vec<Holder<Vec<T>>>>(&json!(nested)), ok, "lists of {value} in a table");
    }
    let cases = [
        (json!([]), false),
        (json!([1]), false),
        (json!([1, 2]), true),
        (json!([1, 2, 3]), false),
        (json!([1, 2, "extra"]), false),
        (json!([1, 2, null]), false),
    ];
    for (array, ok) in cases {
        check::<(u8, u8)>(&array, ok);
        check::<[u8; 2]>(&array, ok);
        check::<Pair>(&array, ok);
        check::<Shape>(&json!({ "Pair": array }), ok);
    }
    // A list of objects (a table) and a list of lists, read as a shorter tuple
    let rows = json!([{"x": 1, "y": 2}, {"x": 3, "y": 4}, {"x": 5, "y": 6}]);
    check::<(Point, Point)>(&rows, false);
    check::<(Point, Point, Point)>(&rows, true);
    check::<(Vec<u8>, Vec<u8>)>(&json!([[1], [2, 3], []]), false);
}

#[test]
fn nested_newtypes() {
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Outer(Middle);
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Middle(Option<Name>);
    everywhere(&[Outer(Middle(Some(Name("a".into())))), Outer(Middle(Some(Name("b".into()))))]);
    roundtrip(&vec![Outer(Middle(None)), Outer(Middle(Some(Name("a".into()))))]);
}

#[test]
fn dictionary_and_limits() {
    let rows: Vec<Holder<BTreeMap<Id, Target>>> = (0..100)
        .map(|n| Holder {
            n,
            value: BTreeMap::from([(Id(n.into()), Target::User(Id(1))), (Id(500), Target::Group { id: Id(2) })]),
        })
        .collect();
    let json = serde_json::to_value(&rows).unwrap();
    let dict = wirepack::KeyDict::learn([&json]);
    let bytes = wirepack::encode_with_dict(&json, &dict);
    assert_eq!(
        wirepack::dynamic::from_slice_with_dict::<Vec<Holder<BTreeMap<Id, Target>>>>(&bytes, &dict).unwrap(),
        rows
    );

    let bytes = wirepack::to_vec(&rows).unwrap();
    let read = |limits| wirepack::from_slice_with_limits::<Vec<Holder<BTreeMap<Id, Target>>>>(&bytes, &limits);
    assert_eq!(read(wirepack::DecodeLimits::DEFAULT).unwrap(), rows);
    assert!(read(wirepack::DecodeLimits { max_elements: 50, ..Default::default() }).is_err());
    assert!(read(wirepack::DecodeLimits { max_depth: 1, ..Default::default() }).is_err());
}

#[test]
fn serde_attributes() {
    use serde_json::json;
    #[derive(Debug, PartialEq, Deserialize)]
    enum Status {
        #[serde(alias = "enabled")]
        Active,
        #[serde(other)]
        Unknown,
    }
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Strict {
        #[serde(alias = "identifier")]
        id: Id,
        #[serde(default)]
        counts: BTreeMap<u32, u32>,
    }
    let list = wirepack::encode(&json!(["Active", "enabled", "new"]));
    assert_eq!(wirepack::from_slice::<Vec<Status>>(&list).unwrap(), [Status::Active, Status::Active, Status::Unknown]);
    let rows = wirepack::encode(&json!([{"identifier": 1}, {"id": 2, "counts": {"3": 4}}]));
    assert_eq!(
        wirepack::from_slice::<Vec<Strict>>(&rows).unwrap(),
        [Strict { id: Id(1), counts: BTreeMap::new() }, Strict { id: Id(2), counts: BTreeMap::from([(3, 4)]) }]
    );
    let extra = wirepack::encode(&json!([{"id": 1, "other": 1}, {"id": 2, "other": 2}]));
    assert!(wirepack::from_slice::<Vec<Strict>>(&extra).is_err());
}

/// serde keeps the content of these types in a buffer where keys are plain strings, so integer keys
/// cannot be read back from any format that stores keys as strings. serde_json has the same limit
#[test]
fn buffered_types_read_like_serde_json() {
    type Counts = BTreeMap<i32, bool>;
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "kind")]
    enum Internal {
        Item { a: Counts },
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(tag = "kind", content = "value")]
    enum Adjacent {
        Item { a: Counts },
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    #[serde(untagged)]
    enum Untagged {
        Item { a: Counts },
    }
    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Flat {
        x: u8,
        #[serde(flatten)]
        rest: Counts,
    }
    fn check<T: Serialize + DeserializeOwned + PartialEq + Debug>(v: &T, ok: bool) {
        let json = serde_json::from_str::<T>(&serde_json::to_string(v).unwrap());
        let wire = wirepack::from_slice::<T>(&wirepack::to_vec(v).unwrap());
        assert_eq!(json.is_ok(), ok, "serde_json: {json:?}");
        assert_eq!(wire.is_ok(), ok, "wirepack: {wire:?}");
        if ok {
            assert_eq!(&json.unwrap(), v);
            assert_eq!(&wire.unwrap(), v);
        }
    }
    let a = || Counts::from([(-2, true)]);
    check(&Internal::Item { a: a() }, false);
    check(&Untagged::Item { a: a() }, false);
    check(&Flat { x: 1, rest: a() }, false);
    // Nothing is buffered when the tag comes first, which is the order serde writes
    check(&Adjacent::Item { a: a() }, true);
}

/// Tables are read by field name, so an alias must not shift the fields after it
#[test]
fn aliases_in_tables() {
    use serde_json::{Value, json};
    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    struct Product {
        #[serde(alias = "product_id", alias = "a_id")]
        id: u32,
        #[serde(default)]
        price: u32,
        #[serde(default, skip_deserializing)]
        cached: u32,
        #[serde(default, alias = "count")]
        stock: u32,
        #[serde(default, rename = "label")]
        name: Option<String>,
    }
    let row = |id: u32| Product { id, price: id * 100, cached: 0, stock: id + 5, name: Some(format!("p{id}")) };
    let rows: Vec<Product> = (0..30).map(row).collect();
    everywhere(&rows[..3]);
    for (id, stock) in [("id", "stock"), ("product_id", "stock"), ("a_id", "count"), ("id", "count")] {
        let table: Vec<Value> = (0..30u32)
            .map(|i| json!({ id: i, "price": i * 100, "unknown": 9, stock: i + 5, "label": format!("p{i}") }))
            .collect();
        let read: Vec<Product> = wirepack::from_slice(&wirepack::encode(&json!(table))).unwrap();
        assert_eq!(read, rows, "{id} / {stock}");
        let nested = wirepack::encode(&json!([{"n": 1, "value": table}, {"n": 2, "value": table}]));
        let read: Vec<Holder<Vec<Product>>> = wirepack::from_slice(&nested).unwrap();
        assert!(read.iter().all(|h| h.value == rows), "nested {id} / {stock}");
    }
}

/// The canonical form sorts keys, so the content of an adjacently tagged enum can come before its tag.
/// serde then buffers the content, and integer and boolean keys in it cannot be read (string keys can)
#[test]
fn adjacent_tags_in_canonical_form() {
    macro_rules! check {
        ($tag:literal, $content:literal, $readable:literal) => {{
            #[derive(Debug, PartialEq, Serialize, Deserialize)]
            #[serde(tag = $tag, content = $content)]
            enum Adjacent {
                Ints(BTreeMap<i32, bool>),
                Bools(BTreeMap<bool, u32>),
                Strings(BTreeMap<String, bool>),
            }
            let ints = Adjacent::Ints(BTreeMap::from([(-2, true)]));
            let strings = Adjacent::Strings(BTreeMap::from([("-2".into(), true)]));
            let bools = Adjacent::Bools(BTreeMap::from([(false, 42), (true, 9)]));
            roundtrip(&ints);
            roundtrip(&bools);
            roundtrip(&strings);
            let canonical = |v: &Adjacent| wirepack::from_slice::<Adjacent>(&wirepack::to_vec_canonical(v).unwrap());
            assert_eq!(canonical(&strings).unwrap(), strings);
            for v in [ints, bools] {
                match canonical(&v) {
                    Ok(read) => assert!($readable && read == v, "{read:?}"),
                    Err(e) => assert!(!$readable, "{e}"),
                }
            }
        }};
    }
    check!("kind", "value", true);
    check!("t", "v", true);
    check!("type", "data", false);
    check!("z", "a", false);
}

/// Public items of 0.1.0 and 0.1.1 that the library no longer uses
#[test]
fn old_public_items_still_compile() {
    use wirepack::dynamic::{Col, FieldMap, Node};
    let _ = Node::Table { n: 0, keys: vec![], cols: vec![], fmap: FieldMap::default() };
    let _ = Col::Table { keys: vec![], cols: vec![], fmap: FieldMap::default() };
}
