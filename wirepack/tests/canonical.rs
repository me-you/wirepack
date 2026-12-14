//! Canonical form: the same bytes for the same JSON value, whatever the key order or number type

use serde::Serialize;
use serde_json::json;

#[test]
fn key_order_and_number_type_do_not_matter() {
    let a = json!({"b": 1, "a": [1.0, 2.5, -0.0], "10": {"y": 2.0, "x": "s"}, "9": null});
    let b = json!({"9": null, "10": {"x": "s", "y": 2}, "a": [1, 2.5, 0], "b": 1.0});
    assert_eq!(wirepack::encode_canonical(&a), wirepack::encode_canonical(&b));
    // The canonical bytes decode like any other WirePack data (integral decimals come back as integers)
    // (a column mixing integers and decimals comes back as decimals, as for encode)
    let want = json!({"9": null, "10": {"x": "s", "y": 2}, "a": [1.0, 2.5, 0.0], "b": 1});
    assert_eq!(wirepack::decode(&wirepack::encode_canonical(&b)).unwrap(), want);
}

#[test]
fn keys_in_utf8_byte_order() {
    // "\u{FFFF}" < "\u{1F600}" in UTF-8 (and in code points), but not in UTF-16 code units
    let v = json!({"\u{1F600}": 1, "\u{FFFF}": 2, "é": 3, "": 4, "Z": 5, "z": 6});
    let b = wirepack::encode_canonical(&v);
    let order = ["", "Z", "z", "é", "\u{FFFF}", "\u{1F600}"];
    let mut at = 0;
    for k in order {
        let pos = b.windows(k.len().max(1)).position(|w| k.is_empty() || w == k.as_bytes()).unwrap();
        assert!(k.is_empty() || pos >= at, "{k:?} out of order");
        at = pos;
    }
}

#[test]
fn structs_and_values_give_the_same_bytes() {
    #[derive(Serialize)]
    struct Row {
        zeta: f64,
        alpha: u32,
        name: &'static str,
    }
    let rows = vec![Row { zeta: 1.0, alpha: 7, name: "a" }, Row { zeta: 2.5, alpha: 8, name: "b" }];
    let v = json!([{"alpha": 7, "name": "a", "zeta": 1}, {"alpha": 8, "name": "b", "zeta": 2.5}]);
    assert_eq!(wirepack::to_vec_canonical(&rows).unwrap(), wirepack::encode_canonical(&v));
}

#[test]
fn large_decimals_stay_decimals() {
    // Beyond 2^53 an integral decimal is not turned into an integer (a JavaScript number cannot tell them apart)
    let f = json!(1152921504606846976.0);
    let i = json!(1152921504606846976u64);
    assert_ne!(wirepack::encode_canonical(&f), wirepack::encode_canonical(&i));
    assert_eq!(
        wirepack::encode_canonical(&json!(9007199254740991.0)),
        wirepack::encode_canonical(&json!(9007199254740991i64))
    );
}
