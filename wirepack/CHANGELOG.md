# Changelog

All notable changes to this project are documented in this file.
The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project follows [Semantic Versioning](https://semver.org/).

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
