mod bench_data;

use bench_data as data;
use ::wirepack::schema;
use ::wirepack::dynamic as wirepack;

use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use prost::Message;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::hint::black_box;
use std::io::{Read, Write};
use std::time::Instant;

// ---------- compression helpers ----------

fn gzip(b: &[u8]) -> Vec<u8> {
    let mut e = GzEncoder::new(Vec::with_capacity(b.len() / 3), Compression::new(6));
    e.write_all(b).unwrap();
    e.finish().unwrap()
}
fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    GzDecoder::new(b).read_to_end(&mut out).unwrap();
    out
}
fn brotli_c(b: &[u8]) -> Vec<u8> {
    // Quality 5, common for dynamic responses
    let mut out = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
        w.write_all(b).unwrap();
    }
    out
}
fn brotli_d(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    brotli::Decompressor::new(b, 4096).read_to_end(&mut out).unwrap();
    out
}
thread_local! {
    // Servers usually reuse compression contexts, so they are reused here
    static ZC: RefCell<zstd::bulk::Compressor<'static>> = RefCell::new(zstd::bulk::Compressor::new(3).unwrap());
    static ZD: RefCell<zstd::bulk::Decompressor<'static>> = RefCell::new(zstd::bulk::Decompressor::new().unwrap());
}
fn zstd_c(b: &[u8]) -> Vec<u8> {
    ZC.with(|c| c.borrow_mut().compress(b).unwrap())
}
fn zstd_d(b: &[u8]) -> Vec<u8> {
    ZD.with(|d| d.borrow_mut().decompress(b, 64 << 20).unwrap())
}
fn lz4_c(b: &[u8]) -> Vec<u8> {
    lz4_flex::compress_prepend_size(b)
}
fn lz4_d(b: &[u8]) -> Vec<u8> {
    lz4_flex::decompress_size_prepended(b).unwrap()
}
fn cbor_enc(v: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(v, &mut out).unwrap();
    out
}
fn cbor_dec(b: &[u8]) -> Value {
    ciborium::from_reader(b).unwrap()
}

// ---------- measurement ----------

struct Row {
    name: String,
    group: &'static str,
    size: usize,
    enc_us: f64,
    dec_us: f64,
}

/// Measures 7 rounds and returns the median time per call (µs)
fn time<F: FnMut()>(iters: usize, mut f: F) -> f64 {
    for _ in 0..iters.div_ceil(5) {
        f();
    }
    let mut rounds: Vec<f64> = (0..7)
        .map(|_| {
            let t = Instant::now();
            for _ in 0..iters {
                f();
            }
            t.elapsed().as_secs_f64() * 1e6 / iters as f64
        })
        .collect();
    rounds.sort_by(|a, b| a.partial_cmp(b).unwrap());
    rounds[3]
}

