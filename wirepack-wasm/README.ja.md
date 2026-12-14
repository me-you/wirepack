# WirePack for WebAssembly

[English](README.md) | 日本語

WirePack の Rust 版を WebAssembly にしたものです。単体では公開せず、npm パッケージ [`wirepack`](../wirepack-js) に同梱し、
`wirepack/wasm` から使います。ほかのすべての言語版と同じ形式を読み書きします。

全体の説明は[メインの README](../wirepack/README.ja.md)、形式は[仕様書](../wirepack/SPEC.md)を見てください。

## 使い方（npm パッケージから）

```js
import { initWasm } from "wirepack/wasm";

const wp = await initWasm();                 // Node.js は同梱の wirepack.wasm を読む。ブラウザは URL を渡す
const bytes = wp.encodeJson(jsonText);       // JSON テキスト → WirePack Dynamic
const text = wp.decodeToJson(bytes);         // WirePack → JSON テキスト
const canon = wp.encodeJson(jsonText, { canonical: true }); // どの実装でも同じバイト列

const schema = wp.loadSchema(schemaText);    // WirePack Schema（.wpsc）
const msg = schema.encodeJson("TrackList", jsonText);
const back = schema.decodeToJson("TrackList", msg);
```

- JSON テキストのまま変換するなら（サーバーやエッジ）、`encodeJson` は純粋な JavaScript 版の `JSON.parse` + `encode` より約 1.5 倍速いです。
- JS のオブジェクトを作る・読むなら、純粋な JavaScript 版のほうが速いです。
- canonical 形式（[SPEC.md §7](../wirepack/SPEC.md)）：`encodeJson(json, { canonical: true })` と `encode(value, { canonical: true })`。
  2^53 − 1 を超える整数値の JavaScript の数値は JSON テキストを通すと区別できないため、canonical モードの `encode` はエラーにします。
  その場合は純粋な JavaScript 版を使ってください。
- デコードには Rust 版と同じ上限があります（1 回あたり値 10,000,000 個、入れ子の深さ 128、文字列とキーの合計 64 MiB）。

## ビルド

```sh
rustup target add wasm32-unknown-unknown
./build.sh                                   # → pkg/wirepack.wasm
```

`wasm32-unknown-unknown` のターゲットがない場合、`build.sh` は標準ライブラリをソースからビルドします（`rust-src` が必要）。
`wasm-opt`（binaryen）があれば最適化し、約 20% 小さく、少し速くなります。
[`wirepack-js`](../wirepack-js) の `npm run build` が `pkg/wirepack.wasm` をパッケージにコピーします。

## 公開している関数

wasm-bindgen は使っていません。データは「WebAssembly のメモリ上のバイト列＋長さ」で渡し、結果は内部のバッファに入るので
`wp_out_ptr` / `wp_out_len` で読みます。戻り値は成功なら 0、失敗なら 1 です（失敗したときの結果はエラーメッセージ）。

| 関数 | 役割 |
|---|---|
| `wp_alloc(len)` / `wp_free(ptr, len)` | 入力用のメモリを確保・解放する |
| `wp_out_ptr()` / `wp_out_len()` | 直前の結果の場所 |
| `wp_encode_json(ptr, len)` | JSON テキスト → WirePack Dynamic |
| `wp_encode_json_canonical(ptr, len)` | JSON テキスト → canonical 形式の WirePack Dynamic |
| `wp_decode_json(ptr, len)` | WirePack → JSON テキスト |
| `wp_schema_load(ptr, len)` | スキーマを読み込む。結果はハンドル |
| `wp_s_encode_json(handle, name_len, ptr, len)` | JSON テキスト → WirePack Schema（入力は message 名＋JSON） |
| `wp_s_decode_json(handle, name_len, ptr, len)` | WirePack Schema → JSON テキスト（入力は message 名＋データ） |

JavaScript 側のラッパーは [`wirepack-js/src/wasm.ts`](../wirepack-js/src/wasm.ts) です。

## テスト

[`wirepack-js`](../wirepack-js) の相互運用テストで、このモジュール・純粋な JavaScript 版・Rust のコマンドが同じバイト列になることを確かめます。

```sh
./build.sh && (cd ../wirepack-js && npm run build && npm test)
```

## ライセンス

Apache License 2.0（[LICENSE-APACHE](../LICENSE-APACHE)）と MIT License（[LICENSE-MIT](../LICENSE-MIT)）のデュアルライセンスです。
