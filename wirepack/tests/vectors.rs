//! Decoder test vectors shared by every implementation (tests/data/vectors.json)

use serde_json::Value;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn input(v: &Value) -> Vec<u8> {
    let mut b = hex(v["hex"].as_str().unwrap());
    if let Some(r) = v.get("repeat") {
        let unit = hex(r["hex"].as_str().unwrap());
        for _ in 0..r["count"].as_u64().unwrap() {
            b.extend_from_slice(&unit);
        }
    }
    if let Some(s) = v.get("suffix") {
        b.extend(hex(s.as_str().unwrap()));
    }
    b
}

fn vectors() -> Value {
    serde_json::from_str(include_str!("data/vectors.json")).unwrap()
}

#[test]
fn accept() {
    for v in vectors()["accept"].as_array().unwrap() {
        let name = v["name"].as_str().unwrap();
        let got = wirepack::decode(&input(v)).unwrap_or_else(|e| panic!("{name}: {e}"));
        if let Some(want) = v.get("json") {
            assert_eq!(&got, want, "{name}");
        }
        if let Some(want) = v.get("int") {
            assert_eq!(got.to_string(), want.as_str().unwrap(), "{name}");
        }
    }
}

#[test]
fn reject() {
    for v in vectors()["reject"].as_array().unwrap() {
        let name = v["name"].as_str().unwrap();
        assert!(wirepack::decode(&input(v)).is_err(), "{name}: must be rejected");
    }
}

#[test]
fn custom_limits() {
    // 1000 empty objects: fine by default, rejected with a budget of 999 values
    let b = hex("020ae80700");
    let small = wirepack::DecodeLimits { max_elements: 999, ..Default::default() };
    // 1000 two-byte strings: 2000 bytes
    let strs = wirepack::encode(&serde_json::json!(
        vec!["ab"; 1000].iter().enumerate().map(|(i, _)| format!("{:02}", i % 100)).collect::<Vec<_>>()
    ));
    assert!(
        wirepack::decode_with_limits(&strs, &wirepack::DecodeLimits { max_bytes: 1999, ..Default::default() }).is_err()
    );
    assert!(
        wirepack::decode_with_limits(&strs, &wirepack::DecodeLimits { max_bytes: 2000, ..Default::default() }).is_ok()
    );
    assert!(wirepack::decode_with_limits(&b, &small).is_err());
    let ok = wirepack::DecodeLimits { max_elements: 1000, ..Default::default() };
    assert!(wirepack::decode_with_limits(&b, &ok).is_ok());
    // 3 nested arrays: rejected with a maximum depth of 2
    let b = hex("02717171");
    let b = [b, vec![0x91]].concat();
    assert!(wirepack::decode_with_limits(&b, &wirepack::DecodeLimits { max_depth: 2, ..Default::default() }).is_err());
    assert!(wirepack::decode_with_limits(&b, &wirepack::DecodeLimits { max_depth: 3, ..Default::default() }).is_ok());
    // A failed call leaves nothing behind: the next call starts with a fresh budget
    assert!(wirepack::decode(&hex("020ae80700")).is_ok());
}
