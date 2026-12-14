# WirePack for Dart (Flutter)

English | [日本語](README.ja.md)

The Dart implementation of WirePack, an adaptive binary serialization format for Web APIs. It reads and
writes the same format as the Rust implementation (identical bytes in canonical form). Dart 3 or later; works in Flutter on iOS, Android and desktop.
On the Web, Dart integers have 53 bits, so integers beyond 2^53 are not exact there.

See the [main README](../wirepack/README.md) for an overview and the [specification](../wirepack/SPEC.md).

> **Status**: tested. The interoperability tests below pass: every case produces the same bytes as the
> Rust implementation, and the shared decoder test vectors pass.

## Setup

```sh
dart pub add wirepack       # or: flutter pub add wirepack
```

## WirePack Schema (typed)

```sh
wirepack generate api.wpsc --dart lib/api.dart
```

Each message becomes an immutable class (`const` constructor, value equality; field names in camelCase).

```dart
final list = TrackList.decode(response.bodyBytes);   // Uint8List
final body = profile.encode();                        // Uint8List
```

| Schema type | Dart type |
|---|---|
| bool / i32 / i64 / u32 / f64 / string | bool / int / int / int / double / String |
| u64 | int (the 64-bit pattern; values of 2^63 or more are negative) |
| T? | T? |
| [T] | List<T> |

## WirePack Schema (loaded at run time)

```dart
final schema = Schema.parse(schemaText);
final bytes = schema.encode('Track', {'id': 1, 'title': 'Intro'});
final track = schema.decode('Track', bytes);   // Map<String, Object?>
```

## WirePack Dynamic (no schema)

```dart
final bytes = WirePack.encode({'items': [{'id': 1, 'name': 'a'}]});
final value = WirePack.decode(bytes);   // Map / List / int / double / String / bool / null
```

## WirePack Stream (AI chat and other streaming responses)

```dart
// With package:http — read frames as they arrive
final response = await client.send(request);
await for (final chunk in StreamDecoder().bind(response.stream)) {
  final delta = (chunk as Map)['delta'];
  if (delta != null) output.write(delta['text']);
}

// Or push bytes yourself
final decoder = StreamDecoder();
decoder.push(bytes);
for (var v = decoder.next(); !identical(v, streamNone); v = decoder.next()) {
  // ...
}

// Encoding
final enc = StreamEncoder();
sink.add(enc.encode(chunk));
sink.add(enc.end());
```

Media type: `WirePackStream.mediaType` (`application/vnd.wirepack-stream`).

## Canonical form and decode limits

```dart
// The same bytes in every implementation for the same JSON value (to hash, sign or compare them):
// keys in UTF-8 byte order, doubles like 1.0 as integers
final bytes = WirePack.encodeCanonical(value);

// Every decode call is limited (default: 10,000,000 values, nesting depth 128, 64 MiB of string and key bytes); change it per call
final v = WirePack.decode(bytes, limits: const DecodeLimits(maxDepth: 32, maxElements: 100000, maxBytes: 4 << 20));
final t = Track.codec.decode(bytes, limits: const DecodeLimits(maxDepth: 32)); // WirePack Schema
final dec = StreamDecoder(limits: const DecodeLimits(maxDepth: 32));          // WirePack Stream
```

Without `encodeCanonical`, every implementation still decodes the bytes, but they can differ between
implementations (key order, `1.0` versus `1`). See [SPEC.md §5 and §7](../wirepack/SPEC.md).

## Tests

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
