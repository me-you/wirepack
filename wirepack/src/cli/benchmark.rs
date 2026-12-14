//! `wirepack benchmark`: size and speed on your own data, compared with JSON, gzip, brotli,
//! zstd and MessagePack. A `.jsonl` / `.ndjson` file is treated as one message per line
//! (for example, one API response per line), and the totals are compared.

use crate::{Opts, die, read_input};
use serde_json::Value;
use std::io::{Read, Write};
use std::time::Instant;

fn gzip(b: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(6));
    e.write_all(b).unwrap();
    e.finish().unwrap()
}

fn gunzip(b: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    flate2::read::GzDecoder::new(b).read_to_end(&mut s).unwrap();
    s
}

fn brotli(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
        w.write_all(b).unwrap();
    }
    out
}

fn unbrotli(b: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    brotli::Decompressor::new(b, 4096).read_to_end(&mut s).unwrap();
    s
}

fn zstd(b: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(b, 3).unwrap()
}

fn unzstd(b: &[u8]) -> Vec<u8> {
    zstd::bulk::decompress(b, 1 << 28).unwrap()
}

struct Row {
    name: &'static str,
    size: usize,
    enc_us: f64,
    dec_us: f64,
}

/// Average time of one call in microseconds (repeats until at least 0.2 s has passed)
fn time_it<F: FnMut()>(mut f: F) -> f64 {
    f();
    let mut iters = 1usize;
    loop {
        let t = Instant::now();
        for _ in 0..iters {
            f();
        }
        let el = t.elapsed().as_secs_f64();
        if el > 0.2 || iters > 1 << 20 {
            return el * 1e6 / iters as f64;
        }
        iters *= 4;
    }
}

fn load_messages(files: &[String]) -> Vec<Value> {
    let mut msgs = Vec::new();
    for f in files {
        let b = read_input(f);
        if f.ends_with(".jsonl") || f.ends_with(".ndjson") {
            for (i, line) in b.split(|&c| c == b'\n').enumerate() {
                if line.iter().all(|c| c.is_ascii_whitespace()) {
                    continue;
                }
                msgs.push(serde_json::from_slice(line).unwrap_or_else(|e| die(format!("{f}:{}: {e}", i + 1))));
            }
        } else {
            msgs.push(serde_json::from_slice(&b).unwrap_or_else(|e| die(format!("{f}: {e}"))));
        }
    }
    msgs
}

pub fn run(o: &Opts) {
    if o.files.is_empty() {
        die("no input file (JSON, or JSON Lines with one message per line)");
    }
    let msgs = load_messages(&o.files);
    if msgs.is_empty() {
        die("no messages in the input");
    }
    let n = msgs.len();
    let mut rows: Vec<Row> = Vec::new();

    macro_rules! row {
        ($name:expr, $enc:expr, $dec:expr) => {{
            let enc = $enc;
            let dec = $dec;
            let encoded: Vec<Vec<u8>> = msgs.iter().map(|v| enc(v)).collect();
            for (b, v) in encoded.iter().zip(&msgs) {
                let back: Value = dec(b);
                if &back != v && !values_equal_loose(&back, v) {
                    die(format!("{}: the value changed in a round trip", $name));
                }
            }
            let size = encoded.iter().map(|b| b.len()).sum();
            let enc_us = time_it(|| {
                for v in &msgs {
                    std::hint::black_box(enc(v));
                }
            });
            let dec_us = time_it(|| {
                for b in &encoded {
                    std::hint::black_box(dec(b));
                }
            });
            rows.push(Row { name: $name, size, enc_us, dec_us });
        }};
    }

    let json = |v: &Value| serde_json::to_vec(v).unwrap();
    let unjson = |b: &[u8]| -> Value { serde_json::from_slice(b).unwrap() };
    let mp = |v: &Value| rmp_serde::to_vec(v).unwrap();
    let unmp = |b: &[u8]| -> Value { rmp_serde::from_slice(b).unwrap() };

    row!("JSON", json, unjson);
    row!("JSON + gzip", |v: &Value| gzip(&json(v)), |b: &[u8]| unjson(&gunzip(b)));
    row!("JSON + brotli", |v: &Value| brotli(&json(v)), |b: &[u8]| unjson(&unbrotli(b)));
    row!("JSON + zstd", |v: &Value| zstd(&json(v)), |b: &[u8]| unjson(&unzstd(b)));
    row!("MessagePack", mp, unmp);
    row!("MessagePack + gzip", |v: &Value| gzip(&mp(v)), |b: &[u8]| unmp(&gunzip(b)));
    row!("WirePack Dynamic", |v: &Value| wirepack::encode(v), |b: &[u8]| wirepack::decode(b).unwrap());
    row!("WirePack Dynamic + zstd", |v: &Value| zstd(&wirepack::encode(v)), |b: &[u8]| wirepack::decode(&unzstd(b))
        .unwrap());
    if let (Some(s), Some(m)) = (&o.schema, &o.message) {
        for v in &msgs {
            if let Err(e) = s.encode(m, v) {
                die(format!("the data does not match the schema: {e}"));
            }
        }
        row!("WirePack Schema", |v: &Value| s.encode(m, v).unwrap(), |b: &[u8]| s.decode(m, b).unwrap());
        row!("WirePack Schema + zstd", |v: &Value| zstd(&s.encode(m, v).unwrap()), |b: &[u8]| s
            .decode(m, &unzstd(b))
            .unwrap());
    }

    let json_size = rows[0].size as f64;
    println!("Messages: {n}, JSON total: {} B (average {:.0} B per message)\n", rows[0].size, json_size / n as f64);
    println!("| Format | Size (B) | vs JSON | Encode (µs/msg) | Decode (µs/msg) |");
    println!("|---|---:|---:|---:|---:|");
    for r in &rows {
        println!(
            "| {} | {} | {:.1}% | {:.2} | {:.2} |",
            r.name,
            r.size,
            r.size as f64 / json_size * 100.0,
            r.enc_us / n as f64,
            r.dec_us / n as f64
        );
    }
    if o.schema.is_some() {
        println!(
            "\nWirePack Schema is measured with the run-time schema (generated code is faster and produces the same bytes)."
        );
    }
    println!("Times include conversion from and to JSON values (serde_json::Value). Typed structs are faster.");
}

/// Through a schema, missing fields are filled with defaults and 1 may come back as 1.0,
/// so values with the same meaning count as equal
fn values_equal_loose(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| values_equal_loose(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            y.iter().all(|(k, v)| x.get(k).is_some_and(|w| values_equal_loose(w, v)))
        }
        _ => a == b,
    }
}
