// WirePack examples: Dynamic (no schema), Schema (loaded at run time), Stream and the canonical form.
import 'dart:typed_data';

import 'package:wirepack/wirepack.dart';

void main() {
  // WirePack Dynamic: any JSON-like value, no schema
  final value = {
    'items': [
      {'id': 1, 'name': 'apple', 'price': 1.5},
      {'id': 2, 'name': 'banana', 'price': 0.25},
    ],
  };
  final Uint8List bytes = WirePack.encode(value);
  print('Dynamic: ${bytes.length} bytes -> ${WirePack.decode(bytes)}');

  // Canonical form: the same bytes in every implementation for the same value
  final canonical = WirePack.encodeCanonical(value);
  print('Canonical: ${canonical.length} bytes');

  // WirePack Schema: a schema shared by both sides (.wpsc)
  final schema = Schema.parse('''
    message Track {
      id: i64 = 1;
      title: string = 2;
      tags: [string] = 3;
    }
  ''');
  final trackBytes = schema.encode('Track', {'id': 7, 'title': 'Intro', 'tags': ['live']});
  print('Schema: ${trackBytes.length} bytes -> ${schema.decode('Track', trackBytes)}');

  // Decode limits for untrusted input
  final limited = WirePack.decode(bytes, limits: const DecodeLimits(maxDepth: 16, maxElements: 1000));
  print('With limits: $limited');

  // WirePack Stream: frames that share keys and strings with earlier frames
  final encoder = StreamEncoder();
  final decoder = StreamDecoder();
  for (final text in ['Hel', 'lo', '!']) {
    decoder.push(encoder.encode({'delta': {'text': text}}));
  }
  decoder.push(encoder.end());
  for (var v = decoder.next(); !identical(v, streamNone); v = decoder.next()) {
    print('Stream frame: $v');
  }
}
