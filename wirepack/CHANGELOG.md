# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project follows [Semantic Versioning](https://semver.org/).

## [0.1.2] - 2026-12-23

No changes to the format: the encoded bytes are the same as before. All packages move to 0.1.2 together.

### Fixed

- Rust: reading a list of objects into structs with `#[serde(alias = "...")]` put values into the wrong
  fields, without an error, or failed. Fields are now always matched by name. Structs without an alias
  were not affected, nor was the encoded data. Matching by name makes long lists of structs with many
  integer fields slower to decode (`benchmarks/VERSIONS.md`); WirePack Schema is the fast path for those.
- Rust: `from_slice` (and `from_slice_with_limits` / `from_slice_with_dict`) can now read enums.
  Before, every enum failed with "invalid type", although `to_vec` wrote them. Enums are read the
  way serde_json writes them: a unit variant as its name, any other variant as an object with one key.
  Internally and adjacently tagged enums (`#[serde(tag = ...)]`) already worked and are now tested too.
- Rust: `from_slice` can now read newtype structs such as `struct Id(u64)`. Before, they failed with
  "invalid type" unless they were marked `#[serde(transparent)]`.
- Rust: `from_slice` can now read maps with boolean keys or integer keys of up to 64 bits, such as
  `BTreeMap<u32, T>`. Before, only string-like keys could be read, although `to_vec` wrote the others.
- Rust: `from_slice` now rejects an array with more elements than the type holds, as serde_json does.
  Before, reading `[1, 2, 3]` as `(u8, u8)`, `[u8; 2]`, a tuple struct or a struct dropped the extra
  elements without an error.

## [0.1.1] - 2026-12-14

No changes to the format or the APIs. All packages move to 0.1.1 together.

### Added

- Dart: an example (`example/example.dart`).

### Changed

- Kotlin: the Gradle daemon runs on JDK 17 (`gradle/gradle-daemon-jvm.properties`); the library still
  targets Java 8.

### Fixed

- Dart: the `LICENSE` file now contains the full Apache License 2.0 text, including its appendix, so it
  is detected as Apache-2.0 (it was detected as another license).
- Dart: a documentation comment whose angle brackets were read as HTML.

## [0.1.0] - 2026-12-14

- Initial release.
