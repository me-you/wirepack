# WirePack — Adaptive Binary Serialization Format

English | [日本語](README.ja.md)

**Pack smarter. Send less.**

*Schema optional. Optimization automatic.* WirePack is a binary serialization format for Web API
requests and responses. Arrays of objects with the same shape are stored column by column, and every
column automatically gets the encoding that fits its values.

- **Adaptive** — deltas, dictionaries, shared prefixes, timestamps and decimals as integers, bits for booleans; chosen per column, nothing to configure
- **Compact** — with every format compressed the same way, the smallest in 25 to 28 of 28 benchmark datasets (brotli / zstd: 25, gzip: 27, uncompressed: 28)
- **Flexible** — WirePack Dynamic (no schema, like JSON), WirePack Schema (shared `.wpsc` schema, like Protocol Buffers) and WirePack Stream (AI chat and other streaming responses)
- **Portable** — six implementations that read each other's output, and write identical bytes in canonical form
- **Compatible** — every released format revision stays readable

WirePack is an independent format, not compatible with or an extension of MessagePack.

| Directory | Contents | Published as |
|-----------|----------|--------------|
| [`wirepack`](wirepack) | Rust library and the `wirepack` command (reference implementation), [specification](wirepack/SPEC.md) | [crates.io `wirepack`](https://crates.io/crates/wirepack) |
| [`wirepack-js`](wirepack-js) | JavaScript / TypeScript (browsers, Node.js, edge), with the WebAssembly build | [npm `wirepack`](https://www.npmjs.com/package/wirepack) |
| [`wirepack-wasm`](wirepack-wasm) | WebAssembly build of the Rust implementation (bundled in the npm package) | — |
| [`wirepack-kotlin`](wirepack-kotlin) | Kotlin (Android, JVM) | [Maven Central `io.github.me-you:wirepack`](https://central.sonatype.com/artifact/io.github.me-you/wirepack) |
| [`wirepack-swift`](wirepack-swift) | Swift (iOS, macOS) | Swift Package Manager (this repository) |
| [`wirepack-dart`](wirepack-dart) | Dart (Flutter) | [pub.dev `wirepack`](https://pub.dev/packages/wirepack) |
| [`benchmarks`](benchmarks) | Benchmarks against JSON, MessagePack, CBOR and Protocol Buffers | — |

Start with [`wirepack/README.md`](wirepack/README.md).

## Documentation

- [Format specification (SPEC.md)](wirepack/SPEC.md)
- Rust API: [docs.rs/wirepack](https://docs.rs/wirepack)
- [Benchmarks (COMPARISON.md)](benchmarks/COMPARISON.md)
- [Changelog](wirepack/CHANGELOG.md)

## Build and test

All implementations pass the tests: Rust, JavaScript / WebAssembly, Kotlin, Swift and Dart produce the
same bytes as the Rust implementation for every interoperability case.

`tools/run_local_tests.sh` runs every check below for the toolchains that are installed (missing ones are
skipped) and exits with 1 if a check fails. Logs go to `test-logs/`. On a Mac, double-click
`tools/run_local_tests.command` in Finder to run it in Terminal. The steps one by one:

```sh
cd wirepack && cargo test --release && cargo build --release
cd ../wirepack-wasm && ./build.sh
cd ../wirepack-js && npm install && npm run build && npm test            # Rust <-> JS <-> WASM
cd .. && python3 tools/prepare_interop_tests.py /tmp/wirepack_cases      # cases for Kotlin, Swift, Dart
cd wirepack-kotlin && ./build-local.sh src/test/kotlin /tmp/wirepack_cases/kotlin \
  && java -cp build/main:build/test:<kotlin-stdlib.jar> InteropTestKt /tmp/wirepack_cases
cd ../wirepack-swift && WIREPACK_CASES=/tmp/wirepack_cases swift test
cd ../wirepack-dart && dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this project by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
