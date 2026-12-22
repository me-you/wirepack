//! Decoding into Rust structs: WirePack Dynamic (`from_slice`), WirePack Schema and serde_json on lists
//! of different shapes. Every value is checked against the original before it is timed.
//!
//! cargo run --release --bin bench_structs [name of the data]
//! python3 data/compare_versions.py v0.1.1 .          (compares versions; see README.md)

use serde::{Serialize, de::DeserializeOwned};
use std::fmt::Debug;
use std::hint::black_box;
use std::time::{Duration, Instant};

#[allow(dead_code)]
#[rustfmt::skip]
mod api;
use api::*;

/// Times in µs, after a warm-up
fn time<T>(mut f: impl FnMut() -> T) -> Vec<f64> {
    let start = Instant::now();
    let mut warm = 0;
    while warm < 3 || start.elapsed() < Duration::from_millis(30) {
        black_box(f());
        warm += 1;
    }
    let mut times = Vec::new();
    let start = Instant::now();
    while times.len() < 7 || (start.elapsed() < Duration::from_millis(60) && times.len() < 2000) {
        let t = Instant::now();
        black_box(f());
        times.push(t.elapsed().as_secs_f64() * 1e6);
    }
    times
}

fn report(name: &str, format: &str, size: usize, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    println!("{name}\t{format}\t{size}\t{:.2}\t{:.2}\t{:.2}", times[0], at(0.5), at(0.95));
}

/// `sparse`: leave null fields out of the Dynamic data and the JSON
fn run<L>(name: &str, list: L, sparse: bool)
where
    L: Serialize + DeserializeOwned + PartialEq + Debug + wirepack::schema::Field,
{
    if std::env::args().nth(1).is_some_and(|only| only != name) {
        return;
    }
    let mut json = serde_json::to_value(&list).unwrap();
    if sparse {
        for row in json["items"].as_array_mut().unwrap() {
            row.as_object_mut().unwrap().retain(|_, v| !v.is_null());
        }
    }
    let dynamic = wirepack::encode(&json);
    let schema = wirepack::schema::to_vec(&list);
    let text = serde_json::to_vec(&json).unwrap();
    assert!(wirepack::from_slice::<L>(&dynamic).unwrap() == list, "{name}: Dynamic");
    assert!(wirepack::schema::from_slice::<L>(&schema).unwrap() == list, "{name}: Schema");
    assert!(serde_json::from_slice::<L>(&text).unwrap() == list, "{name}: JSON");
    report(name, "dynamic", dynamic.len(), time(|| wirepack::from_slice::<L>(&dynamic).unwrap()));
    report(name, "schema", schema.len(), time(|| wirepack::schema::from_slice::<L>(&schema).unwrap()));
    report(name, "json", text.len(), time(|| serde_json::from_slice::<L>(&text).unwrap()));
}

/// Fills a struct of integers: field k of row i is (i * k) % 1009
fn ints<T: DeserializeOwned + Serialize + Default>(i: u32) -> T {
    let mut v = serde_json::to_value(T::default()).unwrap();
    for (k, x) in v.as_object_mut().unwrap().values_mut().enumerate() {
        *x = (i * (k as u32 + 1) % 1009).into();
    }
    serde_json::from_value(v).unwrap()
}

fn mixed(i: u32) -> Mixed {
    Mixed {
        id: i,
        name: format!("user {}", i * 7919 % 1000),
        email: format!("u{i}@example.com"),
        score: f64::from(i) / 7.0,
        active: i % 3 == 0,
        tags: vec!["a".into(), format!("t{}", i % 9)],
        created_at: format!("2026-01-{:02}T00:00:00Z", i % 28 + 1),
        age: (i % 4 != 0).then_some(i % 80),
        city: ["Tokyo", "Osaka", "Kyoto"][i as usize % 3].into(),
        plan: "free".into(),
    }
}

fn nested(i: u32) -> Nested {
    Nested { id: i, inner: ints(i), items: (0..3).map(|k| ints(i + k)).collect() }
}

fn nullable(i: u32) -> Nullable {
    Nullable { id: i, a: (i % 2 == 0).then_some(i), b: (i % 3 == 0).then_some(i), inner: (i % 2 == 1).then(|| ints(i)) }
}

fn main() {
    println!("data\tformat\tbytes\tmin\tmedian\tp95");
    run("100 rows, 5 integers", Ints5List { items: (0..100).map(ints).collect() }, false);
    run("1,000 rows, 10 integers", Ints10List { items: (0..1000).map(ints).collect() }, false);
    run("1,000 rows, 10 integers, long names", LongNamesList { items: (0..1000).map(ints).collect() }, false);
    run("10,000 rows, 20 integers", Ints20List { items: (0..10_000).map(ints).collect() }, false);
    run("100,000 rows, 10 integers", Ints10List { items: (0..100_000).map(ints).collect() }, false);
    run("1,000 rows, 10 mixed fields", MixedList { items: (0..1000).map(mixed).collect() }, false);
    run("1,000 rows, nested", NestedList { items: (0..1000).map(nested).collect() }, false);
    run("1,000 rows, nullable", NullableList { items: (0..1000).map(nullable).collect() }, false);
    run("1,000 rows, fields left out", NullableList { items: (0..1000).map(nullable).collect() }, true);
}
