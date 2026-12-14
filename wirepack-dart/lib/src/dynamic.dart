// WirePack Dynamic (no schema): Dart values <-> WirePack. Produces the same bytes as the Rust implementation.
//
// Encodable values: null, bool, int, BigInt (up to 64 bits), double (not NaN or infinite), String,
//   List / Iterable, Map<String, dynamic>
// Decoded values: null, bool, int, BigInt (unsigned integers of 2^63 or more), double, String, List<Object?>,
//   Map<String, Object?> (keeps the key order)
import 'dart:typed_data';

import 'core.dart';

/// Encoding and decoding of WirePack Dynamic
class WirePack {
  WirePack._();

  /// Encodes a Dart value as WirePack. keyDict is an optional key dictionary shared by both sides
  static Uint8List encode(Object? value, {List<String>? keyDict}) {
    final e = _DynEnc();
    if (keyDict != null) {
      for (var i = 0; i < keyDict.length; i++) {
        e.keys[keyDict[i]] = i;
      }
    }
    e.w.u8(VERSION);
    e.value(value);
    return e.w.toBytes();
  }

  /// Encodes in **canonical form**: every implementation (Rust, JavaScript, WebAssembly, Kotlin,
  /// Swift, Dart) writes the same bytes for the same JSON value, and so does every call.
  /// Map keys are written in UTF-8 byte order (whatever the map's order), and a double with an
  /// integral value of at most 2^53 - 1 in magnitude is written as an integer (-0.0 is 0).
  /// Decoding is the same as for [encode].
  static Uint8List encodeCanonical(Object? value, {List<String>? keyDict}) =>
      encode(canonical(value), keyDict: keyDict);

  /// Decodes WirePack. [limits] protect against hostile input (default [DecodeLimits.defaults])
  static Object? decode(Uint8List bytes, {List<String>? keyDict, DecodeLimits? limits}) => withLimits(limits, () {
        final d = _DynDec(Reader(bytes));
        if (keyDict != null) d.keys.addAll(keyDict);
        final ver = d.r.u8();
        if (ver != VERSION && ver != VERSION_1) throw WirePackException('unknown version');
        final v = d.node();
        if (d.r.p != bytes.length) throw WirePackException('trailing bytes');
        return v;
      });
}

/// Compares strings in UTF-8 byte order (the same as code point order; compareTo compares UTF-16 units)
int compareUtf8(String a, String b) {
  final x = a.runes.iterator, y = b.runes.iterator;
  while (true) {
    final hx = x.moveNext(), hy = y.moveNext();
    if (!hx || !hy) return hx ? 1 : (hy ? -1 : 0);
    if (x.current != y.current) return x.current - y.current;
  }
}

/// The canonical form of a value: keys in UTF-8 byte order, integral decimals (up to 2^53 - 1) as integers
Object? canonical(Object? v) {
  if (v is double) {
    if (v.isFinite && v == v.truncateToDouble() && v.abs() <= 9007199254740991) return v.toInt();
    return v;
  }
  if (v is Map) {
    final keys = [for (final k in v.keys) k as String]..sort(compareUtf8);
    return <String, Object?>{for (final k in keys) k: canonical(v[k])};
  }
  if (v is Iterable) return [for (final x in v) canonical(x)];
  return v;
}

// ---------- value kinds ----------

const int _kNull = 0, _kBool = 1, _kInt = 2, _kU64 = 3, _kF64 = 4, _kStr = 5, _kArr = 6, _kObj = 7;

final BigInt _i64Min = BigInt.from(-0x7FFFFFFFFFFFFFFF - 1);
final BigInt _i64Max = BigInt.from(0x7FFFFFFFFFFFFFFF);
final BigInt _u64Max = (BigInt.one << 64) - BigInt.one;

int _kind(Object? v) {
  if (v == null) return _kNull;
  if (v is bool) return _kBool;
  if (v is int) return _kInt;
  if (v is double) {
    if (v.isNaN || v.isInfinite) throw WirePackException('NaN and infinity cannot be encoded');
    return _kF64;
  }
  if (v is BigInt) {
    if (v >= _i64Min && v <= _i64Max) return _kInt;
    if (v >= BigInt.zero && v <= _u64Max) return _kU64;
    throw WirePackException('integers beyond 64 bits cannot be encoded: $v');
  }
  if (v is String) return _kStr;
  if (v is Map) return _kObj;
  if (v is Iterable) return _kArr;
  throw WirePackException('cannot encode values of type ${v.runtimeType}');
}

