//! `wirepack`: the WirePack command-line tool.
//!
//! ```text
//! wirepack encode <in.json> [-o out.wpk] [--schema api.wpsc --message Name] [--canonical]
//! wirepack decode <in.wpk> [-o out.json] [--schema api.wpsc --message Name] [--pretty]
//! wirepack encode --stream <in.jsonl> [-o out.wpk]     (one frame per line)
//! wirepack decode --stream <in.wpk> [-o out.jsonl]
//! wirepack inspect <in.wpk|in.wpk> [--schema api.wpsc --message Name]
//! wirepack benchmark <data.json|data.jsonl>... [--schema api.wpsc --message Name]
//! wirepack generate <api.wpsc> --rust api.rs --js api.js --kotlin Api.kt --swift Api.swift --dart api.dart
//! wirepack generate --infer <data.json> [--name Root] [-o api.wpsc]
//! ```

mod cli;

use serde_json::Value;
use std::io::{Read, Write};
use std::process::exit;
use wirepack::schema_dyn::Schema;

const USAGE: &str = "\
WirePack: adaptive binary serialization for Web APIs

Usage: wirepack <command> [options]

Commands:
  encode     JSON -> WirePack
  decode     WirePack -> JSON
  inspect    Show what is inside a WirePack payload
  benchmark  Compare size and speed with JSON, gzip, brotli, zstd and MessagePack on your data
  generate   Generate code from a schema (.wpsc), or infer a schema from JSON samples

Options for encode / decode / inspect / benchmark:
  -o, --out <file>        Output file [default: stdout]
  -s, --schema <file>     Use WirePack Schema with this schema file (.wpsc)
  -m, --message <name>    Message type in the schema (required with --schema)
  -p, --pretty            Pretty-print JSON (decode)
      --stream            WirePack Stream: encode JSON Lines (one frame per line), decode to JSON Lines
      --canonical         Canonical form (encode): the same bytes in every implementation
                          (keys in UTF-8 byte order, integral decimals as integers)
  -h, --help              Print help
  -V, --version           Print version

Use `-` as the input file to read from stdin. Run `wirepack generate --help` for code generation.
";

pub(crate) fn die(m: impl std::fmt::Display) -> ! {
    eprintln!("error: {m}");
    exit(1)
}

pub(crate) struct Opts {
    pub files: Vec<String>,
    pub out: Option<String>,
    pub schema: Option<Schema>,
    pub message: Option<String>,
    pub pretty: bool,
    pub stream: bool,
    pub canonical: bool,
}

fn parse_opts(args: &[String]) -> Opts {
    let mut o =
        Opts { files: vec![], out: None, schema: None, message: None, pretty: false, stream: false, canonical: false };
    let mut i = 0;
    let value = |i: usize, flag: &str| args.get(i + 1).cloned().unwrap_or_else(|| die(format!("{flag} needs a value")));
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--out" => {
                o.out = Some(value(i, "--out"));
                i += 2;
            }
            "-s" | "--schema" => {
                let p = value(i, "--schema");
                let src = std::fs::read_to_string(&p).unwrap_or_else(|e| die(format!("{p}: {e}")));
                o.schema = Some(Schema::parse(&src).unwrap_or_else(|e| die(format!("{p}: {e}"))));
                i += 2;
            }
            "-m" | "--message" => {
                o.message = Some(value(i, "--message"));
                i += 2;
            }
            "-p" | "--pretty" => {
                o.pretty = true;
                i += 1;
            }
            "--stream" => {
                o.stream = true;
                i += 1;
            }
            "--canonical" => {
                o.canonical = true;
                i += 1;
            }
            "-" => {
                o.files.push("-".into());
                i += 1;
            }
            a if a.starts_with('-') => die(format!("unknown option: {a}")),
            a => {
                o.files.push(a.to_string());
                i += 1;
            }
        }
    }
    if o.canonical && (o.stream || o.schema.is_some()) {
        die("--canonical applies to WirePack Dynamic (Schema bytes do not depend on key order already)");
    }
    if o.stream && o.schema.is_some() {
        die("--stream cannot be combined with --schema (streams carry WirePack Dynamic values)");
    }
    if o.schema.is_some() != o.message.is_some() {
        die("--schema and --message must be given together");
    }
    if let (Some(s), Some(m)) = (&o.schema, &o.message) {
        if !s.message_names().contains(&m.as_str()) {
            die(format!("message `{m}` is not in the schema (messages: {})", s.message_names().join(", ")));
        }
    }
    o
}

