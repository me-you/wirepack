# WirePack for Swift（iOS・macOS）

[English](README.md) | 日本語

Web API 向けの適応型バイナリシリアライズ形式 WirePack の Swift 実装です。Rust 版と同じ形式を読み書きします（canonical 形式なら同じバイト列）。
Swift 5.7 以上、iOS 13 / macOS 10.15 以上で、依存は Foundation だけです。

全体の説明は[メインの README](../wirepack/README.ja.md)、形式は[仕様書](../wirepack/SPEC.md)を見てください。

> **状態**：テスト済みです。下の相互運用テストが macOS で通っています（すべてのケースで Rust 版と同じバイト列になり、
> 全言語共通のデコーダのテストベクトルも通ります）。

## 組み込み

Xcode の「Add Package Dependencies」で `https://github.com/me-you/wirepack` を追加します（パッケージの定義はリポジトリの直下にあります）。
`Sources/WirePack/` のファイルをコピーしてもかまいません。

## WirePack Schema（型付き）

```sh
wirepack generate api.wpsc --swift Api.swift [--swift-namespace Api]
```

message ごとに `Equatable` な struct が生成されます（フィールド名は camelCase）。

```swift
let list = try TrackList.decode(responseData)   // Data または [UInt8]
let body = try profile.encodeData()              // Data（encode() は [UInt8]）
```

| スキーマの型 | Swift の型 |
|---|---|
| bool / i32 / i64 / u32 / u64 / f64 / string | Bool / Int32 / Int64 / UInt32 / UInt64 / Double / String |
| T? | T? |
| [T] | [T] |

自分自身を（配列を経由せずに）含む message のフィールドは、内部で箱（`Indirect`）に入れています。使い方は変わりません。

## WirePack Schema（実行時に読み込む）

```swift
let schema = try WirePackSchema(schemaText)
let bytes = try schema.encode("Track", ["id": 1, "title": "曲名"])
let track = try schema.decode("Track", bytes)   // WirePackValue
```

## WirePack Dynamic（スキーマなし）

```swift
let bytes: [UInt8] = try WirePackDynamic.encode(["items": [["id": 1, "name": "a"]]])
let value = try WirePackDynamic.decode(bytes)   // WirePackValue
let v2 = try WirePackValue(any: try JSONSerialization.jsonObject(with: jsonData))
```

`WirePackValue` は `.null / .bool / .int(Int64) / .uint(UInt64) / .double / .string / .array / .object`（キーの順番を保つ）です。
2^63 以上の符号なし整数だけが `.uint` になります。

## WirePack Stream（AI チャットなどのストリーミング応答）

```swift
// iOS 15 / macOS 12 以上: 届いたフレームから順に読む
let (bytes, _) = try await URLSession.shared.bytes(for: request)
try await StreamDecoder().read(bytes) { chunk in
    if case .string(let text)? = chunk["delta"]?["text"] { output += text }
}

// 自分でバイト列を渡す場合
let decoder = StreamDecoder()
decoder.push(data)
while let chunk = try decoder.next() { /* ... */ }

// エンコード
let enc = StreamEncoder()
var out = try enc.encode(chunk)
out += enc.end()
```

Content-Type は `WirePackStream.mediaType`（`application/vnd.wirepack-stream`）です。

## canonical 形式とデコードの上限

```swift
// どの実装でも、同じ JSON の値から同じバイト列になる（ハッシュ・署名・比較用）。
// キーは UTF-8 のバイト順、1.0 のような .double は整数として書く
let bytes = try WirePackDynamic.encodeCanonical(value)

// デコード 1 回ごとに上限がある（既定: 値 10,000,000 個、入れ子の深さ 128、文字列とキーの合計 64 MiB）。呼び出しごとに変えられる
let v = try WirePackDynamic.decode(bytes, limits: DecodeLimits(maxDepth: 32, maxElements: 100_000, maxBytes: 4 << 20))
let t = try Track.codec.decode(bytes, limits: DecodeLimits(maxDepth: 32))   // WirePack Schema
let dec = StreamDecoder(limits: DecodeLimits(maxDepth: 32))                   // WirePack Stream
```

`encodeCanonical` を使わなくてもどの実装でもデコードできますが、実装によってバイト列が変わることがあります
（キーの順序、`1.0` と `1`）。詳しくは [SPEC.md §5・§7](../wirepack/SPEC.md)。

## テスト（Mac で）

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
WIREPACK_CASES=/tmp/wirepack_cases swift test
```

動的版・canonical 形式・実行時スキーマ・生成した struct・ストリームが、すべてのケースで Rust 版と同じバイト列になるか、
全言語共通のデコーダのテストベクトル（`wirepack/tests/data/vectors.json`）を通るかを確かめます。

## ライセンス

Apache License 2.0（[LICENSE-APACHE](../LICENSE-APACHE)）と MIT License（[LICENSE-MIT](../LICENSE-MIT)）のデュアルライセンスです。
