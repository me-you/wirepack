# WirePack — Adaptive Binary Serialization Format

[English](README.md) | 日本語

**Pack smarter. Send less.**

*Schema optional. Optimization automatic.*（スキーマは任意、最適化は自動）
WirePack は、Web API のリクエスト・レスポンス向けのバイナリシリアライズ形式です。同じ形のオブジェクトが並ぶ配列を列ごとにまとめ、
列ごとに値に合う符号化を自動で選びます。

- **Adaptive**：差分・辞書・共通部分の除去・日時や小数の整数化・真偽値のビット化を、列ごとに自動で選ぶ（設定不要）
- **Compact**：すべての形式を同じ方式で圧縮して比べると、28 種類のベンチマークデータのうち 25〜28 種類で最小（brotli・zstd：25、gzip：27、圧縮なし：28）
- **Flexible**：WirePack Dynamic（スキーマなし、JSON のように）、WirePack Schema（`.wpsc` のスキーマを共有、Protocol Buffers のように）、
  WirePack Stream（AI チャットなどのストリーミング応答）
- **Portable**：6 つの言語版が互いの出力を読める。canonical 形式なら同じバイト列を出力する
- **Compatible**：公開した形式リビジョンはすべて読み続ける

WirePack は独立した形式で、MessagePack との互換性はなく、その拡張でもありません。

| ディレクトリ | 内容 | 公開先 |
|---|---|---|
| [`wirepack`](wirepack) | Rust 版のライブラリとコマンド `wirepack`（リファレンス実装）、[仕様書](wirepack/SPEC.md) | [crates.io `wirepack`](https://crates.io/crates/wirepack) |
| [`wirepack-js`](wirepack-js) | JavaScript / TypeScript 版（ブラウザ・Node.js・エッジ）。WebAssembly 版を同梱 | [npm `wirepack`](https://www.npmjs.com/package/wirepack) |
| [`wirepack-wasm`](wirepack-wasm) | Rust 版を WebAssembly にしたもの（npm パッケージに同梱） | — |
| [`wirepack-kotlin`](wirepack-kotlin) | Kotlin 版（Android・JVM） | [Maven Central `io.github.me-you:wirepack`](https://central.sonatype.com/artifact/io.github.me-you/wirepack) |
| [`wirepack-swift`](wirepack-swift) | Swift 版（iOS・macOS） | Swift Package Manager（このリポジトリ） |
| [`wirepack-dart`](wirepack-dart) | Dart 版（Flutter） | [pub.dev `wirepack`](https://pub.dev/packages/wirepack) |
| [`benchmarks`](benchmarks) | JSON・MessagePack・CBOR・Protocol Buffers との比較 | — |

最初に [`wirepack/README.ja.md`](wirepack/README.ja.md) を読んでください。各言語版の使い方は、それぞれのディレクトリの README.ja.md にあります。

## ドキュメント

- [形式の仕様書（SPEC.md、英語）](wirepack/SPEC.md)
- Rust の API：[docs.rs/wirepack](https://docs.rs/wirepack)
- [ベンチマーク（COMPARISON.md、英語）](benchmarks/COMPARISON.md)
- [変更履歴（CHANGELOG.md、英語）](wirepack/CHANGELOG.md)

## ビルドとテスト

すべての言語版がテストを通過しています。Rust・JavaScript / WebAssembly・Kotlin・Swift・Dart のすべてで、相互運用テストの
全ケースが Rust 版と同じバイト列になります。

`tools/run_local_tests.sh` は、インストール済みのツールで下の確認をすべて実行し（入っていないツールの手順は飛ばします）、
失敗があれば終了コード 1 で終わります。ログは `test-logs/` に出ます。Mac では Finder で `tools/run_local_tests.command` を
ダブルクリックすると、ターミナルで実行できます。手順を 1 つずつ実行する場合：

```sh
cd wirepack && cargo test --release && cargo build --release
cd ../wirepack-wasm && ./build.sh
cd ../wirepack-js && npm install && npm run build && npm test            # Rust ⇔ JS ⇔ WASM
cd .. && python3 tools/prepare_interop_tests.py /tmp/wirepack_cases      # Kotlin・Swift・Dart 用のケース
cd wirepack-kotlin && ./build-local.sh src/test/kotlin /tmp/wirepack_cases/kotlin \
  && java -cp build/main:build/test:<kotlin-stdlib.jar> InteropTestKt /tmp/wirepack_cases
cd ../wirepack-swift && WIREPACK_CASES=/tmp/wirepack_cases swift test
cd ../wirepack-dart && dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
```

## ライセンス

[Apache License 2.0](LICENSE-APACHE) と [MIT License](LICENSE-MIT) のデュアルライセンスです。どちらかを選んで利用できます。

特に明示しない限り、このプロジェクトへの取り込みを意図して提出された貢献は、Apache-2.0 ライセンスの定義に従い、
追加の条件なしに上記のデュアルライセンスで提供されるものとします。
