# WirePack for Dart（Flutter）

[English](README.md) | 日本語

Web API 向けの適応型バイナリシリアライズ形式 WirePack の Dart 実装です。Rust 版と同じ形式を読み書きします（canonical 形式なら同じバイト列）。
Dart 3 以上で、Flutter の iOS・Android・デスクトップで使えます。Web では Dart の int が 53 ビットまでなので、
2^53 を超える整数は正確に扱えません。

全体の説明は[メインの README](../wirepack/README.ja.md)、形式は[仕様書](../wirepack/SPEC.md)を見てください。

> **状態**：テスト済みです。下の相互運用テストが通っています（すべてのケースで Rust 版と同じバイト列になり、
> 全言語共通のデコーダのテストベクトルも通ります）。

## 組み込み

```sh
dart pub add wirepack       # Flutter なら flutter pub add wirepack
```

## WirePack Schema（型付き）

```sh
wirepack generate api.wpsc --dart lib/api.dart
```

message ごとに不変のクラス（`const` コンストラクタ、値で比べる `==`、フィールド名は camelCase）が生成されます。

```dart
final list = TrackList.decode(response.bodyBytes);   // Uint8List
final body = profile.encode();                        // Uint8List
```

| スキーマの型 | Dart の型 |
|---|---|
| bool / i32 / i64 / u32 / f64 / string | bool / int / int / int / double / String |
| u64 | int（64 ビットのビットパターン。2^63 以上は負の数になる） |
| T? | T? |
| [T] | List<T> |

## WirePack Schema（実行時に読み込む）

```dart
final schema = Schema.parse(schemaText);
final bytes = schema.encode('Track', {'id': 1, 'title': '曲名'});
final track = schema.decode('Track', bytes);   // Map<String, Object?>
```

## WirePack Dynamic（スキーマなし）

```dart
final bytes = WirePack.encode({'items': [{'id': 1, 'name': 'a'}]});
final value = WirePack.decode(bytes);   // Map / List / int / double / String / bool / null
```

## WirePack Stream（AI チャットなどのストリーミング応答）

```dart
// package:http で、届いたフレームから順に読む
final response = await client.send(request);
await for (final chunk in StreamDecoder().bind(response.stream)) {
  final delta = (chunk as Map)['delta'];
  if (delta != null) output.write(delta['text']);
}

// 自分でバイト列を渡す場合
final decoder = StreamDecoder();
decoder.push(bytes);
for (var v = decoder.next(); !identical(v, streamNone); v = decoder.next()) {
  // ...
}

// エンコード
final enc = StreamEncoder();
sink.add(enc.encode(chunk));
sink.add(enc.end());
```

Content-Type は `WirePackStream.mediaType`（`application/vnd.wirepack-stream`）です。

## canonical 形式とデコードの上限

```dart
// どの実装でも、同じ JSON の値から同じバイト列になる（ハッシュ・署名・比較用）。
// キーは UTF-8 のバイト順、1.0 のような double は整数として書く
final bytes = WirePack.encodeCanonical(value);

// デコード 1 回ごとに上限がある（既定: 値 10,000,000 個、入れ子の深さ 128、文字列とキーの合計 64 MiB）。呼び出しごとに変えられる
final v = WirePack.decode(bytes, limits: const DecodeLimits(maxDepth: 32, maxElements: 100000, maxBytes: 4 << 20));
final t = Track.codec.decode(bytes, limits: const DecodeLimits(maxDepth: 32)); // WirePack Schema
final dec = StreamDecoder(limits: const DecodeLimits(maxDepth: 32));          // WirePack Stream
```

`encodeCanonical` を使わなくてもどの実装でもデコードできますが、実装によってバイト列が変わることがあります
（キーの順序、`1.0` と `1`）。詳しくは [SPEC.md §5・§7](../wirepack/SPEC.md)。

## テスト

```sh
(cd ../wirepack && cargo build --release)
python3 ../tools/prepare_interop_tests.py /tmp/wirepack_cases
dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
```

## ライセンス

Apache License 2.0（[LICENSE-APACHE](LICENSE-APACHE)）と MIT License（[LICENSE-MIT](LICENSE-MIT)）のデュアルライセンスです。
