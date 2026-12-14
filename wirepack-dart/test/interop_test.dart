// Interoperability test of the Dart implementation: checks that the bytes match the Rust output prepared by tools/prepare_interop_tests.py.
//
//   python3 tools/prepare_interop_tests.py /tmp/wirepack_cases   # cases and generated code (needs the Rust build)
//   cd wirepack-dart && dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
import 'dart:io';
import 'dart:math';
import 'dart:typed_data';

import 'package:wirepack/wirepack.dart';
import 'package:test/test.dart';

import 'generated/registry.dart';

/// Small JSON parser for the test (keeps the key order; integers are int, 2^63 and above BigInt, decimals double)
class MiniJson {
  final String s;
  int i = 0;
  MiniJson(this.s);

  Object? parse() {
    final v = _value();
    _ws();
    if (i != s.length) throw FormatException('trailing');
    return v;
  }

  void _ws() {
    while (i < s.length && ' \n\r\t'.contains(s[i])) {
      i++;
    }
  }

  Object? _value() {
    _ws();
    final c = s[i];
    if (c == '{') {
      i++;
      final m = <String, Object?>{};
      _ws();
      if (s[i] == '}') {
        i++;
        return m;
      }
      while (true) {
        _ws();
        final k = _str();
        _ws();
        i++; // :
        m[k] = _value();
        _ws();
        if (s[i++] == ',') continue;
        return m;
      }
    }
    if (c == '[') {
      i++;
      final a = <Object?>[];
      _ws();
      if (s[i] == ']') {
        i++;
        return a;
      }
      while (true) {
        a.add(_value());
        _ws();
        if (s[i++] == ',') continue;
        return a;
      }
    }
    if (c == '"') return _str();
    if (s.startsWith('true', i)) {
      i += 4;
      return true;
    }
    if (s.startsWith('false', i)) {
      i += 5;
      return false;
    }
    if (s.startsWith('null', i)) {
      i += 4;
      return null;
    }
    final st = i;
    var flt = false;
    while (i < s.length && '0123456789+-.eE'.contains(s[i])) {
      if ('.eE'.contains(s[i])) flt = true;
      i++;
    }
    final t = s.substring(st, i);
    if (flt) return double.parse(t);
    return int.tryParse(t) ?? BigInt.parse(t);
  }

  String _str() {
    i++;
    final sb = StringBuffer();
    while (s[i] != '"') {
      final c = s[i++];
      if (c != r'\') {
        sb.write(c);
        continue;
      }
      final e = s[i++];
      switch (e) {
        case 'n':
          sb.write('\n');
          break;
        case 't':
          sb.write('\t');
          break;
        case 'r':
          sb.write('\r');
          break;
        case 'b':
          sb.write('\b');
          break;
        case 'f':
          sb.write('\f');
          break;
        case 'u':
          sb.writeCharCode(int.parse(s.substring(i, i + 4), radix: 16));
          i += 4;
          break;
        default:
          sb.write(e);
      }
    }
    i++;
    return sb.toString();
  }
}

/// For comparison: sorted keys, integers and decimals compared by value (columns mixing integers and decimals come back as decimals)
bool same(Object? a, Object? b) {
  if (a is Map && b is Map) {
    if (a.length != b.length) return false;
    for (final k in a.keys) {
      if (!b.containsKey(k) || !same(a[k], b[k])) return false;
    }
    return true;
  }
  if (a is List && b is List) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (!same(a[i], b[i])) return false;
    }
    return true;
  }
  if (a is num && b is num) return a.toDouble() == b.toDouble() && (a is double || b is double || a == b);
  return a == b;
}

/// The same value with the keys of every map in reverse order
Object? reversedKeys(Object? v) {
  if (v is Map) return {for (final k in v.keys.toList().reversed) k: reversedKeys(v[k])};
  if (v is List) return [for (final x in v) reversedKeys(x)];
  return v;
}

bool bytesEq(Uint8List a, Uint8List b) {
  if (a.length != b.length) return false;
  for (var i = 0; i < a.length; i++) {
    if (a[i] != b[i]) return false;
  }
  return true;
}