/// An int, or a BigInt as a 64-bit bit pattern
int _asInt(Object? v) => v is int ? v : (v as BigInt).toSigned(64).toInt();

List<Object?> _asList(Object? v) => v is List ? v : (v as Iterable).toList();

Map<String, Object?> _asMap(Object? v) {
  final m = v as Map;
  for (final k in m.keys) {
    if (k is! String) throw WirePackException('object keys must be strings');
  }
  return m.cast<String, Object?>();
}

/// Broad kind of a value (number / string / boolean / array)
int _group(int k) {
  switch (k) {
    case _kInt:
    case _kF64:
      return 1;
    case _kStr:
      return 2;
    case _kBool:
      return 3;
    case _kArr:
      return 4;
    default:
      return 0;
  }
}

bool _uniformGroup(List<Object?> a) {
  final g = _group(_kind(a[0]));
  return g != 0 && a.every((x) => _group(_kind(x)) == g);
}

List<String>? _tableKeys(List<Object?> rows) {
  if (rows.isEmpty || _kind(rows[0]) != _kObj) return null;
  final keys = _asMap(rows[0]).keys.toList();
  for (var i = 1; i < rows.length; i++) {
    final r = rows[i];
    if (_kind(r) != _kObj) return null;
    final m = _asMap(r);
    if (m.length != keys.length) return null;
    var j = 0;
    for (final k in m.keys) {
      if (keys[j++] != k) return null;
    }
  }
  return keys;
}

/// Keys of all rows (in order of first appearance) for a table of objects whose keys differ by row
List<String>? _unionKeys(List<Object?> rows) {
  final seen = <String>{};
  final keys = <String>[];
  var total = 0;
  for (final r in rows) {
    if (_kind(r) != _kObj) return null;
    final m = _asMap(r);
    total += m.length;
    for (final k in m.keys) {
      if (seen.add(k)) keys.add(k);
    }
  }
  if (keys.isEmpty || total * 2 < rows.length * keys.length) return null;
  return keys;
}

final RegExp _ident = RegExp(r'^[A-Za-z_][A-Za-z0-9_]*$');

/// Whether an object is a map keyed by IDs or names (stored as a column of keys + a column of values)
bool _mapLike(Map<String, Object?> m) {
  final n = m.length;
  if (n < 8) return false;
  if (n < 64 && m.keys.every(_ident.hasMatch)) return false;
  final vals = m.values.toList();
  if (_kind(vals[0]) == _kObj) return _tableKeys(vals) != null || _unionKeys(vals) != null;
  return _uniformGroup(vals);
}

const int _exact = 1 << 53;

// ---------- encoding ----------

class _DynEnc {
  final Writer w = Writer(1024);
  final Map<String, int> keys = {};
  final Map<String, int> _strs = {};

  void _key(String k) {
    final i = keys[k];
    if (i != null) {
      w.varint(i << 1);
    } else {
      final b = utf8Bytes(k);
      w.varint((b.length << 1) | 1);
      w.bytes(b);
      keys[k] = keys.length;
    }
  }

  void _string(String s) {
    final i = _strs[s];
    if (i != null) {
      w.u8(T_STR_REF);
      w.varint(i);
      return;
    }
    final b = utf8Bytes(s);
    if (b.length < 32) {
      w.u8(FIXSTR + b.length);
    } else {
      w.u8(T_STR);
      w.varint(b.length);
    }
    w.bytes(b);
    _strs[s] = _strs.length;
  }

