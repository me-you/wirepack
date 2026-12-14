//! Typed Rust benchmark: every dataset and every format, converting directly from and to structs.
//!
//! The structs are generated from each dataset's schema (.wpsc) with `wirepack generate` (data/gen_typed.py).
//! Protocol Buffers uses prost structs generated from the same schema.
//!
//! cargo run --release --bin bench_typed [part of a dataset name (regex)]

use ::wirepack::{schema, Encoder};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use serde::{de::DeserializeOwned, Serialize};
use std::cell::RefCell;
use std::hint::black_box;
use std::io::{Read, Write};
use std::time::Instant;


pub struct Row {
    name: &'static str,
    size: usize,
    enc: f64,
    dec: f64,
}
pub struct Res {
    name: String,
    title: String,
    messages: usize,
    rows: Vec<Row>,
}

fn gzip(b: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::new(), Compression::new(6));
    e.write_all(b).unwrap();
    e.finish().unwrap()
}
fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    GzDecoder::new(b).read_to_end(&mut o).unwrap();
    o
}
fn brotli_c(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut o, 4096, 5, 22);
        w.write_all(b).unwrap();
    }
    o
}
fn brotli_d(b: &[u8]) -> Vec<u8> {
    let mut o = Vec::new();
    brotli::Decompressor::new(b, 4096).read_to_end(&mut o).unwrap();
    o
}
thread_local! {
    static ZC: RefCell<zstd::bulk::Compressor<'static>> = RefCell::new(zstd::bulk::Compressor::new(3).unwrap());
    static ZD: RefCell<zstd::bulk::Decompressor<'static>> = RefCell::new(zstd::bulk::Decompressor::new().unwrap());
}
fn zstd_c(b: &[u8]) -> Vec<u8> {
    ZC.with(|c| c.borrow_mut().compress(b).unwrap())
}
fn zstd_d(b: &[u8]) -> Vec<u8> {
    ZD.with(|d| d.borrow_mut().decompress(b, 256 << 20).unwrap())
}

/// Median of 5 rounds (µs per call). The repeat count is adjusted so one round takes at least 20 ms
fn time<F: FnMut()>(mut f: F) -> f64 {
    f();
    let mut iters = 1usize;
    loop {
        let t = Instant::now();
        for _ in 0..iters {
            f();
        }
        let el = t.elapsed().as_secs_f64();
        if el > 0.02 || iters >= 1 << 16 {
            break;
        }
        iters *= if el < 0.002 { 8 } else { 2 };
    }
    let mut r: Vec<f64> = (0..5)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..iters {
                f();
            }
            t.elapsed().as_secs_f64() * 1e6 / iters as f64
        })
        .collect();
    r.sort_by(|a, b| a.partial_cmp(b).unwrap());
    r[2]
}

fn load(path: &str, stream: bool, wrap: bool) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    if stream {
        text.lines().filter(|l| !l.trim().is_empty()).map(|l| l.to_string()).collect()
    } else if wrap {
        vec![format!("{{\"items\":{text}}}")]
    } else {
        vec![text]
    }
}

macro_rules! case {
    ($rows:expr, $vals:expr, $name:expr, $enc:expr, $dec:expr) => {{
        let enc = $enc;
        let dec = $dec;
        let bs: Vec<Vec<u8>> = $vals.iter().map(|v| enc(v)).collect();
        for (b, v) in bs.iter().zip($vals.iter()) {
            assert!(dec(b) == *v, "{}: the value changed in a round trip", $name);
        }
        let size = bs.iter().map(|b| b.len()).sum();
        let e = time(|| {
            for v in $vals.iter() {
                black_box(enc(v));
            }
        });
        let d = time(|| {
            for b in &bs {
                black_box(dec(b));
            }
        });
        $rows.push(Row { name: $name, size, enc: e, dec: d });
    }};
}

