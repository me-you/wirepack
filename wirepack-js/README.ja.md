# WirePack for JavaScript / TypeScript

[English](README.md) | 日本語

**Pack smarter. Send less.** WirePack は、Web API のリクエスト・レスポンス向けの適応型バイナリシリアライズ形式です
（スキーマは任意、最適化は自動）。このパッケージは純粋な JavaScript の実装で、Rust 版を WebAssembly にした版も同梱しています。
ブラウザ・Node.js・Deno・Bun・エッジ環境で動き、ほかのすべての言語版の出力を読めます。canonical 形式なら同じバイト列を出力します。

全体の説明は[メインの README](../wirepack/README.ja.md)、形式は[仕様書](../wirepack/SPEC.md)を見てください。

```sh
npm install wirepack
```

## WirePack Dynamic（スキーマなし）

```js
import { encode, decode } from "wirepack";

const bytes = encode({ items: [{ id: 1, title: "Intro" }, { id: 2, title: "Outro" }] });
const value = decode(bytes);
```

2^53 を超える整数は `bigint` で渡せて、`bigint` で返ります。

## WirePack Schema

コマンド `wirepack`（`cargo install wirepack`）で、スキーマから型付きのコードを生成します。

```sh
wirepack generate api.wpsc --js src/api.js      # api.js と api.d.ts を出力
```

```js
import { TrackList } from "./api.js";
const bytes = TrackList.encode(list);
const list2 = TrackList.decode(bytes);
```

実行時にスキーマを読み込むこともできます。

```js
import { loadSchema } from "wirepack";
const { TrackList } = loadSchema(await (await fetch("/api.wpsc")).text());
```

## WirePack Stream（AI チャットなどのストリーミング応答）

```js
import { StreamEncoder, readStream, STREAM_MEDIA_TYPE } from "wirepack";

// サーバー（Node.js）
res.setHeader("Content-Type", STREAM_MEDIA_TYPE);
const enc = new StreamEncoder();
for await (const chunk of completion) res.write(enc.encode(chunk));
res.end(enc.end());

// ブラウザ
const response = await fetch("/chat", { method: "POST", body });
for await (const chunk of readStream(response.body)) {
  if (chunk.type === "content_block_delta") output.append(chunk.delta.text);
}
```

キー名と文字列は 1 本のストリームで 1 回しか送らないので、2 回目以降のチャンクはほぼ本文だけのサイズになります。
WebSocket など、ほかの通信手段では `StreamDecoder`（`push(bytes)` と `next()`）を使います。

## キー辞書

```js
import { KeyDict, encode, decode } from "wirepack";
const dict = new KeyDict(["id", "title"]);      // 相手とまったく同じ一覧を共有する
const bytes = encode(value, { dict });
const value2 = decode(bytes, { dict });
```

## WebAssembly 版

```js
import { initWasm } from "wirepack/wasm";
const wp = await initWasm();            // Node.js は同梱の wirepack.wasm を読む。ブラウザは URL を渡す
const bytes = wp.encodeJson(jsonText);  // JSON テキスト → WirePack（JS のオブジェクトを作らない）
const text = wp.decodeToJson(bytes);
```

- JS のオブジェクトを作る・読むなら、純粋な JavaScript 版のほうが速いです。
- JSON テキストのまま変換するなら（サーバーやエッジ）、`encodeJson` は `JSON.parse` + `encode` より約 1.5 倍速いです。

## canonical 形式とデコードの上限

```js
// どの実装でも、同じ JSON の値から同じバイト列になる（ハッシュ・署名・比較用）。
// オブジェクトのキーは、オブジェクト内の順序に関係なく UTF-8 のバイト順
const bytes = encode(value, { canonical: true });

// デコード 1 回ごとに上限がある（既定: 値 10,000,000 個、入れ子の深さ 128、文字列とキーの合計 64 MiB）。呼び出しごとに変えられる
const v = decode(bytes, { limits: { maxElements: 100_000, maxDepth: 32, maxBytes: 4 << 20 } });
const t = Track.decode(bytes, { maxDepth: 32 });           // WirePack Schema
const dec = new StreamDecoder({ limits: { maxDepth: 32 } }); // WirePack Stream
```

`canonical` を付けなくてもどの実装でもデコードできますが、実装によってバイト列が変わることがあります（キーの順序）。
WebAssembly 版も canonical なバイト列を出力できます（`wp.encode(value, { canonical: true })`・`wp.encodeJson(json, { canonical: true })`）。
ただし JSON テキストを受け取るため `2 ** 60` と `2n ** 60n` を区別できず、canonical モードでは 2^53 − 1 を超える整数値の数値をエラーにします。
その場合は純粋な JavaScript 版の `encode` を使ってください。また、デコード 1 回ごとに文字列とキーの合計にも上限があります（既定 64 MiB、`maxBytes`）。
詳しくは [SPEC.md §5・§7](../wirepack/SPEC.md)。

## 注意

- `encode` は 4 KB 以下の結果を、Node.js の `Buffer` と同じく、まとめて確保した領域の一部として返します。
  `bytes.buffer` ではなく `Uint8Array` そのもの（または `bytes.slice()`）を使ってください。`fetch` や `postMessage` に渡すのは問題ありません。
- JavaScript では `2.0` と `2` を区別できないので、整数と小数が混ざった列は小数として格納します。
- 壊れたデータやスキーマに合わない値は `WirePackError` になります。
- Content-Type: `MEDIA_TYPE`（`application/vnd.wirepack`）、`STREAM_MEDIA_TYPE`（`application/vnd.wirepack-stream`）

## 開発

```sh
(cd ../wirepack && cargo build --release)      # テストで使う Rust のコマンド
(cd ../wirepack-wasm && ./build.sh)
npm install && npm run build && npm test       # 相互運用テスト：Rust ⇔ JS ⇔ WASM
npm run bench                                  # Node.js のベンチマーク
```

## ライセンス

Apache License 2.0（[LICENSE-APACHE](LICENSE-APACHE)）と MIT License（[LICENSE-MIT](LICENSE-MIT)）のデュアルライセンスです。
