# WirePack for Kotlin (Android, JVM)

English | [日本語](README.ja.md)

The Kotlin implementation of WirePack, an adaptive binary serialization format for Web APIs. It reads and
writes the same format as the Rust implementation (identical bytes in canonical form). It uses no Android APIs and has no dependencies besides the
Kotlin standard library, so it works in Android apps (minSdk 21) and on JVM servers alike.

See the [main README](../wirepack/README.md) for an overview and the [specification](../wirepack/SPEC.md).

## Setup

Add the dependency from Maven Central:

```kotlin
dependencies {
    implementation("io.github.me-you:wirepack:0.1.0")
}
```

You can also add this directory as a Gradle module (`implementation(project(":wirepack"))`), or copy the
files in `src/main/kotlin/wirepack/` into your module.

## WirePack Schema (typed)

```sh
wirepack generate api.wpsc --kotlin app/src/main/java/com/example/api/Api.kt --kotlin-package com.example.api
```

Each message becomes a data class (field names in camelCase).

```kotlin
val list = TrackList.decode(responseBytes)   // ByteArray -> TrackList
val bytes = profile.encode()                  // -> ByteArray
```

| Schema type | Kotlin type |
|---|---|
| bool / i32 / i64 / u32 / u64 / f64 / string | Boolean / Int / Long / Long / ULong / Double / String |
| T? | T? |
| [T] | List<T> |

## WirePack Schema (loaded at run time)

```kotlin
val schema = Schema.parse(schemaText)
val bytes = schema.encode("Track", mapOf("id" to 1L, "title" to "Intro"))
val track: Map<String, Any?> = schema.decode("Track", bytes)
```

## WirePack Dynamic (no schema)

```kotlin
val bytes = WirePack.encode(mapOf("items" to listOf(mapOf("id" to 1, "name" to "a"))))
val value = WirePack.decode(bytes)   // Map / List / Long / Double / String / Boolean / null
```

Decoded integers are `Long` (`BigInteger` for unsigned integers of 2^63 or more), decimals are `Double`,
and objects are `Map<String, Any?>` keeping the key order.

## WirePack Stream (AI chat and other streaming responses)

```kotlin
// With OkHttp: read frames as they arrive
val decoder = StreamDecoder()
response.body!!.byteStream().use { input ->
    decoder.readAll(input) { chunk -> onChunk(chunk as Map<*, *>) }
}

// Or push bytes yourself
decoder.push(bytes)
while (true) {
    val v = decoder.next()
    if (v === StreamDecoder.NONE) break
    // ...
}

// Encoding
val enc = StreamEncoder()
out.write(enc.encode(chunk))
out.write(enc.end())
```

Media type: `WirePackStream.MEDIA_TYPE` (`application/vnd.wirepack-stream`).

## Canonical form and decode limits

```kotlin
// The same bytes in every implementation for the same JSON value (to hash, sign or compare them):
// keys in UTF-8 byte order, Double values like 1.0 as integers
val bytes = WirePack.encodeCanonical(value)

// Every decode call is limited (default: 10,000,000 values, nesting depth 128, 64 MiB of string and key bytes); change it per call
val v = WirePack.decode(bytes, limits = DecodeLimits(maxDepth = 32, maxElements = 100_000, maxBytes = 4L shl 20))
val t = Track.CODEC.decode(bytes, DecodeLimits(maxDepth = 32))   // WirePack Schema
val dec = StreamDecoder(limits = DecodeLimits(maxDepth = 32))      // WirePack Stream
```

Without `encodeCanonical`, every implementation still decodes the bytes, but they can differ between
implementations (key order, `1.0` versus `1`). See [SPEC.md §5 and §7](../wirepack/SPEC.md).

## Notes

- Corrupt data and data of another format throw `WirePackException`.
- With Retrofit / OkHttp, pass `body.bytes()` to `decode`, and send `encode()` results with the
  `application/vnd.wirepack` Content-Type.

## Tests

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
./build-local.sh src/test/kotlin /tmp/wirepack_cases/kotlin
java -cp build/main:build/test:<kotlin-stdlib.jar> InteropTestKt /tmp/wirepack_cases
```

All 48 cases (Dynamic, canonical form, run-time schema, generated data classes and Stream) produce the same
bytes as Rust, and the shared decoder test vectors (`wirepack/tests/data/vectors.json`) pass.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