  void value(Object? v) {
    switch (_kind(v)) {
      case _kNull:
        w.u8(T_NULL);
        break;
      case _kBool:
        w.u8(v as bool ? T_TRUE : T_FALSE);
        break;
      case _kInt:
        final i = _asInt(v);
        if (i >= SMALL_MIN && i <= SMALL_MAX) {
          w.u8(SMALL_BASE + (i - SMALL_MIN));
        } else {
          w.u8(T_INT);
          w.zint(i);
        }
        break;
      case _kU64:
        w.u8(T_U64);
        w.varint(_asInt(v));
        break;
      case _kF64:
        final f = v as double;
        if (isExactF32(f)) {
          w.u8(T_F32);
          w.f32(f);
        } else {
          w.u8(T_F64);
          w.f64(f);
        }
        break;
      case _kStr:
        _string(v as String);
        break;
      case _kArr:
        final a = _asList(v);
        if (a.length >= 2) {
          final tk = _tableKeys(a);
          if (tk != null) {
            w.u8(T_TABLE);
            w.varint(a.length);
            _table(a, tk);
            return;
          }
          final uk = _unionKeys(a);
          if (uk != null) {
            w.u8(T_TABLE);
            w.varint(a.length);
            _sparseTable(a, uk);
            return;
          }
          // Arrays of only numbers, only strings, only booleans or only arrays are stored as one column
          if (_uniformGroup(a)) {
            w.u8(T_COLARR);
            w.varint(a.length);
            column(a);
            return;
          }
        }
        if (a.length < 16) {
          w.u8(FIXARR + a.length);
        } else {
          w.u8(T_ARR);
          w.varint(a.length);
        }
        for (final x in a) {
          value(x);
        }
        break;
      case _kObj:
        final m = _asMap(v);
        if (_mapLike(m)) {
          w.u8(T_MAP);
          w.varint(m.length);
          w.strColumn(m.keys.toList());
          column(m.values.toList());
          return;
        }
        if (m.length < 16) {
          w.u8(FIXOBJ + m.length);
        } else {
          w.u8(T_OBJ);
          w.varint(m.length);
        }
        m.forEach((k, x) {
          _key(k);
          value(x);
        });
        break;
    }
  }

  void _table(List<Object?> rows, List<String> keys) {
    w.varint(keys.length);
    final cols = List<List<Object?>>.generate(keys.length, (_) => []);
    for (final r in rows) {
      var j = 0;
      for (final x in _asMap(r).values) {
        cols[j++].add(x);
      }
    }
    for (var j = 0; j < keys.length; j++) {
      _key(keys[j]);
      column(cols[j]);
    }
  }

  /// A table whose rows have different keys. A column for a key present in only some rows is presence bits + the values in those rows
  void _sparseTable(List<Object?> rows, List<String> keys) {
    w.varint(keys.length);
    final pos = <String, int>{for (var i = 0; i < keys.length; i++) keys[i]: i};
    final cols = List<List<Object?>>.generate(keys.length, (_) => []);
    final present = List<List<bool>>.generate(keys.length, (_) => List<bool>.filled(rows.length, false));
    for (var i = 0; i < rows.length; i++) {
      _asMap(rows[i]).forEach((k, x) {
        final j = pos[k]!;
        cols[j].add(x);
        present[j][i] = true;
      });
    }
    for (var j = 0; j < keys.length; j++) {
      _key(keys[j]);
      if (cols[j].length < rows.length) {
        w.u8(C_SPARSE);
        final pr = present[j];
        w.bitmap(rows.length, (i) => pr[i]);
      }
      column(cols[j]);
    }
  }

  void column(List<Object?> vals) {
    final n = vals.length;
    final kinds = [for (final v in vals) _kind(v)];
    final nulls = kinds.where((k) => k == _kNull).length;
    if (nulls == n) {
      w.u8(C_ALLNULL);
      return;
    }
    if (nulls > 0) {
      w.u8(C_NULLABLE);
      w.bitmap(n, (i) => kinds[i] != _kNull);
      column([for (var i = 0; i < n; i++) if (kinds[i] != _kNull) vals[i]]);
      return;
    }
    final k0 = kinds[0];
    final same = kinds.every((k) => k == k0);
    if (same) {
      switch (k0) {
        case _kBool:
          w.u8(C_BOOL);
          w.bitmap(n, (i) => vals[i] as bool);
          return;
        case _kInt:
          w.u8(C_INT);
          w.ints([for (final v in vals) _asInt(v)]);
          return;
        case _kF64:
          w.floats([for (final v in vals) v as double]);
          return;
        case _kStr:
          w.strColumn([for (final v in vals) v as String]);
          return;
        case _kObj:
          final tk = _tableKeys(vals);
          if (tk != null) {
            w.u8(C_TABLE);
            _table(vals, tk);
            return;
          }
          final uk = _unionKeys(vals);
          if (uk != null) {
            w.u8(C_TABLE);
            _sparseTable(vals, uk);
            return;
          }
          break;
        case _kArr:
          final arrs = [for (final v in vals) _asList(v)];
          // Same-length arrays with different types by position (tuples) are stored as one column per position
          final l = arrs[0].length;
          if (l >= 2 && l <= 64 && arrs.every((a) => a.length == l)) {
            final flat = [for (final a in arrs) ...a];
            if (!_uniformGroup(flat) && flat.every((x) => _kind(x) != _kObj)) {
              w.u8(C_TUPLE);
              w.varint(l);
              for (var j = 0; j < l; j++) {
                column([for (final a in arrs) a[j]]);
              }
              return;
            }
          }
          w.u8(C_LIST);
          w.ints([for (final a in arrs) a.length]);
          column([for (final a in arrs) ...a]);
          return;
      }
    }
    // A column of mixed integers and decimals is treated as decimals (same rule as Rust and JS)
    var mixed = !same;
    if (mixed) {
      for (var i = 0; i < n; i++) {
        if (kinds[i] == _kF64) continue;
        if (kinds[i] == _kInt) {
          final x = _asInt(vals[i]);
          if (x >= -_exact && x <= _exact) continue;
        }
        mixed = false;
        break;
      }
    }
    if (mixed) {
      w.floats([for (var i = 0; i < n; i++) kinds[i] == _kInt ? _asInt(vals[i]).toDouble() : vals[i] as double]);
      return;
    }
    w.u8(C_GENERIC);
    for (final v in vals) {
      value(v);
    }
  }
}

