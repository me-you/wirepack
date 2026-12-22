# WirePack for Kotlin（Android・JVM）

[English](README.md) | 日本語

Web API 向けの適応型バイナリシリアライズ形式 WirePack の Kotlin 実装です。Rust 版と同じ形式を読み書きします（canonical 形式なら同じバイト列）。
Android の API は使っておらず、依存は Kotlin 標準ライブラリだけなので、Android アプリ（minSdk 21 以上）でもサーバーの JVM でも使えます。

全体の説明は[メインの README](../wirepack/README.ja.md)、形式は[仕様書](../wirepack/SPEC.md)を見てください。

## 組み込み

Maven Central から依存関係を追加します。

```kotlin
dependencies {
    implementation("io.github.me-you:wirepack:0.1.2")
}
```

このディレクトリを Gradle のモジュールとして追加する（`implementation(project(":wirepack"))`）か、
`src/main/kotlin/wirepack/` のファイルをモジュールにコピーして使うこともできます。

## WirePack Schema（型付き）

```sh
wirepack generate api.wpsc --kotlin app/src/main/java/com/example/api/Api.kt --kotlin-package com.example.api
```

message ごとに data class が生成されます（フィールド名は camelCase）。

```kotlin
val list = TrackList.decode(responseBytes)   // ByteArray → TrackList
val bytes = profile.encode()                  // → ByteArray
```

| スキーマの型 | Kotlin の型 |
|---|---|
| bool / i32 / i64 / u32 / u64 / f64 / string | Boolean / Int / Long / Long / ULong / Double / String |
| T? | T? |
| [T] | List<T> |

## WirePack Schema（実行時に読み込む）

```kotlin
val schema = Schema.parse(schemaText)
val bytes = schema.encode("Track", mapOf("id" to 1L, "title" to "曲名"))
val track: Map<String, Any?> = schema.decode("Track", bytes)
```

## WirePack Dynamic（スキーマなし）

```kotlin
val bytes = WirePack.encode(mapOf("items" to listOf(mapOf("id" to 1, "name" to "a"))))
val value = WirePack.decode(bytes)   // Map / List / Long / Double / String / Boolean / null
```

デコード結果の整数は `Long`（2^63 以上の符号なし整数は `BigInteger`）、小数は `Double`、
オブジェクトはキーの順番を保つ `Map<String, Any?>` です。

## WirePack Stream（AI チャットなどのストリーミング応答）

```kotlin
// OkHttp で、届いたフレームから順に読む
val decoder = StreamDecoder()
response.body!!.byteStream().use { input ->
    decoder.readAll(input) { chunk -> onChunk(chunk as Map<*, *>) }
}

// 自分でバイト列を渡す場合
decoder.push(bytes)
while (true) {
    val v = decoder.next()
    if (v === StreamDecoder.NONE) break
    // ...
}

// エンコード
val enc = StreamEncoder()
out.write(enc.encode(chunk))
out.write(enc.end())
```

Content-Type は `WirePackStream.MEDIA_TYPE`（`application/vnd.wirepack-stream`）です。

## canonical 形式とデコードの上限

```kotlin
// どの実装でも、同じ JSON の値から同じバイト列になる（ハッシュ・署名・比較用）。
// キーは UTF-8 のバイト順、1.0 のような Double は整数として書く
val bytes = WirePack.encodeCanonical(value)

// デコード 1 回ごとに上限がある（既定: 値 10,000,000 個、入れ子の深さ 128、文字列とキーの合計 64 MiB）。呼び出しごとに変えられる
val v = WirePack.decode(bytes, limits = DecodeLimits(maxDepth = 32, maxElements = 100_000, maxBytes = 4L shl 20))
val t = Track.CODEC.decode(bytes, DecodeLimits(maxDepth = 32))   // WirePack Schema
val dec = StreamDecoder(limits = DecodeLimits(maxDepth = 32))      // WirePack Stream
```

`encodeCanonical` を使わなくてもどの実装でもデコードできますが、実装によってバイト列が変わることがあります
（キーの順序、`1.0` と `1`）。詳しくは [SPEC.md §5・§7](../wirepack/SPEC.md)。

## 注意

- 壊れたデータや形式の違うデータは `WirePackException` になります。
- Retrofit / OkHttp では、レスポンスの `body.bytes()` を `decode` に渡し、リクエストは `encode()` の結果を
  `application/vnd.wirepack` の Content-Type で送ります。

## テスト

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
./build-local.sh src/test/kotlin /tmp/wirepack_cases/kotlin
java -cp build/main:build/test:<kotlin-stdlib.jar> InteropTestKt /tmp/wirepack_cases
```

全 48 ケース（動的版・canonical 形式・実行時スキーマ・生成した data class・ストリーム）で Rust 版と同じバイト列になること、
全言語共通のデコーダのテストベクトル（`wirepack/tests/data/vectors.json`）を通ることを確認しています。

## ライセンス

Apache License 2.0（[LICENSE-APACHE](LICENSE-APACHE)）と MIT License（[LICENSE-MIT](LICENSE-MIT)）のデュアルライセンスです。
