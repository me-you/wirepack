# WirePack

English | [日本語](README.ja.md)

**Pack smarter. Send less.**

WirePack is an adaptive binary serialization format for Web API requests and responses.
*Schema optional. Optimization automatic.*

This crate is the Rust reference implementation: a library and the `wirepack` command.

```text
$ wirepack benchmark responses.jsonl
| Format                  | Size (B) | vs JSON |
| JSON                    |  1616188 |  100.0% |
| JSON + brotli           |   315339 |   19.5% |
| MessagePack             |  1327718 |   82.2% |
| WirePack Dynamic        |   320443 |   19.8% |
| WirePack Dynamic + zstd |   242610 |   15.0% |
```

WirePack is an independent format. It is not compatible with, and not an extension of,
MessagePack, CBOR or Protocol Buffers.

## Features

- **Adaptive** — arrays of objects with the same shape are stored column by column, and every column
  gets the encoding that fits its values: deltas for IDs and timestamps, dictionaries for repeated
  strings, shared prefixes and suffixes removed from URLs, ISO 8601 timestamps as integers, decimals as
  integers, booleans as bits. Nothing to configure.
- **Compact** — with every format compressed the same way, the smallest in 25 of 28 benchmark datasets
  with brotli or zstd, 27 with gzip and all 28 uncompressed. Without compression, it averages about 30% of
  the JSON size across those datasets. See [benchmarks](../benchmarks/COMPARISON.md).
- **Flexible** — use it without a schema like JSON (**WirePack Dynamic**), or share a schema like Protocol
  Buffers (**WirePack Schema**) for smaller messages and typed code. Fields can be added and removed at any time.
- **Streaming** — **WirePack Stream** sends values one after another (AI chat completions, live updates).
  Keys and strings are sent once per stream, so a typical chat delta shrinks from 84 bytes of JSON to 18 bytes.
- **Portable** — Rust, JavaScript / TypeScript, WebAssembly, Kotlin (Android, JVM), Swift (iOS, macOS) and
  Dart (Flutter) all decode each other's output. In canonical form they also write identical bytes for
  the same JSON value.
- **Compatible** — decoders keep reading every format revision ever written by a released encoder
  ([SPEC.md](SPEC.md)).

## Install

```sh
cargo install wirepack        # the command
cargo add wirepack            # the library
```

For the library alone, without the compression libraries the command uses:

```toml
[dependencies]
wirepack = { version = "0.1", default-features = false }
```

## Command

```sh
wirepack encode data.json -o data.wpk                    # JSON -> WirePack Dynamic
wirepack decode data.wpk --pretty                         # WirePack -> JSON
wirepack encode data.json -s api.wpsc -m TrackList -o data.wpk   # WirePack Schema
wirepack inspect data.wpk                                 # flavor, size, structure
wirepack benchmark responses.jsonl [-s api.wpsc -m TrackList]   # compare on your own data
wirepack encode --stream chunks.jsonl -o chat.wpk         # WirePack Stream (one frame per line)
wirepack decode --stream chat.wpk                         # -> JSON Lines
wirepack generate api.wpsc --rust src/api.rs --js web/api.js --kotlin Api.kt --swift Api.swift --dart lib/api.dart
wirepack generate --infer responses.json --name Root -o api.wpsc   # infer a schema from samples
```

`wirepack benchmark` reads JSON, or JSON Lines with one message (for example one API response) per line,
and compares size and speed with JSON, gzip, brotli, zstd and MessagePack.

## Library

### WirePack Dynamic (no schema)

```rust
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Track { id: i64, title: String, plays: u32 }

let bytes = wirepack::to_vec(&tracks)?;                  // any Serialize type
let tracks: Vec<Track> = wirepack::from_slice(&bytes)?;  // any Deserialize type (strings are borrowed when possible)

let bytes = wirepack::encode(&json_value);               // serde_json::Value
let value = wirepack::decode(&bytes)?;
```

For many messages of the same kind (one API endpoint), reuse an encoder: it remembers the encoding
chosen for each column and skips the comparison next time.

```rust
let mut enc = wirepack::Encoder::new();   // one per message type
let bytes = enc.to_vec(&response)?;
```

Structs, newtype structs, tuples, enums and maps work as they do with serde_json. Integers can have up to
64 bits (`i128` and `u128` are an error). Map keys can be strings, characters, booleans, integers and enum
variants without content; they are stored as strings. As with serde_json, integer and boolean keys cannot be
read inside types that serde buffers: `#[serde(tag = "...")]`, `#[serde(untagged)]` and `#[serde(flatten)]`.
With `#[serde(tag = "...", content = "...")]` this happens only when the content comes before the tag. The
canonical form sorts keys, so there it depends on the names (`type` / `data` is affected, `kind` / `value` is
not). Use string keys in these types.

### WirePack Schema

