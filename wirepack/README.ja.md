# WirePack

[English](README.md) | 日本語

**Pack smarter. Send less.**

WirePack は、Web API のリクエスト・レスポンス向けの、適応型のバイナリシリアライズ形式です。
*Schema optional. Optimization automatic.*（スキーマは任意、最適化は自動）

このクレートは Rust 版（リファレンス実装）で、ライブラリとコマンド `wirepack` を含みます。

```text
$ wirepack benchmark responses.jsonl
| Format                  | Size (B) | vs JSON |
| JSON                    |  1616188 |  100.0% |
| JSON + brotli           |   315339 |   19.5% |
| MessagePack             |  1327718 |   82.2% |
| WirePack Dynamic        |   320443 |   19.8% |
| WirePack Dynamic + zstd |   242610 |   15.0% |
```

WirePack は独立した形式です。MessagePack・CBOR・Protocol Buffers との互換性はなく、それらの拡張でもありません。

## 特徴

- **Adaptive（適応型）**：同じ形のオブジェクトが並ぶ配列を列ごとにまとめ、列ごとに値に合う符号化を自動で選びます。
  ID や日時は差分、繰り返す文字列は辞書、URL は共通部分の除去、ISO 8601 の日時は整数、小数は整数、真偽値は 1 ビットです。設定は不要です。
- **Compact（小さい）**：すべての形式を同じ方式で圧縮して比べると、28 種類のベンチマークデータのうち brotli・zstd で 25 種類、
  gzip で 27 種類、圧縮なしでは 28 種類すべてで最小です。圧縮なしでも、平均で JSON の約 30% になります。詳しくは[ベンチマーク](../benchmarks/COMPARISON.md)を見てください。
- **Flexible（柔軟）**：JSON のようにスキーマなしで使う **WirePack Dynamic** と、Protocol Buffers のようにスキーマを共有して
  さらに小さく・型付きで使う **WirePack Schema** があります。フィールドの追加・削除はいつでもできます。
- **Streaming（ストリーミング）**：**WirePack Stream** は、値を次々に送ります（AI チャットの応答、ライブ更新など）。
  キー名と文字列は 1 本のストリームで 1 回しか送らないので、典型的なチャットの差分は JSON の 84 バイトから 18 バイトになります。
- **Portable（どこでも同じ）**：Rust、JavaScript / TypeScript、WebAssembly、Kotlin（Android・JVM）、Swift（iOS・macOS）、
  Dart（Flutter）が、互いの出力をデコードできます。canonical 形式なら、同じ JSON の値から同じバイト列を出力します。
- **Compatible（互換性）**：公開したエンコーダが書いた形式は、今後のデコーダもすべて読み続けます（[SPEC.md](SPEC.md)）。

## インストール

```sh
cargo install wirepack        # コマンド
cargo add wirepack            # ライブラリ
```

コマンド用の圧縮ライブラリを入れず、ライブラリだけを使う場合:

```toml
[dependencies]
wirepack = { version = "0.1", default-features = false }
```

## コマンド

```sh
wirepack encode data.json -o data.wpk                    # JSON → WirePack Dynamic
wirepack decode data.wpk --pretty                         # WirePack → JSON
wirepack encode data.json -s api.wpsc -m TrackList -o data.wpk   # WirePack Schema
wirepack inspect data.wpk                                 # 種類・サイズ・構造を表示
wirepack benchmark responses.jsonl [-s api.wpsc -m TrackList]   # 自分のデータで比較
wirepack encode --stream chunks.jsonl -o chat.wpk         # WirePack Stream（1 行 = 1 フレーム）
wirepack decode --stream chat.wpk                         # → JSON Lines
wirepack generate api.wpsc --rust src/api.rs --js web/api.js --kotlin Api.kt --swift Api.swift --dart lib/api.dart
wirepack generate --infer responses.json --name Root -o api.wpsc   # サンプルからスキーマを推定
```