void main() {
  final dir = Platform.environment['WIREPACK_CASES'];

  test('same bytes as the Rust implementation', () {
    final names = Directory(dir!).listSync().map((f) => f.path).where((p) => p.endsWith('.json')).map((p) => p.substring(0, p.length - 5)).toList()..sort();
    expect(names, isNotEmpty);
    var typed = 0;
    for (final base in names) {
      final json = MiniJson(File('$base.json').readAsStringSync()).parse();
      // Dynamic
      final rustDyn = File('$base.dyn').readAsBytesSync();
      expect(bytesEq(WirePack.encode(json), rustDyn), isTrue, reason: 'dynamic encode: $base');
      expect(same(WirePack.decode(rustDyn), json), isTrue, reason: 'dynamic decode: $base');
      // Canonical form: the same bytes as Rust whatever the key order of the input
      final cf = File('$base.canon');
      if (cf.existsSync()) {
        final rustC = cf.readAsBytesSync();
        expect(bytesEq(WirePack.encodeCanonical(json), rustC), isTrue, reason: 'canonical: $base');
        expect(bytesEq(WirePack.encodeCanonical(reversedKeys(json)), rustC), isTrue, reason: 'canonical, other key order: $base');
      }
      // Schema (run-time schema and generated classes)
      final sf = File('$base.schema');
      if (!sf.existsSync()) continue;
      final lines = sf.readAsLinesSync();
      final schema = Schema.parse(File(lines[0]).readAsStringSync());
      final rustS = File('$base.s').readAsBytesSync();
      expect(bytesEq(schema.encode(lines[1], json as Map<String, Object?>), rustS), isTrue, reason: 'schema encode: $base');
      expect(bytesEq(schema.encode(lines[1], schema.decode(lines[1], rustS)), rustS), isTrue, reason: 'schema roundtrip: $base');
      final wpsc = File(lines[0]);
      final key = '${wpsc.parent.uri.pathSegments.where((s) => s.isNotEmpty).last}_${wpsc.uri.pathSegments.last.replaceAll('.wpsc', '')}';
      final rt = typedRoundTrips[key];
      if (rt != null) {
        expect(bytesEq(rt(rustS), rustS), isTrue, reason: 'typed roundtrip: $base');
        typed++;
      }
    }
    expect(typed, greaterThan(0));
  }, skip: dir == null ? 'WIREPACK_CASES is not set (run tools/prepare_interop_tests.py)' : false);

  test('corrupt data never crashes', () {
    final rnd = Random(1);
    final files = Directory(dir!).listSync().map((f) => f.path).where((p) => p.endsWith('.dyn')).take(10);
    for (final p in files) {
      final b = File(p).readAsBytesSync();
      for (var k = 0; k < 200; k++) {
        var c = Uint8List.fromList(b);
        if (c.length > 1) c[1 + rnd.nextInt(c.length - 1)] = rnd.nextInt(256);
        if (rnd.nextBool()) c = Uint8List.sublistView(c, 0, rnd.nextInt(c.length) + 1);
        try {
          WirePack.decode(c);
        } on WirePackException {
          // expected
        }
      }
    }
  }, skip: dir == null ? 'WIREPACK_CASES is not set' : false);

  test('stream: same bytes as the Rust implementation', () {
    final jf = File('$dir/stream_chat.jsonl');
    if (!jf.existsSync()) return;
    final frames = jf.readAsLinesSync().where((l) => l.trim().isNotEmpty).map((l) => MiniJson(l).parse()).toList();
    final enc = StreamEncoder();
    final mine = <int>[];
    for (final f in frames) {
      mine.addAll(enc.encode(f));
    }
    mine.addAll(enc.end());
    final rust = File('$dir/stream_chat.wpk').readAsBytesSync();
    expect(bytesEq(Uint8List.fromList(mine), rust), isTrue);
    for (final step in [1, 7, 4096]) {
      final dec = StreamDecoder();
      final got = <Object?>[];
      for (var i = 0; i < rust.length; i += step) {
        dec.push(rust.sublist(i, i + step > rust.length ? rust.length : i + step));
        for (var v = dec.next(); !identical(v, streamNone); v = dec.next()) {
          got.add(v);
        }
      }
      expect(dec.ended, isTrue);
      expect(got.length, frames.length);
      for (var j = 0; j < got.length; j++) {
        expect(same(got[j], frames[j]), isTrue);
      }
    }
  }, skip: dir == null ? 'WIREPACK_CASES is not set' : false);

  // Decoder test vectors shared by every implementation (wirepack/tests/data/vectors.json)
  test('decoder vectors', () {
    final vectors = MiniJson(File('$dir/vectors/vectors.json').readAsStringSync()).parse() as Map<String, Object?>;
    Uint8List hex(String h) =>
        Uint8List.fromList([for (var i = 0; i < h.length; i += 2) int.parse(h.substring(i, i + 2), radix: 16)]);
    Uint8List input(Map v) {
      final b = BytesBuilder();
      b.add(hex(v['hex'] as String));
      final r = v['repeat'] as Map?;
      if (r != null) {
        final unit = hex(r['hex'] as String);
        for (var i = 0; i < (r['count'] as int); i++) {
          b.add(unit);
        }
      }
      final s = v['suffix'] as String?;
      if (s != null) b.add(hex(s));
      return b.toBytes();
    }

    for (final v in (vectors['accept'] as List).cast<Map>()) {
      final got = WirePack.decode(input(v));
      if (v.containsKey('json')) expect(same(got, v['json']), isTrue, reason: '${v['name']}');
      if (v.containsKey('int')) expect(got.toString(), v['int'], reason: '${v['name']}');
    }
    for (final v in (vectors['reject'] as List).cast<Map>()) {
      expect(() => WirePack.decode(input(v)), throwsA(isA<WirePackException>()), reason: '${v['name']}');
    }
  }, skip: dir == null ? 'WIREPACK_CASES is not set' : false);

  test('decode limits', () {
    final b = Uint8List.fromList([0x02, 0x0A, 0xE8, 0x07, 0x00]); // 1000 empty objects
    expect(() => WirePack.decode(b, limits: const DecodeLimits(maxElements: 999)), throwsA(isA<WirePackException>()));
    expect((WirePack.decode(b, limits: const DecodeLimits(maxElements: 1000)) as List).length, 1000);
    final deep = Uint8List.fromList([0x02, 0x71, 0x71, 0x71, 0x91]); // [[[1]]]
    expect(() => WirePack.decode(deep, limits: const DecodeLimits(maxDepth: 2)), throwsA(isA<WirePackException>()));
    expect(same(WirePack.decode(deep, limits: const DecodeLimits(maxDepth: 3)), [
      [
        [1]
      ]
    ]), isTrue);
    // WirePack Schema: a single string, a single timestamp and filled-in defaults count against the limits
    final one = Schema.parse('message One { name: string = 1; }');
    final sb = one.encode('One', {'name': 'abc'});
    expect(() => one.decode('One', sb, limits: const DecodeLimits(maxBytes: 2)), throwsA(isA<WirePackException>()));
    expect(one.decode('One', sb, limits: const DecodeLimits(maxBytes: 3))['name'], 'abc');
    const ts = '2026-12-13T12:00:00.123Z';
    final tb = one.encode('One', {'name': ts});
    expect(() => one.decode('One', tb, limits: const DecodeLimits(maxBytes: 23)), throwsA(isA<WirePackException>()));
    expect(one.decode('One', tb, limits: const DecodeLimits(maxBytes: 24))['name'], ts);
    final oldB = Schema.parse('message Outer { }').encode('Outer', {});
    final outer = Schema.parse('message Inner { name: string = 1; } message Outer { inner: Inner = 1; }');
    expect(() => outer.decode('Outer', oldB, limits: const DecodeLimits(maxDepth: 1)), throwsA(isA<WirePackException>()));
    expect(() => outer.decode('Outer', oldB, limits: const DecodeLimits(maxElements: 1)), throwsA(isA<WirePackException>()));
    expect(
        same(outer.decode('Outer', oldB, limits: const DecodeLimits(maxDepth: 2, maxElements: 2, maxBytes: 0)), {
          'inner': {'name': ''}
        }),
        isTrue);
    // Omitted (0) and written values count the same: a row is one value, its scalars are not counted
    final numS = Schema.parse('message Num { n: i32 = 1; x: f64 = 2; s: string = 3; }');
    for (final v in [
      {'n': 0, 'x': 0.0, 's': ''},
      {'n': 1, 'x': 1.5, 's': ''}
    ]) {
      expect(same(numS.decode('Num', numS.encode('Num', v), limits: const DecodeLimits(maxElements: 1)), v), isTrue);
    }
    // A leading U+FEFF is part of a string
    final bom = {'\uFEFFk': '\uFEFFv', 'list': ['\uFEFFa', '\uFEFFb'], 'two': '\uFEFF\uFEFFx'};
    expect(same(WirePack.decode(WirePack.encode(bom)), bom), isTrue);
  });

  test('small values', () {
    final v = {'id': 1, 'name': 'title', 'tags': ['a', 'b'], 'score': 1.5, 'ok': true, 'none': null};
    expect(same(WirePack.decode(WirePack.encode(v)), v), isTrue);
    final s = Schema.parse('message T { id: i64 = 1; name: string = 2; at: string = 3; }');
    final t = {'id': 5, 'name': 'x', 'at': '2026-01-02T03:04:05Z'};
    expect(same(s.decode('T', s.encode('T', t)), t), isTrue);
  });
}