fn run<T>(texts: &[String]) -> Vec<Row>
where
    T: Serialize + DeserializeOwned + PartialEq + schema::Field,
{
    let vals: Vec<T> = texts.iter().map(|t| serde_json::from_str(t).expect("JSON -> struct")).collect();
    let mut rows = Vec::new();
    case!(rows, vals, "JSON", |v: &T| serde_json::to_vec(v).unwrap(), |b: &[u8]| serde_json::from_slice::<T>(b).unwrap());
    case!(rows, vals, "JSON + gzip", |v: &T| gzip(&serde_json::to_vec(v).unwrap()), |b: &[u8]| serde_json::from_slice::<T>(&gunzip(b)).unwrap());
    case!(rows, vals, "JSON + brotli", |v: &T| brotli_c(&serde_json::to_vec(v).unwrap()), |b: &[u8]| serde_json::from_slice::<T>(&brotli_d(b)).unwrap());
    case!(rows, vals, "JSON + zstd", |v: &T| zstd_c(&serde_json::to_vec(v).unwrap()), |b: &[u8]| serde_json::from_slice::<T>(&zstd_d(b)).unwrap());
    case!(rows, vals, "MessagePack", |v: &T| rmp_serde::to_vec_named(v).unwrap(), |b: &[u8]| rmp_serde::from_slice::<T>(b).unwrap());
    case!(rows, vals, "CBOR", |v: &T| {
        let mut o = Vec::new();
        ciborium::into_writer(v, &mut o).unwrap();
        o
    }, |b: &[u8]| ciborium::from_reader::<T, _>(b).unwrap());
    case!(rows, vals, "WirePack Dynamic", |v: &T| ::wirepack::to_vec(v).unwrap(), |b: &[u8]| ::wirepack::from_slice::<T>(b).unwrap());
    let enc = RefCell::new(Encoder::new());
    case!(rows, vals, "WirePack Schema", |v: &T| schema::to_vec_reuse(&mut enc.borrow_mut(), v), |b: &[u8]| schema::from_slice::<T>(b).unwrap());
    let enc2 = RefCell::new(Encoder::new());
    case!(rows, vals, "WirePack Schema + zstd", |v: &T| zstd_c(&schema::to_vec_reuse(&mut enc2.borrow_mut(), v)), |b: &[u8]| schema::from_slice::<T>(&zstd_d(b)).unwrap());
    let enc3 = RefCell::new(Encoder::new());
    case!(rows, vals, "WirePack Schema + brotli", |v: &T| brotli_c(&schema::to_vec_reuse(&mut enc3.borrow_mut(), v)), |b: &[u8]| schema::from_slice::<T>(&brotli_d(b)).unwrap());
    rows
}

fn run_pb<P>(texts: &[String]) -> Vec<Row>
where
    P: prost::Message + Default + DeserializeOwned + PartialEq,
{
    let vals: Vec<P> = texts.iter().map(|t| serde_json::from_str(t).expect("JSON -> prost struct")).collect();
    let mut rows = Vec::new();
    case!(rows, vals, "Protobuf", |v: &P| v.encode_to_vec(), |b: &[u8]| P::decode(b).unwrap());
    case!(rows, vals, "Protobuf + gzip (gRPC)", |v: &P| gzip(&v.encode_to_vec()), |b: &[u8]| P::decode(&gunzip(b)[..]).unwrap());
    case!(rows, vals, "Protobuf + zstd", |v: &P| zstd_c(&v.encode_to_vec()), |b: &[u8]| P::decode(&zstd_d(b)[..]).unwrap());
    rows
}

macro_rules! with_pb {
    ($out:expr, $only:expr, $name:expr, $title:expr, $path:expr, $stream:expr, $wrap:expr, $t:ty, $p:ty) => {
        if $only.as_ref().is_none_or(|o| $name.contains(o.as_str())) {
            let texts = load($path, $stream, $wrap);
            let mut rows = run::<$t>(&texts);
            rows.extend(run_pb::<$p>(&texts));
            report($out, $name, $title, texts.len(), rows);
        }
    };
}
macro_rules! no_pb {
    ($out:expr, $only:expr, $name:expr, $title:expr, $path:expr, $stream:expr, $wrap:expr, $t:ty, $p:ty) => {
        if $only.as_ref().is_none_or(|o| $name.contains(o.as_str())) {
            let texts = load($path, $stream, $wrap);
            let rows = run::<$t>(&texts);
            report($out, $name, $title, texts.len(), rows);
        }
    };
}

include!("datasets.rs");

fn report(out: &mut Vec<Res>, name: &str, title: &str, messages: usize, rows: Vec<Row>) {
    let j = rows[0].size as f64;
    println!("\n### {title} ({name}, JSON {:.1} KB, {messages} messages)\n", j / 1024.0);
    println!("| Format | Size (B) | vs JSON | Encode (µs) | Decode (µs) |\n|---|---:|---:|---:|---:|");
    for r in &rows {
        println!("| {} | {} | {:.1}% | {:.1} | {:.1} |", r.name, r.size, r.size as f64 / j * 100.0, r.enc, r.dec);
    }
    out.push(Res { name: name.into(), title: title.into(), messages, rows });
}

fn main() {
    let only = std::env::args().nth(1);
    let mut out = Vec::new();
    run_all(&mut out, &only);
    let json: Vec<serde_json::Value> = out
        .iter()
        .map(|r| {
            serde_json::json!({
                "name": r.name, "title": r.title, "messages": r.messages,
                "rows": r.rows.iter().map(|x| serde_json::json!({"name": x.name, "size": x.size, "enc": x.enc, "dec": x.dec})).collect::<Vec<_>>()
            })
        })
        .collect();
    let file = if only.is_some() { "data/rust_typed_partial.json" } else { "data/rust_typed.json" };
    std::fs::write(file, serde_json::to_string_pretty(&json).unwrap()).unwrap();
}