`wirepack benchmark` は JSON、または 1 行に 1 メッセージ（API のレスポンス 1 件など）の JSON Lines を読み、
JSON・gzip・brotli・zstd・MessagePack とサイズと速度を比べます。

## ライブラリ

### WirePack Dynamic（スキーマなし）

```rust
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Track { id: i64, title: String, plays: u32 }

let bytes = wirepack::to_vec(&tracks)?;                  // Serialize できる型なら何でも
let tracks: Vec<Track> = wirepack::from_slice(&bytes)?;  // 文字列はできるだけ入力から借用する

let bytes = wirepack::encode(&json_value);               // serde_json::Value
let value = wirepack::decode(&bytes)?;
```

同じ種類のメッセージ（同じ API エンドポイントなど）を何度も送るときは、エンコーダを使い回すと速くなります。
列ごとに選んだ符号化方式を覚えて、次からは比較を省きます。

```rust
let mut enc = wirepack::Encoder::new();   // メッセージの種類ごとに 1 つ
let bytes = enc.to_vec(&response)?;
```

構造体・newtype 構造体・タプル・enum・map は serde_json と同じように扱えます。整数は 64 ビットまでです
（`i128` と `u128` はエラー）。map のキーには文字列・文字・真偽値・整数・中身のない enum のバリアントを使え、
文字列として保存されます。serde_json と同じく、serde が内容をいったん溜める型（`#[serde(tag = "...")]`、
`#[serde(untagged)]`、`#[serde(flatten)]`）の中では、整数と真偽値のキーを読めません。
`#[serde(tag = "...", content = "...")]` では、内容がタグより先に来たときだけ同じ制約があります。canonical 形式は
キーを並べ替えるため、名前によって決まります（`type` / `data` は該当し、`kind` / `value` は該当しません）。
これらの型では文字列のキーを使ってください。

### WirePack Schema

```text
// api.wpsc
message Track {
  id: i64 = 1;
  title: string = 2;
  album: Album? = 3;        // ? は省略可能（null 可）
  tags: [string] = 4;       // [T] は配列
  updated_at: string = 5;   // ISO 8601 の日時は自動で整数にして格納
}
message Album { id: i64 = 1; name: string = 2; }
message TrackList { items: [Track] = 1; }
```

型は `bool`・`i32`・`i64`・`u32`・`u64`・`f64`・`string` と message 名です。フィールド番号は変えず、再利用もしないでください。
フィールドの追加・削除はいつでもできます。

```rust
// 生成したコード: wirepack generate api.wpsc --rust src/api.rs
mod api { include!("api.rs"); }
let bytes = wirepack::schema::to_vec(&list);
let list: api::TrackList = wirepack::schema::from_slice(&bytes)?;

// 実行時にスキーマを読み込む
let schema = wirepack::schema_dyn::Schema::parse(&std::fs::read_to_string("api.wpsc")?)?;
let bytes = schema.encode("TrackList", &json_value)?;
let value = schema.decode("TrackList", &bytes)?;
```

どちらも同じバイト列になります。

### WirePack Stream

AI チャットの応答のようなストリーミング向けです。各フレームは届いた時点ですぐに読めます。

```rust
use wirepack::stream::{StreamDecoder, StreamEncoder};

// サーバー: チャンクができるたびに送る（Content-Type: application/vnd.wirepack-stream）
let mut enc = StreamEncoder::new();
for chunk in chunks {
    body.write_all(&enc.to_vec(&chunk)?)?;
}
body.write_all(&enc.end())?;

// クライアント: 届いたバイト列を渡し、そろったフレームから取り出す
let mut dec = StreamDecoder::new();
dec.push(&received);
while let Some(chunk) = dec.next_as::<Chunk>()? {
    // ...
}
```

22 チャンクのチャット応答は、Server-Sent Events では 1,998 バイト、WirePack Stream では 596 バイトでした
（`cargo run --release --example stream_size`）。

### キー辞書

