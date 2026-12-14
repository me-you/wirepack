# WirePack for Swift (iOS, macOS)

English | [日本語](README.ja.md)

The Swift implementation of WirePack, an adaptive binary serialization format for Web APIs. It reads and
writes the same format as the Rust implementation (identical bytes in canonical form). Swift 5.7 or later, iOS 13 / macOS 10.15 or later; no
dependencies besides Foundation.

See the [main README](../wirepack/README.md) for an overview and the [specification](../wirepack/SPEC.md).

> **Status**: tested. The interoperability tests below pass on macOS: every case produces the same
> bytes as the Rust implementation, and the shared decoder test vectors pass.

## Setup

In Xcode, choose *Add Package Dependencies* and enter `https://github.com/me-you/wirepack`
(the package manifest is at the repository root). You can also copy the files in `Sources/WirePack/`.

## WirePack Schema (typed)

```sh
wirepack generate api.wpsc --swift Api.swift [--swift-namespace Api]
```

Each message becomes an `Equatable` struct (field names in camelCase).

```swift
let list = try TrackList.decode(responseData)   // Data or [UInt8]
let body = try profile.encodeData()              // Data (encode() returns [UInt8])
```

| Schema type | Swift type |
|---|---|
| bool / i32 / i64 / u32 / u64 / f64 / string | Bool / Int32 / Int64 / UInt32 / UInt64 / Double / String |
| T? | T? |
| [T] | [T] |

Fields that contain their own message without going through a list are boxed internally (`Indirect`);
using them is unchanged.

## WirePack Schema (loaded at run time)

```swift
let schema = try WirePackSchema(schemaText)
let bytes = try schema.encode("Track", ["id": 1, "title": "Intro"])
let track = try schema.decode("Track", bytes)   // WirePackValue
```

## WirePack Dynamic (no schema)

```swift
let bytes: [UInt8] = try WirePackDynamic.encode(["items": [["id": 1, "name": "a"]]])
let value = try WirePackDynamic.decode(bytes)   // WirePackValue
let v2 = try WirePackValue(any: try JSONSerialization.jsonObject(with: jsonData))
```

`WirePackValue` is `.null / .bool / .int(Int64) / .uint(UInt64) / .double / .string / .array / .object`
(objects keep their key order). Only unsigned integers of 2^63 or more become `.uint`.

## WirePack Stream (AI chat and other streaming responses)

```swift
// iOS 15 / macOS 12: read frames as they arrive
let (bytes, _) = try await URLSession.shared.bytes(for: request)
try await StreamDecoder().read(bytes) { chunk in
    if case .string(let text)? = chunk["delta"]?["text"] { output += text }
}

// Or push bytes yourself
let decoder = StreamDecoder()
decoder.push(data)
while let chunk = try decoder.next() { /* ... */ }

// Encoding
let enc = StreamEncoder()
var out = try enc.encode(chunk)
out += enc.end()
```

Media type: `WirePackStream.mediaType` (`application/vnd.wirepack-stream`).

## Canonical form and decode limits

```swift
// The same bytes in every implementation for the same JSON value (to hash, sign or compare them):
// keys in UTF-8 byte order, .double values like 1.0 as integers
let bytes = try WirePackDynamic.encodeCanonical(value)

// Every decode call is limited (default: 10,000,000 values, nesting depth 128, 64 MiB of string and key bytes); change it per call
let v = try WirePackDynamic.decode(bytes, limits: DecodeLimits(maxDepth: 32, maxElements: 100_000, maxBytes: 4 << 20))
let t = try Track.codec.decode(bytes, limits: DecodeLimits(maxDepth: 32))   // WirePack Schema
let dec = StreamDecoder(limits: DecodeLimits(maxDepth: 32))                   // WirePack Stream
```

Without `encodeCanonical`, every implementation still decodes the bytes, but they can differ between
implementations (key order, `1.0` versus `1`). See [SPEC.md §5 and §7](../wirepack/SPEC.md).

## Tests (on a Mac)

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
WIREPACK_CASES=/tmp/wirepack_cases swift test
```

The tests check that Dynamic, the canonical form, the run-time schema, the generated structs and Stream
produce the same bytes as Rust for every case, and run the shared decoder test vectors
(`wirepack/tests/data/vectors.json`).

## License

Licensed under either of [Apache License, Version 2.0](../LICENSE-APACHE) or [MIT license](../LICENSE-MIT) at your option.
