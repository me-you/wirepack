//! `wirepack inspect`: what is inside a WirePack payload.
//!
//! Shows the flavor (Dynamic or Schema), the format revision and the size. A Dynamic payload
//! (or a Schema payload with `--schema`) is decoded and its structure is outlined. Without
//! a schema, a Schema payload shows its top-level fields (number, wire kind, size).

use crate::{Opts, die, read_input};
use serde_json::Value;
use wirepack::schema::{self, VERSION_S, VERSION_S2, WT_BITS, WT_INT, WT_ISO_MS, WT_ISO_S, WT_LEN};

pub fn run(o: &Opts) {
    let f = match o.files.as_slice() {
        [f] => f.as_str(),
        [] => die("no input file (use `-` for stdin)"),
        _ => die("only one input file can be given"),
    };
    let b = read_input(f);
    let Some(&first) = b.first() else { die(format!("{f}: empty input")) };
    match first {
        1 | 2 => {
            println!("Flavor:   WirePack Dynamic");
            println!("Revision: {first}");
            println!("Size:     {} B", b.len());
            let v = wirepack::decode(&b).unwrap_or_else(|e| die(format!("{f}: {e}")));
            print_json_size(&v, b.len());
            println!("\nStructure:");
            outline(&v, "", 0);
        }
        VERSION_S | VERSION_S2 => {
            println!("Flavor:   WirePack Schema");
            println!("Revision: {}", if first == VERSION_S { 1 } else { 2 });
            println!("Size:     {} B", b.len());
            if let (Some(s), Some(m)) = (&o.schema, &o.message) {
                let v = s.decode(m, &b).unwrap_or_else(|e| die(format!("{f}: {e}")));
                println!("Message:  {m}");
                print_json_size(&v, b.len());
                println!("\nStructure:");
                outline(&v, "", 0);
            } else {
                top_fields(&b, first == VERSION_S2);
                println!("\nPass --schema <file.wpsc> --message <Name> to decode the fields.");
            }
        }
        wirepack::stream::MAGIC => stream(f, &b),
        _ => die(format!("{f}: not a WirePack payload (first byte 0x{first:02x})")),
    }
}

fn stream(f: &str, b: &[u8]) {
    let mut dec = wirepack::stream::StreamDecoder::new();
    dec.push(b);
    let mut frames = Vec::new();
    let mut json = 0usize;
    let mut last = b.len();
    while let Some(v) = dec.next().unwrap_or_else(|e| die(format!("{f}: {e}"))) {
        let left = dec.pending();
        frames.push(last - left);
        last = left;
        json += serde_json::to_vec(&v).unwrap().len();
    }
    println!("Flavor:   WirePack Stream");
    println!("Revision: {}", b.get(1).copied().unwrap_or(0));
    println!("Size:     {} B", b.len());
    println!("Frames:   {}{}", frames.len(), if dec.is_ended() { " (ended)" } else { " (no end marker)" });
    if !frames.is_empty() {
        let max = frames.iter().max().unwrap();
        let min = frames.iter().min().unwrap();
        println!(
            "Frame size: min {min} B, max {max} B, average {:.1} B",
            frames.iter().sum::<usize>() as f64 / frames.len() as f64
        );
        println!("As JSON:  {json} B (WirePack is {:.1}% of that)", 100.0 * b.len() as f64 / json.max(1) as f64);
    }
    if dec.pending() > 0 {
        println!("Warning:  {} bytes of an incomplete frame at the end", dec.pending());
    }
}

fn print_json_size(v: &Value, size: usize) {
    let json = serde_json::to_vec(v).unwrap().len();
    println!("As JSON:  {json} B (WirePack is {:.1}% of that)", 100.0 * size as f64 / json.max(1) as f64);
}

fn top_fields(b: &[u8], v2: bool) {
    let mut p = if v2 { schema::sub_v2(&b[1..]) } else { wirepack::dynamic::P::new(&b[1..]) };
    match schema::read_fields(&mut p, 1) {
        Ok(fields) => {
            println!("\nTop-level fields ({}):", fields.len());
            println!("  {:>6}  {:<10}  {:>10}", "number", "kind", "bytes");
            for (num, wt, data) in fields {
                let kind = match wt {
                    WT_INT => "integer",
                    WT_BITS => "bits",
                    WT_LEN => "length",
                    WT_ISO_S => "time (s)",
                    WT_ISO_MS => "time (ms)",
                    _ => "data",
                };
                println!("  {num:>6}  {kind:<10}  {:>10}", data.len());
            }
        }
        Err(e) => die(e),
    }
}

fn kind(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(_) => "boolean".into(),
        Value::Number(n) if n.is_f64() => "number".into(),
        Value::Number(_) => "integer".into(),
        Value::String(_) => "string".into(),
        Value::Array(a) => format!("array[{}]", a.len()),
        Value::Object(m) => format!("object ({} keys)", m.len()),
    }
}

/// Prints the structure of a value. For arrays, only the first element is expanded.
fn outline(v: &Value, name: &str, depth: usize) {
    const MAX_DEPTH: usize = 6;
    const MAX_KEYS: usize = 40;
    let pad = "  ".repeat(depth + 1);
    let label = if name.is_empty() { String::new() } else { format!("{name}: ") };
    match v {
        Value::Array(a) => {
            let inner = a.first().map(|x| format!(" of {}", kind(x))).unwrap_or_default();
            println!("{pad}{label}array[{}]{inner}", a.len());
            if let Some(Value::Object(m)) = a.first() {
                if depth < MAX_DEPTH {
                    for (k, x) in m.iter().take(MAX_KEYS) {
                        outline(x, k, depth + 1);
                    }
                    if m.len() > MAX_KEYS {
                        println!("{pad}  ... {} more keys", m.len() - MAX_KEYS);
                    }
                }
            }
        }
        Value::Object(m) => {
            println!("{pad}{label}object ({} keys)", m.len());
            if depth < MAX_DEPTH {
                for (k, x) in m.iter().take(MAX_KEYS) {
                    outline(x, k, depth + 1);
                }
                if m.len() > MAX_KEYS {
                    println!("{pad}  ... {} more keys", m.len() - MAX_KEYS);
                }
            }
        }
        _ => println!("{pad}{label}{}", kind(v)),
    }
}