// ---------- decoding ----------

const Object _missing = Object();

class _DynDec {
  final Reader r;
  final List<String> keys = [];
  final List<String> _strs = [];

  _DynDec(this.r);

  String _key() {
    final k = r.varint();
    if (k & 1 == 1) {
      final n = k >>> 1;
      if (n > r.end - r.p) throw WirePackException('eof');
      // The bytes are counted by the caller: once in an object, once per row in a table
      final s = r.str(n);
      keys.add(s);
      return s;
    }
    final i = k >>> 1;
    if (i >= keys.length) throw WirePackException('bad key ref');
    return keys[i];
  }

  String _newStr(int n) {
    chargeBytes(n);
    final s = r.str(n);
    _strs.add(s);
    return s;
  }

  List<Object?> _arr(int n) {
    final a = <Object?>[];
    for (var i = 0; i < n; i++) {
      a.add(node());
    }
    return a;
  }

  Map<String, Object?> _obj(int n) {
    final m = <String, Object?>{};
    for (var i = 0; i < n; i++) {
      final k = _key();
      chargeBytes(utf8Length(k));
      m[k] = node();
    }
    return m;
  }

  Object? node() {
    final t = r.u8();
    // Only containers nest (scalars cost no depth check)
    final container = (t >= FIXOBJ && t <= 0x7F) || t == T_ARR || t == T_OBJ || t == T_TABLE || t == T_COLARR || t == T_MAP;
    return container ? nested(() => _nodeBody(t)) : _nodeBody(t);
  }

  Object? _nodeBody(int t) {
    switch (t) {
      case T_NULL:
        return null;
      case T_FALSE:
        return false;
      case T_TRUE:
        return true;
      case T_INT:
        return unzz(r.varint());
      case T_U64:
        final u = r.varint();
        return u >= 0 ? u : bigU64(u);
      case T_F32:
        return r.f32();
      case T_F64:
        return r.f64();
      case T_STR:
        return _newStr(r.len());
      case T_STR_REF:
        final i = r.varint();
        if (i < 0 || i >= _strs.length) throw WirePackException('bad str ref');
        chargeBytes(utf8Length(_strs[i]));
        return _strs[i];
      case T_ARR:
        return _arr(r.count());
      case T_OBJ:
        return _obj(r.count());
      case T_TABLE:
        return _table(r.count());
      case T_COLARR:
        return column(r.count());
      case T_MAP:
        final n = r.count();
        final ks = r.stringsAfterTag(r.u8(), n);
        if (ks == null) throw WirePackException('map keys must be strings');
        final vs = column(n);
        final m = <String, Object?>{};
        for (var i = 0; i < n; i++) {
          m[ks[i]] = vs[i];
        }
        return m;
    }
    if (t >= FIXSTR && t <= 0x3F) return _newStr(t - FIXSTR);
    if (t >= FIXOBJ && t <= 0x6F) {
      charge(t - FIXOBJ);
      return _obj(t - FIXOBJ);
    }
    if (t >= FIXARR && t <= 0x7F) {
      charge(t - FIXARR);
      return _arr(t - FIXARR);
    }
    if (t >= SMALL_BASE) return t - SMALL_BASE + SMALL_MIN;
    throw WirePackException('bad tag $t');
  }