pub(crate) fn read_input(path: &str) -> Vec<u8> {
    if path == "-" {
        let mut b = Vec::new();
        std::io::stdin().read_to_end(&mut b).unwrap_or_else(|e| die(format!("stdin: {e}")));
        b
    } else {
        std::fs::read(path).unwrap_or_else(|e| die(format!("{path}: {e}")))
    }
}

fn write_output(path: Option<&str>, data: &[u8]) {
    match path {
        Some(p) if p != "-" => std::fs::write(p, data).unwrap_or_else(|e| die(format!("{p}: {e}"))),
        _ => {
            let mut out = std::io::stdout().lock();
            if out.write_all(data).and_then(|_| out.flush()).is_err() {
                exit(1)
            }
        }
    }
}

fn single_input(o: &Opts) -> &str {
    match o.files.as_slice() {
        [f] => f,
        [] => die("no input file (use `-` for stdin)"),
        _ => die("only one input file can be given"),
    }
}

fn encode(o: &Opts) {
    let f = single_input(o);
    if o.stream {
        let text = read_input(f);
        let mut enc = wirepack::stream::StreamEncoder::new();
        let mut out = Vec::new();
        for (i, line) in text.split(|&c| c == b'\n').enumerate() {
            if line.iter().all(|c| c.is_ascii_whitespace()) {
                continue;
            }
            let v: Value = serde_json::from_slice(line).unwrap_or_else(|e| die(format!("{f}:{}: {e}", i + 1)));
            out.extend(enc.encode(&v));
        }
        out.extend(enc.end());
        write_output(o.out.as_deref(), &out);
        return;
    }
    let v: Value = serde_json::from_slice(&read_input(f)).unwrap_or_else(|e| die(format!("{f}: {e}")));
    let out = match (&o.schema, &o.message) {
        (Some(s), Some(m)) => s.encode(m, &v).unwrap_or_else(|e| die(e)),
        _ if o.canonical => wirepack::encode_canonical(&v),
        _ => wirepack::encode(&v),
    };
    write_output(o.out.as_deref(), &out);
}

fn decode(o: &Opts) {
    let f = single_input(o);
    let b = read_input(f);
    if o.stream {
        let mut dec = wirepack::stream::StreamDecoder::new();
        dec.push(&b);
        let mut out = Vec::new();
        while let Some(v) = dec.next().unwrap_or_else(|e| die(format!("{f}: {e}"))) {
            out.extend(serde_json::to_vec(&v).unwrap());
            out.push(b'\n');
        }
        if dec.pending() > 0 {
            die(format!("{f}: the stream ends inside a frame"));
        }
        write_output(o.out.as_deref(), &out);
        return;
    }
    let v = match (&o.schema, &o.message) {
        (Some(s), Some(m)) => s.decode(m, &b).unwrap_or_else(|e| die(format!("{f}: {e}"))),
        _ => wirepack::decode(&b).unwrap_or_else(|e| die(format!("{f}: {e}"))),
    };
    let mut out = if o.pretty { serde_json::to_vec_pretty(&v) } else { serde_json::to_vec(&v) }.unwrap();
    out.push(b'\n');
    write_output(o.out.as_deref(), &out);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprint!("{USAGE}");
        exit(2)
    };
    let rest = &args[1..];
    match cmd.as_str() {
        "-h" | "--help" | "help" => print!("{USAGE}"),
        "-V" | "--version" => println!("wirepack {}", env!("CARGO_PKG_VERSION")),
        "generate" => cli::generate::run(rest),
        _ if rest.iter().any(|a| a == "-h" || a == "--help") => print!("{USAGE}"),
        "encode" => encode(&parse_opts(rest)),
        "decode" => decode(&parse_opts(rest)),
        "inspect" => cli::inspect::run(&parse_opts(rest)),
        "benchmark" => cli::benchmark::run(&parse_opts(rest)),
        _ => {
            eprintln!("error: unknown command: {cmd}\n");
            eprint!("{USAGE}");
            exit(2)
        }
    }
}
