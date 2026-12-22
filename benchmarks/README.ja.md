# WirePack のベンチマーク

[English](README.md) | 日本語

WirePack のサイズと速度を、JSON（そのまま・gzip・brotli・zstd）、MessagePack、CBOR、Protocol Buffers と比べます。
結果は [COMPARISON.md](COMPARISON.md)（英語）にあります。このディレクトリはパッケージとしては公開しません。

| パス | 内容 |
|------|------|
| `data/synth/` | Web API を模した 13 種類の合成データ（JSON・`.wpsc`・`.proto`）。`../wirepack-js/bench/datasets.mjs` で生成 |
| `data/realschema/` | 実データ用に推定したスキーマ（`wirepack generate --infer`） |
| `data/real/` | simdjson のベンチマークにある実データの JSON 15 種類（`data/fetch_real.sh` で取得。リポジトリには含めない） |
| `samples/` | テストと `src/bench.rs` で使う音楽 API のサンプル |
| `src/bench_typed/` | 生成した構造体を使う Rust のベンチマーク（`data/gen_typed.py`） |
| `src/bench_structs/` | データの形ごとに Rust の構造体へのデコードを測り、版どうしを比べる（[VERSIONS.md](VERSIONS.md)、英語） |

```sh
data/fetch_real.sh                                   # 実データを取得
(cd ../wirepack && cargo build --release)
python3 data/gen_typed.py                            # src/bench_typed を作り直す
cargo run --release --bin bench_typed                # Rust（構造体）→ data/rust_typed.json
python3 data/run_rust.py                             # Rust のコマンド → data/rust_measure.json
(cd ../wirepack-js && npm run build && node bench/compare.mjs)          # Node.js
(cd ../wirepack-js && node bench/browser/run.mjs)                       # Chromium（Playwright が必要）
python3 data/make_report.py                          # → COMPARISON.md
python3 data/compare_versions.py v0.1.1 .            # ライブラリの版どうしの比較 → VERSIONS.md
```