  List<Object?> _table(int n) {
    final ncols = r.len();
    final ks = <String>[];
    final cols = <List<Object?>>[];
    for (var j = 0; j < ncols; j++) {
      final key = _key();
      ks.add(key);
      if (r.peek() == C_SPARSE) {
        r.p++;
        final present = r.bits(n);
        final cnt = present.where((p) => p).length;
        // The key is repeated on every row that has it
        chargeBytes(utf8Length(key) * cnt);
        final inner = column(cnt);
        var k = 0;
        cols.add([for (final p in present) p ? inner[k++] : _missing]);
      } else {
        chargeBytes(utf8Length(key) * n);
        cols.add(column(n));
      }
    }
    return List<Object?>.generate(n, (i) {
      final m = <String, Object?>{};
      for (var j = 0; j < ncols; j++) {
        final v = cols[j][i];
        if (!identical(v, _missing)) m[ks[j]] = v;
      }
      return m;
    });
  }

  List<Object?> column(int n) {
    charge(n);
    final t = r.u8();
    // Only columns that contain other columns or values nest
    final container = t == C_GENERIC || t == C_NULLABLE || t == C_TABLE || t == C_LIST || t == C_TUPLE;
    return container ? nested(() => _columnBody(t, n)) : _columnBody(t, n);
  }

  List<Object?> _columnBody(int t, int n) {
    switch (t) {
      case C_ALLNULL:
        return List<Object?>.filled(n, null);
      case C_NULLABLE:
        final present = r.bits(n);
        final inner = column(present.where((p) => p).length);
        var k = 0;
        return [for (final p in present) p ? inner[k++] : null];
      case C_BOOL:
        return List<Object?>.of(r.bits(n));
      case C_INT:
        return List<Object?>.of(r.ints(n));
      case C_DEC:
      case C_F32:
      case C_F64:
        return List<Object?>.of(r.floatsAfterTag(t, n));
      case C_TUPLE:
        final l = r.len();
        if (l > 64) throw WirePackException('tuple too long');
        final cols = [for (var j = 0; j < l; j++) column(n)];
        return List<Object?>.generate(n, (i) => [for (var j = 0; j < l; j++) cols[j][i]]);
      case C_TABLE:
        return _table(n);
      case C_LIST:
        final lens = r.ints(n);
        var total = 0;
        for (final l in lens) {
          if (l < 0) throw WirePackException('negative list length');
          total += l;
        }
        final inner = column(total);
        var off = 0;
        return List<Object?>.generate(n, (i) {
          final s = inner.sublist(off, off + lens[i]);
          off += lens[i];
          return s;
        });
      case C_GENERIC:
        return [for (var i = 0; i < n; i++) node()];
    }
    final ss = r.stringsAfterTag(t, n);
    if (ss == null) throw WirePackException('bad column tag $t');
    return List<Object?>.of(ss);
  }
}

// ---------- WirePack Stream ----------
// WirePack Dynamic values sent one after another, for streaming responses such as AI chat completions
// or server-sent events. Each frame decodes as soon as it arrives. Keys and strings sent in earlier frames
// are remembered by both sides and referenced by number in later frames (SPEC.md §6).

/// Constants of WirePack Stream
class WirePackStream {
  WirePackStream._();

  /// The media type for WirePack streams (Content-Type / Accept)
  static const mediaType = 'application/vnd.wirepack-stream';

  /// First byte of a stream ('W')
  static const magic = 0x57;

  /// Number of keys and strings carried over from one frame to the next (each table)
  static const carryLimit = 1024;

  /// Largest frame accepted by the decoder (64 MiB)
  static const maxFrame = 64 << 20;
}

List<int> _varintBytes(int x) {
  final out = <int>[];
  while (x >= 0x80) {
    out.add((x & 0x7f) | 0x80);
    x >>= 7;
  }
  out.add(x);
  return out;
}

/// Encodes values as the frames of a WirePack stream. Send the returned bytes in order.
class StreamEncoder {
  final _DynEnc _e = _DynEnc();
  bool _started = false;
  final int _keyLimit;

  StreamEncoder({List<String>? keyDict})
      : _keyLimit = keyDict != null && keyDict.length > WirePackStream.carryLimit
            ? keyDict.length
            : WirePackStream.carryLimit {
    if (keyDict != null) {
      for (var i = 0; i < keyDict.length; i++) {
        _e.keys[keyDict[i]] = i;
      }
    }
  }

