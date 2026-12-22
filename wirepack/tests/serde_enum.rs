//! Enums through the serde API (`to_vec` → `from_slice`), in every place a value can be stored:
//! on its own, inside a struct, in a list (column), in a list of structs (table) and as an optional field.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Unit {
    ReverseProxy,
    ForwardProxy,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Every {
    Unit,
    Newtype(u32),
    Tuple(i64, String),
    Struct { a: bool, b: Option<String> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Internal {
    Response { status: u16 },
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v")]
enum Adjacent {
    Null,
    Int(i64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Row {
    id: u32,
    unit: Unit,
    every: Every,
    internal: Internal,
    adjacent: Adjacent,
    maybe: Option<Unit>,
}

fn roundtrip<T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug>(v: &T) {
    let bytes = wirepack::to_vec(v).unwrap();
    let back: T = wirepack::from_slice(&bytes).unwrap();
    assert_eq!(&back, v);
}

fn rows() -> Vec<Row> {
    let every = [
        Every::Unit,
        Every::Newtype(7),
        Every::Tuple(-1, "x".into()),
        Every::Struct { a: true, b: None },
        Every::Struct { a: false, b: Some("y".into()) },
    ];
    (0..40u32)
        .map(|i| Row {
            id: i,
            unit: if i % 3 == 0 { Unit::ForwardProxy } else { Unit::ReverseProxy },
            every: every[i as usize % every.len()].clone(),
            internal: if i % 2 == 0 {
                Internal::Response { status: 200 + i as u16 }
            } else {
                Internal::Failed { message: format!("e{i}") }
            },
            adjacent: if i % 4 == 0 { Adjacent::Null } else { Adjacent::Int(i.into()) },
            maybe: (i % 5 != 0).then_some(Unit::ReverseProxy),
        })
        .collect()
}

#[test]
fn single_values() {
    roundtrip(&Unit::ReverseProxy);
    roundtrip(&Every::Unit);
    roundtrip(&Every::Newtype(3));
    roundtrip(&Every::Tuple(1, "a".into()));
    roundtrip(&Every::Struct { a: true, b: Some("b".into()) });
    roundtrip(&Internal::Failed { message: "m".into() });
    roundtrip(&Adjacent::Int(5));
    roundtrip(&Some(Unit::ForwardProxy));
    roundtrip(&None::<Unit>);
}

#[test]
fn inside_a_struct() {
    roundtrip(&rows()[1]);
}

#[test]
fn lists_and_tables() {
    roundtrip(&vec![Unit::ReverseProxy, Unit::ForwardProxy, Unit::ReverseProxy]);
    roundtrip(&rows().into_iter().map(|r| r.every).collect::<Vec<_>>());
    roundtrip(&rows());
}

#[test]
fn reused_encoder() {
    let mut enc = wirepack::Encoder::new();
    for _ in 0..3 {
        let bytes = enc.to_vec(&rows()).unwrap();
        assert_eq!(wirepack::from_slice::<Vec<Row>>(&bytes).unwrap(), rows());
    }
}

#[test]
fn same_shape_as_json() {
    // An enum written by WirePack reads back the same way as serde_json would read the JSON form
    for v in [Every::Unit, Every::Newtype(1), Every::Tuple(2, "z".into()), Every::Struct { a: true, b: None }] {
        let json = serde_json::to_value(&v).unwrap();
        let bytes = wirepack::encode(&json);
        assert_eq!(wirepack::from_slice::<Every>(&bytes).unwrap(), v);
    }
}

#[test]
fn wrong_shapes_are_errors() {
    let two_keys = wirepack::encode(&serde_json::json!({"Newtype": 1, "Unit": null}));
    assert!(wirepack::from_slice::<Every>(&two_keys).is_err());
    let unknown = wirepack::encode(&serde_json::json!("Nope"));
    assert!(wirepack::from_slice::<Every>(&unknown).is_err());
    let number = wirepack::encode(&serde_json::json!(3));
    assert!(wirepack::from_slice::<Every>(&number).is_err());
}