```text
// api.wpsc
message Track {
  id: i64 = 1;
  title: string = 2;
  album: Album? = 3;        // ? = optional (nullable)
  tags: [string] = 4;       // [T] = list
  updated_at: string = 5;   // ISO 8601 timestamps are stored as integers automatically
}
message Album { id: i64 = 1; name: string = 2; }
message TrackList { items: [Track] = 1; }
```

Types are `bool`, `i32`, `i64`, `u32`, `u64`, `f64`, `string` and message names. Never change or
reuse a field number; adding and removing fields is always safe.

```rust
// Generated code: wirepack generate api.wpsc --rust src/api.rs
mod api { include!("api.rs"); }
let bytes = wirepack::schema::to_vec(&list);
let list: api::TrackList = wirepack::schema::from_slice(&bytes)?;

// Or load the schema at run time
let schema = wirepack::schema_dyn::Schema::parse(&std::fs::read_to_string("api.wpsc")?)?;
let bytes = schema.encode("TrackList", &json_value)?;
let value = schema.decode("TrackList", &bytes)?;
```

Both produce the same bytes.

### WirePack Stream

For streaming responses such as AI chat completions. Each frame can be decoded as soon as it arrives.

```rust
use wirepack::stream::{StreamDecoder, StreamEncoder};

// Server: send each chunk as it is produced (Content-Type: application/vnd.wirepack-stream)
let mut enc = StreamEncoder::new();
for chunk in chunks {
    body.write_all(&enc.to_vec(&chunk)?)?;
}
body.write_all(&enc.end())?;

// Client: push bytes as they arrive, take out complete frames
let mut dec = StreamDecoder::new();
dec.push(&received);
while let Some(chunk) = dec.next_as::<Chunk>()? {
    // ...
}
```

A chat completion with 22 chunks takes 1,998 bytes as server-sent events and 596 bytes as a
WirePack stream (`cargo run --release --example stream_size`).

### Key dictionary

If both sides know the keys in advance, a shared `KeyDict` makes even the first message refer to keys by number.

```rust
let dict = wirepack::KeyDict::new(vec!["id".into(), "title".into()]);
let bytes = wirepack::encode_with_dict(&value, &dict);
let value = wirepack::decode_with_dict(&bytes, &dict)?;
```

### Canonical form

Languages keep object keys in different orders, and `1.0` and `1` are the same number in some of them
and not in others, so two implementations can write different (but equally decodable) bytes for the
same value. When the bytes themselves must match — to hash, sign or compare them — use the canonical
form: every implementation writes the same bytes for the same JSON value.

```rust
let a = wirepack::encode_canonical(&serde_json::json!({"b": 1.0, "a": 2}));
let b = wirepack::encode_canonical(&serde_json::json!({"a": 2, "b": 1}));
assert_eq!(a, b);
```

Keys are written in UTF-8 byte order and integral decimals up to 2^53 − 1 as integers; no state from
earlier messages is used ([SPEC.md §7](SPEC.md)). `wirepack encode --canonical` does the same from the
command line. WirePack Schema bytes do not depend on key order already.

### Untrusted input

Decoding never panics on bad input, and every decode call is limited: by default at most 10,000,000
values, a nesting depth of 128 and 64 MiB of string and key bytes (WirePack can describe many values and
long repeated strings in very few bytes, so the input size alone is not a limit). For input from outside,
set the limits to what your application expects:

```rust
let limits = wirepack::DecodeLimits { max_elements: 100_000, max_depth: 32, max_bytes: 4 << 20 };
let value = wirepack::decode_with_limits(&bytes, &limits)?;
```

`schema::from_slice_with_limits`, `Schema::decode_with_limits` and `StreamDecoder::set_limits` take the
same limits. `max_bytes` bounds the text decoded from the input: strings supplied by defaults for fields
missing from WirePack Schema data (including your own `Default` implementations) and schema field names
are not counted ([SPEC.md §5](SPEC.md)).

## HTTP

- Media type: `application/vnd.wirepack` (`wirepack::MEDIA_TYPE`), and `application/vnd.wirepack-stream`
  for streams (`wirepack::stream::MEDIA_TYPE`)
- File extensions: `.wpk` for payloads, `.wpsc` for schemas
- WirePack works well together with HTTP compression (brotli, zstd, gzip)
- A received response can be stored as it is (an offline cache, for example) and decoded later

## Notes

- **Numbers**: a column mixing integers and decimals is stored as decimals (JavaScript cannot tell `2.0`
  from `2`). `-0` is stored as `0`, like `JSON.stringify`.
- **Key order**: objects with the same keys in a different order still form a table; after decoding,
  their keys follow the order of the first row.
- **Single small messages**: WirePack Schema can be a few bytes larger than Protocol Buffers for a
  single tiny message (field numbers and lengths).

## Documentation

- [Format specification (SPEC.md)](SPEC.md)
- API: [docs.rs/wirepack](https://docs.rs/wirepack)
- [Changelog](CHANGELOG.md)

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