  /// Encodes a value as the next frame (the first frame also carries the stream header)
  Uint8List encode(Object? value) {
    _e.w.len = 0;
    _e.value(value);
    // Carry over only the first entries of each table
    if (_e.keys.length > _keyLimit) _e.keys.removeWhere((_, i) => i >= _keyLimit);
    if (_e._strs.length > WirePackStream.carryLimit) {
      _e._strs.removeWhere((_, i) => i >= WirePackStream.carryLimit);
    }
    final head = _started ? const <int>[] : const [WirePackStream.magic, VERSION];
    _started = true;
    final len = _varintBytes(_e.w.len);
    final out = Uint8List(head.length + len.length + _e.w.len);
    out.setRange(0, head.length, head);
    out.setRange(head.length, head.length + len.length, len);
    out.setRange(head.length + len.length, out.length, _e.w.buf);
    return out;
  }

  /// The end-of-stream marker (with the header if no frame was written)
  Uint8List end() {
    final out = _started ? Uint8List.fromList(const [0]) : Uint8List.fromList(const [WirePackStream.magic, VERSION, 0]);
    _started = true;
    return out;
  }
}

/// Returned by [StreamDecoder.next] when no complete frame is available
const Object streamNone = _StreamNone();

class _StreamNone {
  const _StreamNone();
}

/// Decodes a WirePack stream. Push bytes as they arrive, then call [next] until it returns [streamNone].
class StreamDecoder {
  Uint8List _buf = Uint8List(0);
  int _pos = 0;
  final List<String> _keys;
  final List<String> _strs = [];
  final int _keyLimit;
  bool _header = false;
  bool _ended = false;
  final DecodeLimits? _limits;

  StreamDecoder({List<String>? keyDict, DecodeLimits? limits})
      : _limits = limits,
        _keys = [...?keyDict],
        _keyLimit = keyDict != null && keyDict.length > WirePackStream.carryLimit
            ? keyDict.length
            : WirePackStream.carryLimit;

  /// Whether the end-of-stream marker has been read
  bool get ended => _ended;

  /// Bytes received but not decoded yet (an incomplete frame)
  int get pending => _buf.length - _pos;

  /// Adds received bytes (pieces of any size)
  void push(List<int> bytes) {
    final rest = _buf.length - _pos;
    final nb = Uint8List(rest + bytes.length);
    nb.setRange(0, rest, _buf, _pos);
    nb.setRange(rest, nb.length, bytes);
    _buf = nb;
    _pos = 0;
  }

  /// The next complete frame, or [streamNone] if more bytes are needed or the stream has ended
  /// (a frame can itself decode to null, so the absence of a frame is a separate value)
  Object? next() {
    if (_ended) return streamNone;
    final b = _buf;
    if (!_header) {
      if (b.length - _pos < 2) return streamNone;
      if (b[_pos] != WirePackStream.magic) throw WirePackException('not a WirePack stream');
      if (b[_pos + 1] != VERSION) throw WirePackException('unsupported WirePack stream revision ${b[_pos + 1]}');
      _pos += 2;
      _header = true;
    }
    var len = 0, shift = 0, i = _pos;
    while (true) {
      if (i >= b.length) return streamNone;
      final c = b[i++];
      if (shift >= 35) throw WirePackException('frame length overflow');
      len |= (c & 0x7f) << shift;
      shift += 7;
      if (c < 0x80) break;
    }
    if (len == 0) {
      _pos = i;
      _ended = true;
      return streamNone;
    }
    if (len > WirePackStream.maxFrame) throw WirePackException('frame too large');
    if (b.length - i < len) return streamNone;
    final d = _DynDec(Reader(b, i, i + len));
    d.keys.addAll(_keys);
    d._strs.addAll(_strs);
    final k0 = _keys.length, s0 = _strs.length;
    final v = withLimits(_limits, () {
      final x = d.node();
      if (d.r.p != i + len) throw WirePackException('trailing bytes in frame');
      return x;
    });
    for (var j = k0; j < d.keys.length && j < _keyLimit; j++) {
      _keys.add(d.keys[j]);
    }
    for (var j = s0; j < d._strs.length && j < WirePackStream.carryLimit; j++) {
      _strs.add(d._strs[j]);
    }
    _pos = i + len;
    return v;
  }

  /// Decodes a byte stream (for example an HTTP response body) and yields each value as its frame arrives
  Stream<Object?> bind(Stream<List<int>> bytes) async* {
    await for (final chunk in bytes) {
      push(chunk);
      for (var v = next(); !identical(v, streamNone); v = next()) {
        yield v;
      }
      if (_ended) return;
    }
    if (!_ended && pending > 0) throw WirePackException('the stream ends inside a frame');
  }
}