fn run<M>(title: &str, m: &M, sample_for_dict: Value, iters: usize) -> (usize, Vec<Row>)
where
    M: Message + Default + PartialEq + Serialize + DeserializeOwned + schema::Field,
{
    let v: Value = serde_json::to_value(m).unwrap();
    let dict = wirepack::KeyDict::learn([&sample_for_dict]);
    let mut rows: Vec<Row> = Vec::new();

    macro_rules! case {
        ($group:expr, $name:expr, $enc:expr, $dec:expr, $check:expr) => {{
            let enc = $enc;
            let dec = $dec;
            let bytes = enc();
            assert!($check(&dec(&bytes)), "{}: roundtrip mismatch in {}", $name, title);
            let enc_us = time(iters, || {
                black_box(enc());
            });
            let dec_us = time(iters, || {
                black_box(dec(black_box(&bytes)));
            });
            rows.push(Row { name: $name.to_string(), group: $group, size: bytes.len(), enc_us, dec_us });
        }};
    }
    let same_v = |x: &Value| *x == v;
    let same_m = |x: &M| x == m;

    // --- uncompressed (serialization format only) ---
    const RAW: &str = "format only";
    case!(RAW, "JSON", || serde_json::to_vec(&v).unwrap(), |b: &[u8]| serde_json::from_slice::<Value>(b).unwrap(), same_v);
    case!(RAW, "CBOR", || cbor_enc(&v), |b: &[u8]| cbor_dec(b), same_v);
    case!(RAW, "MessagePack", || rmp_serde::to_vec(&v).unwrap(), |b: &[u8]| rmp_serde::from_slice::<Value>(b).unwrap(), same_v);
    case!(
        RAW,
        "MessagePack (typed)",
        || rmp_serde::to_vec_named(m).unwrap(),
        |b: &[u8]| rmp_serde::from_slice::<M>(b).unwrap(),
        same_m
    );
    case!(RAW, "Protobuf (gRPC default)", || m.encode_to_vec(), |b: &[u8]| M::decode(b).unwrap(), same_m);
    case!(RAW, "WirePack Dynamic", || wirepack::encode(&v), |b: &[u8]| wirepack::decode(b).unwrap(), same_v);
    case!(
        RAW,
        "WirePack Dynamic + shared key dictionary",
        || wirepack::encode_with_dict(&v, &dict),
        |b: &[u8]| wirepack::decode_with_dict(b, &dict).unwrap(),
        same_v
    );
    case!(
        RAW,
        "WirePack Dynamic (typed)",
        || wirepack::to_vec(m).unwrap(),
        |b: &[u8]| wirepack::from_slice::<M>(b).unwrap(),
        same_m
    );
    case!(
        RAW,
        "WirePack Dynamic (typed) + shared key dictionary",
        || wirepack::to_vec_with_dict(m, &dict).unwrap(),
        |b: &[u8]| wirepack::from_slice_with_dict::<M>(b, &dict).unwrap(),
        same_m
    );

    let enc_dyn = RefCell::new(wirepack::Encoder::new());
    case!(
        RAW,
        "WirePack Dynamic (typed, reused encoder)",
        || enc_dyn.borrow_mut().to_vec(m).unwrap(),
        |b: &[u8]| wirepack::from_slice::<M>(b).unwrap(),
        same_m
    );
    case!(RAW, "WirePack Schema (compiled)", || schema::to_vec(m), |b: &[u8]| schema::from_slice::<M>(b).unwrap(), same_m);
    let enc_s = RefCell::new(wirepack::Encoder::new());
    case!(
        RAW,
        "WirePack Schema (compiled, reused encoder)",
        || schema::to_vec_reuse(&mut enc_s.borrow_mut(), m),
        |b: &[u8]| schema::from_slice::<M>(b).unwrap(),
        same_m
    );

    // --- with compression ---
    const CMP: &str = "compressed";
    case!(
        CMP,
        "JSON + gzip",
        || gzip(&serde_json::to_vec(&v).unwrap()),
        |b: &[u8]| serde_json::from_slice::<Value>(&gunzip(b)).unwrap(),
        same_v
    );
    case!(
        CMP,
        "JSON + brotli",
        || brotli_c(&serde_json::to_vec(&v).unwrap()),
        |b: &[u8]| serde_json::from_slice::<Value>(&brotli_d(b)).unwrap(),
        same_v
    );
    case!(
        CMP,
        "JSON + zstd",
        || zstd_c(&serde_json::to_vec(&v).unwrap()),
        |b: &[u8]| serde_json::from_slice::<Value>(&zstd_d(b)).unwrap(),
        same_v
    );
    case!(
        CMP,
        "MessagePack + gzip (gRPC compression)",
        || gzip(&rmp_serde::to_vec_named(m).unwrap()),
        |b: &[u8]| rmp_serde::from_slice::<M>(&gunzip(b)).unwrap(),
        same_m
    );
    case!(
        CMP,
        "MessagePack + zstd",
        || zstd_c(&rmp_serde::to_vec_named(m).unwrap()),
        |b: &[u8]| rmp_serde::from_slice::<M>(&zstd_d(b)).unwrap(),
        same_m
    );
    case!(
        CMP,
        "Protobuf + gzip (gRPC compression)",
        || gzip(&m.encode_to_vec()),
        |b: &[u8]| M::decode(&gunzip(b)[..]).unwrap(),
        same_m
    );
    case!(
        CMP,
        "Protobuf + zstd",
        || zstd_c(&m.encode_to_vec()),
        |b: &[u8]| M::decode(&zstd_d(b)[..]).unwrap(),
        same_m
    );
    case!(
        CMP,
        "Protobuf + lz4",
        || lz4_c(&m.encode_to_vec()),
        |b: &[u8]| M::decode(&lz4_d(b)[..]).unwrap(),
        same_m
    );
    case!(
        CMP,
        "WirePack Dynamic (typed) + lz4",
        || lz4_c(&wirepack::to_vec(m).unwrap()),
        |b: &[u8]| wirepack::from_slice::<M>(&lz4_d(b)).unwrap(),
        same_m
    );
    let enc_s2 = RefCell::new(wirepack::Encoder::new());
    case!(
        CMP,
        "WirePack Schema + lz4",
        || lz4_c(&schema::to_vec_reuse(&mut enc_s2.borrow_mut(), m)),
        |b: &[u8]| schema::from_slice::<M>(&lz4_d(b)).unwrap(),
        same_m
    );
    case!(
        CMP,
        "WirePack Schema + zstd",
        || zstd_c(&schema::to_vec_reuse(&mut enc_s2.borrow_mut(), m)),
        |b: &[u8]| schema::from_slice::<M>(&zstd_d(b)).unwrap(),
        same_m
    );
    case!(
        CMP,
        "WirePack Dynamic (typed) + zstd",
        || zstd_c(&wirepack::to_vec(m).unwrap()),
        |b: &[u8]| wirepack::from_slice::<M>(&zstd_d(b)).unwrap(),
        same_m
    );

    let json_size = rows[0].size;
    println!("\n### {title} (JSON {json_size} B)\n");
    println!("| Group | Format | Size (B) | vs JSON | Encode (µs) | Decode (µs) |");
    println!("|---|---|---:|---:|---:|---:|");
    for r in &rows {
        println!(
            "| {} | {} | {} | {:.1}% | {:.2} | {:.2} |",
            r.group,
            r.name,
            r.size,
            r.size as f64 / json_size as f64 * 100.0,
            r.enc_us,
            r.dec_us
        );
    }
    (json_size, rows)
}