送受信側がキーをあらかじめ知っているなら、キー辞書（`KeyDict`）を共有すると、最初のメッセージからキーを番号で参照できます。

```rust
let dict = wirepack::KeyDict::new(vec!["id".into(), "title".into()]);
let bytes = wirepack::encode_with_dict(&value, &dict);
let value = wirepack::decode_with_dict(&bytes, &dict)?;
```

### canonical 形式

言語によってオブジェクトのキーの順序の持ち方が違い、`1.0` と `1` を同じ数として扱う言語と区別する言語があるため、
同じ値でも実装ごとに（どれもデコードできる）異なるバイト列になることがあります。ハッシュ・署名・比較のために
バイト列そのものを一致させたいときは canonical 形式を使います。どの実装でも、同じ JSON の値から同じバイト列を出力します。

```rust
let a = wirepack::encode_canonical(&serde_json::json!({"b": 1.0, "a": 2}));
let b = wirepack::encode_canonical(&serde_json::json!({"a": 2, "b": 1}));
assert_eq!(a, b);
```

キーは UTF-8 のバイト順、2^53 − 1 以下の整数値の小数は整数として書き、以前のメッセージの状態は使いません
（[SPEC.md §7](SPEC.md)）。コマンドでは `wirepack encode --canonical` です。WirePack Schema のバイト列は、もともとキーの順序に左右されません。

### 信頼できない入力

不正な入力でデコードがパニックすることはありません。また、デコード 1 回ごとに上限があり、既定では値 10,000,000 個・
入れ子の深さ 128・文字列とキーの合計 64 MiB までです（WirePack は少ないバイト数で多くの値や繰り返しの長い文字列を表せるため、
入力サイズだけでは上限になりません）。外部からの入力では、アプリケーションが想定する大きさに合わせて呼び出しごとに設定してください。

```rust
let limits = wirepack::DecodeLimits { max_elements: 100_000, max_depth: 32, max_bytes: 4 << 20 };
let value = wirepack::decode_with_limits(&bytes, &limits)?;
```

`schema::from_slice_with_limits`・`Schema::decode_with_limits`・`StreamDecoder::set_limits` にも同じ上限を渡せます。
`max_bytes` が制限するのは入力からデコードする文字列です。WirePack Schema のデータに無いフィールドを補う既定値
（独自の `Default` 実装を含む）が供給する文字列と、スキーマのフィールド名は数えません（[SPEC.md §5](SPEC.md)）。

## HTTP

- Content-Type: `application/vnd.wirepack`（`wirepack::MEDIA_TYPE`）、ストリームは `application/vnd.wirepack-stream`
  （`wirepack::stream::MEDIA_TYPE`）
- 拡張子: データは `.wpk`、スキーマは `.wpsc`
- HTTP の圧縮（brotli・zstd・gzip）と組み合わせるとさらに小さくなります
- 受け取ったレスポンスは、そのまま保存して（オフラインのキャッシュなど）後でデコードできます

## 注意

- **数値**：整数と小数が混ざった列は小数として格納します（JavaScript では `2.0` と `2` を区別できないため）。
  `-0` は `JSON.stringify` と同じく `0` として格納します。
- **キーの順序**：キーの順序が行ごとに違っても、同じキーのオブジェクトは表にまとめます。デコード後のキーの順序は先頭の行に揃います。
- **1 件だけの小さいメッセージ**：WirePack Schema は、フィールド番号と長さの分、Protocol Buffers より数バイト大きくなることがあります。

## ドキュメント

- [形式の仕様書（SPEC.md、英語）](SPEC.md)
- API：[docs.rs/wirepack](https://docs.rs/wirepack)
- [変更履歴](CHANGELOG.md)

## ライセンス

Apache License 2.0（[LICENSE-APACHE](LICENSE-APACHE)）と MIT License（[LICENSE-MIT](LICENSE-MIT)）のデュアルライセンスです。
使う人がどちらか好きな方を選べます。