fn write_samples() {
    // Samples used by the CLI and JS tests
    std::fs::create_dir_all("samples").unwrap();
    for n in [20usize, 100, 1000] {
        std::fs::write(format!("samples/tracks_{n}.json"), serde_json::to_vec(&data::track_list(n, 42)).unwrap()).unwrap();
    }
    std::fs::write("samples/profile.json", serde_json::to_vec(&data::profile()).unwrap()).unwrap();
    let mut jl = String::new();
    for i in 0..200u64 {
        jl += &serde_json::to_string(&data::track_list(20, 1000 + i)).unwrap();
        jl.push('\n');
    }
    std::fs::write("samples/api_responses.jsonl", jl).unwrap();
}

fn main() {
    if std::env::args().any(|a| a == "--samples") {
        write_samples();
        return;
    }
    let mut out = Vec::new();
    let mut push = |title: &str, (json_size, rows): (usize, Vec<Row>)| {
        out.push(json!({
            "name": title,
            "json_size": json_size,
            "rows": rows.iter().map(|r| json!({
                "name": r.name, "group": r.group, "size": r.size,
                "enc_us": (r.enc_us * 100.0).round() / 100.0,
                "dec_us": (r.dec_us * 100.0).round() / 100.0,
            })).collect::<Vec<_>>()
        }));
    };
    let p = data::profile();
    push("One profile", run("One profile", &p, serde_json::to_value(&p).unwrap(), 20000));
    let sample = serde_json::to_value(data::track_list(5, 7)).unwrap();
    for (n, it) in [(20usize, 3000usize), (100, 600), (1000, 60)] {
        let title = format!("Track list ({n})");
        push(&title, run(&title, &data::track_list(n, 42), sample.clone(), it));
    }
    std::fs::write("results.json", serde_json::to_string_pretty(&out).unwrap()).unwrap();
}

#[cfg(test)]
mod breakdown {
    use super::*;
    #[test]
    #[ignore]
    fn per_column() {
        let v = serde_json::to_value(data::track_list(1000, 42)).unwrap();
        let items = v["items"].as_array().unwrap();
        let keys: Vec<String> = items[0].as_object().unwrap().keys().cloned().collect();
        println!("column,MessagePack (B),WirePack (B)");
        let mut tm = 0; let mut tc = 0;
        for k in &keys {
            let only: Vec<Value> = items.iter().map(|r| json!({ k.as_str(): r[k.as_str()].clone() })).collect();
            let arr = Value::Array(only);
            let mp = rmp_serde::to_vec(&arr).unwrap().len() - 3; // minus the array header
            let wp = wirepack::encode(&arr).len() - 4;
            tm += mp; tc += wp;
            println!("{k},{mp},{wp}");
        }
        println!("total,{tm},{tc}");
    }
}

