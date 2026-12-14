// Shared building blocks of WirePack: reading and writing bytes, varints, column encodings.
// Same algorithm as the Rust reference implementation: the same input gives the same bytes.
// int is treated as 64-bit (Flutter on mobile and desktop; on the Web, integers beyond 2^53 are not exact)
import 'dart:convert';
import 'dart:typed_data';

class WirePackException implements Exception {
  final String message;
  WirePackException(this.message);
  @override
  String toString() => 'WirePackException: $message';
}

// Format revision of WirePack Dynamic (revision 2 added maps, tables whose rows have different keys, and tuple columns; the decoder reads 1 and 2)
const int VERSION = 2;
const int VERSION_1 = 1;
const int VERSION_S = 0x53;
const int VERSION_S2 = 0x54;

// value tags
const int T_NULL = 0x00, T_FALSE = 0x01, T_TRUE = 0x02, T_INT = 0x03, T_F32 = 0x04, T_F64 = 0x05;
const int T_STR = 0x06, T_STR_REF = 0x07, T_ARR = 0x08, T_OBJ = 0x09, T_TABLE = 0x0A, T_U64 = 0x0B;
const int T_COLARR = 0x0C, T_MAP = 0x0D;
const int FIXSTR = 0x20, FIXOBJ = 0x60, FIXARR = 0x70, SMALL_BASE = 0x80, SMALL_MIN = -16, SMALL_MAX = 111;

// column tags
const int C_GENERIC = 0, C_NULLABLE = 1, C_ALLNULL = 2, C_BOOL = 3, C_INT = 4, C_F32 = 5, C_F64 = 6;
const int C_DEC = 7, C_STR_RAW = 8, C_STR_DICT = 9, C_STR_AFFIX = 10, C_STR_ISO = 11, C_TABLE = 12;
const int C_LIST = 13, C_SPARSE = 14, C_TUPLE = 15;
const int I_RAW = 0, I_DELTA = 1;

// ---------- integer utilities ----------

int zz(int x) => (x << 1) ^ (x >> 63);
int unzz(int x) => (x >>> 1) ^ -(x & 1);

/// Byte size of a varint, read as unsigned 64-bit
int varintLen(int x) {
  var v = x;
  var n = 1;
  while (v & ~0x7F != 0) {
    v = v >>> 7;
    n++;
  }
  return n;
}

/// Encoding of an integer column (plain / delta) and its byte size (same as ints_plan in Rust)
List<int> intsPlan(List<int> xs) {
  var raw = 0, delta = 0, prev = 0;
  for (final x in xs) {
    raw += varintLen(zz(x));
    delta += varintLen(zz(x - prev));
    prev = x;
  }
  return delta < raw ? [I_DELTA, delta + 1] : [I_RAW, raw + 1];
}

final List<double> _pow10 = List<double>.generate(19, (k) {
  var v = 1.0;
  for (var i = 0; i < k; i++) {
    v *= 10.0;
  }
  return v;
});

final ByteData _scratch = ByteData(8);

int doubleBits(double f) {
  _scratch.setFloat64(0, f, Endian.little);
  return _scratch.getInt64(0, Endian.little);
}

bool isExactF32(double f) {
  _scratch.setFloat32(0, f, Endian.little);
  return _scratch.getFloat32(0, Endian.little) == f;
}

// ---------- UTF-8 ----------

/// String to UTF-8 (lone surrogates become U+FFFD, as in the JS implementation)
Uint8List utf8Bytes(String s) {
  final List<int> r = utf8.encode(s);
  return r is Uint8List ? r : Uint8List.fromList(r);
}

/// UTF-8 to string (invalid UTF-8 is an error; a leading U+FEFF is kept as part of the string)
String decodeUtf8(Uint8List b, int off, int end) {
  try {
    // utf8.decode drops a leading byte order mark (EF BB BF), so decode the rest and put each U+FEFF back
    var p = off;
    while (end - p >= 3 && b[p] == 0xEF && b[p + 1] == 0xBB && b[p + 2] == 0xBF) {
      p += 3;
    }
    final rest = utf8.decode(Uint8List.sublistView(b, p, end), allowMalformed: false);
    return p == off ? rest : '\uFEFF' * ((p - off) ~/ 3) + rest;
  } on FormatException {
    throw WirePackException('utf8');
  }
}

// ---------- ISO 8601 timestamps ----------

int _floorDiv(int a, int b) {
  final q = a ~/ b;
  return (a % b != 0 && ((a < 0) != (b < 0))) ? q - 1 : q;
}

int _daysFromCivil(int y0, int m, int d) {
  final y = m <= 2 ? y0 - 1 : y0;
  final era = (y >= 0 ? y : y - 399) ~/ 400;
  final yoe = y - era * 400;
  final mp = (m + 9) % 12;
  final doy = (153 * mp + 2) ~/ 5 + d - 1;
  final doe = yoe * 365 + yoe ~/ 4 - yoe ~/ 100 + doy;
  return era * 146097 + doe - 719468;
}

List<int> _civilFromDays(int z0) {
  final z = z0 + 719468;
  final era = (z >= 0 ? z : z - 146096) ~/ 146097;
  final doe = z - era * 146097;
  final yoe = (doe - doe ~/ 1460 + doe ~/ 36524 - doe ~/ 146096) ~/ 365;
  final y = yoe + era * 400;
  final doy = doe - (365 * yoe + yoe ~/ 4 - yoe ~/ 100);
  final mp = (5 * doy + 2) ~/ 153;
  final d = doy - (153 * mp + 2) ~/ 5 + 1;
  final m = mp < 10 ? mp + 3 : mp - 9;
  return [m <= 2 ? y + 1 : y, m, d];
}

int _num(List<int> b, int a, int e) {
  var v = 0;
  for (var i = a; i < e; i++) {
    final c = b[i] - 48;
    if (c < 0 || c > 9) return -1;
    v = v * 10 + c;
  }
  return v;
}

/// "YYYY-MM-DDTHH:MM:SSZ" ([0, seconds]) / "YYYY-MM-DDTHH:MM:SS.mmmZ" ([1, milliseconds]), or null
List<int>? parseIso(List<int> b) {
  final len = b.length;
  final int variant;
  if (len == 20) {
    variant = 0;
  } else if (len == 24) {
    variant = 1;
  } else {
    return null;
  }
  if (b[4] != 0x2D || b[7] != 0x2D || b[10] != 0x54 || b[13] != 0x3A || b[16] != 0x3A || b[len - 1] != 0x5A) return null;
  final y = _num(b, 0, 4), mo = _num(b, 5, 7), d = _num(b, 8, 10);
  final h = _num(b, 11, 13), mi = _num(b, 14, 16), se = _num(b, 17, 19);
  if (y < 0 || mo < 1 || mo > 12 || d < 1 || d > 31 || h < 0 || h > 23 || mi < 0 || mi > 59 || se < 0 || se > 59) {
    return null;
  }
  final leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
  final mdays = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][mo - 1];
  if (d > mdays) return null;
  final secs = _daysFromCivil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se;
  if (variant == 1) {
    if (b[19] != 0x2E) return null;
    final ms = _num(b, 20, 23);
    if (ms < 0) return null;
    return [1, secs * 1000 + ms];
  }
  return [0, secs];
}

String formatIso(int variant, int v) {
  final secs = variant == 1 ? _floorDiv(v, 1000) : v;
  final ms = variant == 1 ? v - secs * 1000 : 0;
  final days = _floorDiv(secs, 86400);
  final rem = secs - days * 86400;
  final c = _civilFromDays(days);
  String p(int x, int w) => x.toString().padLeft(w, '0');
  final base = '${p(c[0], 4)}-${p(c[1], 2)}-${p(c[2], 2)}T${p(rem ~/ 3600, 2)}:${p(rem % 3600 ~/ 60, 2)}:${p(rem % 60, 2)}';
  return variant == 1 ? '$base.${p(ms, 3)}Z' : '${base}Z';
}

/// Returns the value of a decimal integer without leading zeros ("0" is allowed)
int? _canonicalInt(List<int> b, int a, int e) {
  final len = e - a;
  if (len <= 0 || len > 18 || (len > 1 && b[a] == 0x30)) return null;
  final v = _num(b, a, e);
  return v < 0 ? null : v;
}

bool _isDigit(int x) => x >= 0x30 && x <= 0x39;

// ---------- writing ----------

class Writer {
  Uint8List buf;
  int len = 0;
  late ByteData _bd;

  Writer([int cap = 256]) : buf = Uint8List(cap) {
    _bd = ByteData.view(buf.buffer);
  }

  void ensure(int n) {
    if (len + n > buf.length) {
      var c = buf.length * 2;
      while (c < len + n) {
        c *= 2;
      }
      final nb = Uint8List(c);
      nb.setRange(0, len, buf);
      buf = nb;
      _bd = ByteData.view(buf.buffer);
    }
  }

  void u8(int x) {
    ensure(1);
    buf[len++] = x & 0xFF;
  }

  /// Unsigned 64-bit varint
  void varint(int x) {
    ensure(10);
    var v = x;
    while (v & ~0x7F != 0) {
      buf[len++] = (v & 0x7F) | 0x80;
      v = v >>> 7;
    }
    buf[len++] = v;
  }

  void zint(int x) => varint(zz(x));

  void bytes(List<int> b, [int off = 0, int? n]) {
    final cnt = n ?? b.length - off;
    ensure(cnt);
    buf.setRange(len, len + cnt, b, off);
    len += cnt;
  }

  void f32(double f) {
    ensure(4);
    _bd.setFloat32(len, f, Endian.little);
    len += 4;
  }

  void f64(double f) {
    ensure(8);
    _bd.setFloat64(len, f, Endian.little);
    len += 8;
  }

  void bitmap(int n, bool Function(int) bit) {
    ensure((n + 7) >> 3);
    var cur = 0;
    for (var i = 0; i < n; i++) {
      if (bit(i)) cur |= 1 << (i & 7);
      if (i & 7 == 7) {
        buf[len++] = cur;
        cur = 0;
      }
    }
    if (n & 7 != 0) buf[len++] = cur;
  }

  /// Length (varint) + what body writes. Most are under 128 bytes, so one byte is reserved and the data is shifted if more is needed
  void withLength(void Function() body) {
    final start = len;
    u8(0);
    body();
    final n = len - start - 1;
    if (n < 0x80) {
      buf[start] = n;
      return;
    }
    final k = varintLen(n);
    ensure(k - 1);
    buf.setRange(start + k, start + k + n, Uint8List.fromList(buf.sublist(start + 1, start + 1 + n)));
    var v = n;
    var p = start;
    while (v & ~0x7F != 0) {
      buf[p++] = (v & 0x7F) | 0x80;
      v = v >>> 7;
    }
    buf[p] = v;
    len += k - 1;
  }

  Uint8List toBytes() => Uint8List.fromList(Uint8List.sublistView(buf, 0, len));

  // ---------- column encodings (same as Enc in Rust) ----------

  /// Integer column: encoding (plain / delta) + values
  void ints(List<int> xs) {
    final mode = intsPlan(xs)[0];
    u8(mode);
    var prev = 0;
    for (final x in xs) {
      zint(mode == I_DELTA ? x - prev : x);
      prev = x;
    }
  }

  /// Decimal column: an integer column if 10^k times the values are integers, f32 if exact, otherwise f64
  void floats(List<double> fs) {
    bool exact(double f, int k) {
      final s = _pow10[k];
      final m = (f * s).roundToDouble();
      return m.abs() <= 9.0e15 && doubleBits(m.toInt().toDouble() / s) == doubleBits(f);
    }

    var kmax = 0;
    for (final f in fs) {
      while (kmax <= 6 && !exact(f, kmax)) {
        kmax++;
      }
      if (kmax > 6) break;
    }
    for (var k = kmax; k <= 6; k++) {
      if (fs.every((f) => exact(f, k))) {
        final s = _pow10[k];
        u8(C_DEC);
        u8(k);
        ints([for (final f in fs) (f * s).roundToDouble().toInt()]);
        return;
      }
    }
    if (fs.every(isExactF32)) {
      u8(C_F32);
      for (final f in fs) {
        f32(f);
      }
    } else {
      u8(C_F64);
      for (final f in fs) {
        f64(f);
      }
    }
  }

  /// String column. Picks the smallest of: timestamps as integers, prefix/suffix removal, dictionary, plain
  void strColumn(List<String> ss) {
    final n = ss.length;
    final bs = [for (final s in ss) utf8Bytes(s)];
    // 1) ISO 8601 timestamps
    final iso0 = parseIso(bs[0]);
    if (iso0 != null) {
      final xs = <int>[];
      var ok = true;
      for (final b in bs) {
        final r = parseIso(b);
        if (r == null || r[0] != iso0[0]) {
          ok = false;
          break;
        }
        xs.add(r[1]);
      }
      if (ok) {
        u8(C_STR_ISO);
        u8(iso0[0]);
        ints(xs);
        return;
      }
    }
    // 2) plain
    var raw = 0;
    for (final b in bs) {
      raw += varintLen(b.length) + b.length;
    }
    // 3) dictionary
    final dict = <String, int>{};
    final order = <int>[];
    final idx = List<int>.filled(n, 0);
    for (var i = 0; i < n; i++) {
      final id = dict.putIfAbsent(ss[i], () {
        order.add(i);
        return order.length - 1;
      });
      idx[i] = id;
    }
    var dictCost = varintLen(order.length);
    for (final i in order) {
      dictCost += varintLen(bs[i].length) + bs[i].length;
    }
    for (final i in idx) {
      dictCost += varintLen(i);
    }
    // 4) shared prefix and suffix (also tries a version that does not cut inside a number)
    int? bestP, bestQ, bestCost;
    List<int>? bestInts;
    if (n >= 2) {
      final first = bs[0];
      var lcp = first.length, minlen = first.length;
      for (var j = 1; j < n; j++) {
        final b = bs[j];
        var c = 0;
        final lim = lcp < b.length ? lcp : b.length;
        while (c < lim && b[c] == first[c]) {
          c++;
        }
        lcp = c;
        if (b.length < minlen) minlen = b.length;
      }
      var lcs = minlen - lcp;
      for (var j = 1; j < n; j++) {
        final b = bs[j];
        var c = 0;
        final lim = lcs < b.length ? lcs : b.length;
        while (c < lim && b[b.length - 1 - c] == first[first.length - 1 - c]) {
          c++;
        }
        lcs = c;
      }
      var tp = lcp;
      while (tp > 0 && _isDigit(first[tp - 1])) {
        tp--;
      }
      var ts = lcs;
      while (ts > 0 && _isDigit(first[first.length - ts])) {
        ts--;
      }
      final cands = [
        [lcp, lcs],
        if (tp != lcp || ts != lcs) [tp, ts],
      ];
      for (final c in cands) {
        final p = c[0], q = c[1];
        if (p + q == 0) continue;
        List<int>? xs = <int>[];
        for (final b in bs) {
          final v = _canonicalInt(b, p, b.length - q);
          if (v == null) {
            xs = null;
            break;
          }
          xs!.add(v);
        }
        var cost = varintLen(p) + p + varintLen(q) + q + 1;
        if (xs != null) {
          cost += intsPlan(xs)[1];
        } else {
          for (final b in bs) {
            final m = b.length - p - q;
            cost += varintLen(m) + m;
          }
        }
        if (bestCost == null || cost < bestCost) {
          bestP = p;
          bestQ = q;
          bestInts = xs;
          bestCost = cost;
        }
      }
    }
    if (bestCost != null && bestCost < raw && bestCost < dictCost) {
      final first = bs[0];
      final p = bestP!, q = bestQ!;
      u8(C_STR_AFFIX);
      varint(p);
      bytes(first, 0, p);
      varint(q);
      bytes(first, first.length - q, q);
      if (bestInts != null) {
        u8(1);
        ints(bestInts);
      } else {
        u8(0);
        for (final b in bs) {
          final m = b.length - p - q;
          varint(m);
          bytes(b, p, m);
        }
      }
    } else if (dictCost < raw) {
      u8(C_STR_DICT);
      varint(order.length);
      for (final i in order) {
        varint(bs[i].length);
        bytes(bs[i]);
      }
      for (final i in idx) {
        varint(i);
      }
    } else {
      u8(C_STR_RAW);
      for (final b in bs) {
        varint(b.length);
        bytes(b);
      }
    }
  }
}

// ---------- reading ----------

// ---------- decode limits ----------

/// Limits that protect a decoder from hostile input. WirePack can describe many values in very few
/// bytes, so the input size alone cannot bound the work: each decode call has a budget of values it
/// may produce and a maximum nesting depth. Going over either throws a [WirePackException].
class DecodeLimits {
  /// Maximum nesting of arrays, objects, columns and schema messages
  final int maxDepth;

  /// Maximum number of values one decode call may produce
  final int maxElements;

  /// Maximum total UTF-8 bytes of the strings and keys one decode call may decode from the input. A string
  /// referenced from a dictionary, rebuilt from a prefix and suffix, or a key repeated on every row of a
  /// table counts each time it appears in the result. Strings supplied by defaults for missing schema
  /// fields (including custom defaults) and schema field names are not counted: they come from the
  /// application, not from the input
  final int maxBytes;

  const DecodeLimits({this.maxDepth = 128, this.maxElements = 10000000, this.maxBytes = 64 << 20});

  static const DecodeLimits defaults = DecodeLimits();
}

// One decode call = one session (an isolate runs one call at a time); readers created for
// nested schema fields share it
bool _ctxActive = false;
int _ctxDepth = 0;
int _ctxMaxDepth = DecodeLimits.defaults.maxDepth;
int _ctxBudget = DecodeLimits.defaults.maxElements;
int _ctxMaxElements = DecodeLimits.defaults.maxElements;
int _ctxBytes = DecodeLimits.defaults.maxBytes;
int _ctxMaxBytes = DecodeLimits.defaults.maxBytes;

/// Runs [f] as one decode call with the given limits (a call already running is joined instead)
T withLimits<T>(DecodeLimits? limits, T Function() f) {
  if (_ctxActive) return f();
  final l = limits ?? DecodeLimits.defaults;
  _ctxActive = true;
  _ctxDepth = 0;
  _ctxMaxDepth = l.maxDepth;
  _ctxBudget = l.maxElements;
  _ctxMaxElements = l.maxElements;
  _ctxBytes = l.maxBytes;
  _ctxMaxBytes = l.maxBytes;
  try {
    return f();
  } finally {
    _ctxActive = false;
    _ctxDepth = 0;
    _ctxMaxDepth = DecodeLimits.defaults.maxDepth;
    _ctxBudget = DecodeLimits.defaults.maxElements;
    _ctxMaxElements = DecodeLimits.defaults.maxElements;
    _ctxBytes = DecodeLimits.defaults.maxBytes;
    _ctxMaxBytes = DecodeLimits.defaults.maxBytes;
  }
}

/// Counts [n] bytes of strings or keys against the byte budget of the running decode call
void chargeBytes(int n) {
  if (!_ctxActive) {
    if (n > _ctxMaxBytes) throw WirePackException('too many string bytes');
    return;
  }
  if (n < 0 || n > _ctxBytes) throw WirePackException('too many string bytes');
  _ctxBytes -= n;
}

/// UTF-8 byte length of a string (without encoding it)
int utf8Length(String s) {
  var n = 0;
  for (final r in s.runes) {
    n += r < 0x80 ? 1 : (r < 0x800 ? 2 : (r < 0x10000 ? 3 : 4));
  }
  return n;
}

/// Counts [n] values against the budget of the running decode call
void charge(int n) {
  if (!_ctxActive) {
    if (n > _ctxMaxElements) throw WirePackException('too many elements');
    return;
  }
  if (n < 0 || n > _ctxBudget) throw WirePackException('too many elements');
  _ctxBudget -= n;
}

/// Runs [f] one nesting level deeper
T nested<T>(T Function() f) {
  if (_ctxDepth >= _ctxMaxDepth) throw WirePackException('nesting too deep');
  _ctxDepth++;
  try {
    return f();
  } finally {
    _ctxDepth--;
  }
}

class Reader {
  final Uint8List b;
  int p;
  final int end;
  /// Whether a WirePack Schema message of format revision 2 is being read
  bool v2 = false;
  late final ByteData _bd = ByteData.sublistView(b);

  Reader(this.b, [this.p = 0, int? end])
      : end = end ?? b.length;

  int u8() {
    if (p >= end) throw WirePackException('eof');
    return b[p++];
  }

  int peek() => p < end ? b[p] : -1;

  int varint() {
    var x = 0;
    var shift = 0;
    while (true) {
      final c = u8();
      // The 10th byte holds only bit 63: anything else does not fit in 64 bits
      if (shift == 63 && c > 1) throw WirePackException('varint overflow');
      x |= (c & 0x7F) << shift;
      if (c < 0x80) return x;
      shift += 7;
    }
  }

  /// Reads a length of something that takes at least one byte per unit (a byte string, dictionary
  /// entries): it cannot exceed the rest of the input
  int len() {
    final n = varint();
    if (n < 0 || n > end - p) throw WirePackException('length too large');
    return n;
  }

  /// Reads a number of values (rows, elements). Values can take less than a byte each, so this is
  /// checked against the decode budget
  int count() {
    final n = varint();
    if (n < 0) throw WirePackException('too many elements');
    charge(n);
    return n;
  }

  /// Each element takes at least one byte, so never allocate more than the remaining bytes
  int cap(int n) => n < end - p + 1 ? n : end - p + 1;


  int skip(int n) {
    if (n < 0 || n > end - p) throw WirePackException('eof');
    final s = p;
    p += n;
    return s;
  }

  String str(int n) {
    final s = skip(n);
    return decodeUtf8(b, s, s + n);
  }

  double f32() {
    final s = skip(4);
    return _bd.getFloat32(s, Endian.little);
  }

  double f64() {
    final s = skip(8);
    return _bd.getFloat64(s, Endian.little);
  }

  List<bool> bits(int n) {
    final s = skip((n + 7) >> 3);
    return List<bool>.generate(n, (i) => (b[s + (i >> 3)] >> (i & 7)) & 1 == 1);
  }

  List<int> ints(int n) {
    final mode = u8();
    if (n > end - p) throw WirePackException('eof');
    final out = List<int>.filled(n, 0);
    var prev = 0;
    for (var i = 0; i < n; i++) {
      final v = unzz(varint());
      final x = mode == I_DELTA ? prev + v : v;
      out[i] = x;
      prev = x;
    }
    return out;
  }

  /// Decimal column (C_DEC / C_F32 / C_F64). The tag has been read
  List<double> floatsAfterTag(int t, int n) {
    switch (t) {
      case C_DEC:
        final k = u8();
        if (k > 18) throw WirePackException('bad decimal scale');
        final s = _pow10[k];
        return [for (final m in ints(n)) m.toDouble() / s];
      case C_F32:
        if (cap(n) < n) throw WirePackException('eof');
        return List<double>.generate(n, (_) => f32());
      case C_F64:
        if (cap(n) < n) throw WirePackException('eof');
        return List<double>.generate(n, (_) => f64());
      default:
        throw WirePackException('expected float column');
    }
  }

  /// String column (C_STR_*). The tag has been read. Returns null if the tag does not match
  List<String>? stringsAfterTag(int t, int n) {
    switch (t) {
      case C_STR_RAW:
        if (cap(n) < n) throw WirePackException('eof');
        return List<String>.generate(n, (_) {
          final l = len();
          chargeBytes(l);
          return str(l);
        });
      case C_STR_DICT:
        final u = len();
        if (cap(u) < u) throw WirePackException('eof');
        final dictBytes = List<int>.filled(u, 0);
        final dict = List<String>.generate(u, (i) {
          final l = len();
          dictBytes[i] = l;
          return str(l);
        });
        if (cap(n) < n) throw WirePackException('eof');
        return List<String>.generate(n, (_) {
          final i = varint();
          if (i < 0 || i >= u) throw WirePackException('bad dict idx');
          // Every reference becomes its own string in the result
          chargeBytes(dictBytes[i]);
          return dict[i];
        });
      case C_STR_AFFIX:
        final lp = len();
        final ps = skip(lp);
        final ls = len();
        final ss = skip(ls);
        final mode = u8();
        final pre = Uint8List.sublistView(b, ps, ps + lp);
        final suf = Uint8List.sublistView(b, ss, ss + ls);
        String build(List<int> mid) {
          // Counted before the string is built
          chargeBytes(lp + mid.length + ls);
          final all = Uint8List(lp + mid.length + ls);
          all.setRange(0, lp, pre);
          all.setRange(lp, lp + mid.length, mid);
          all.setRange(lp + mid.length, all.length, suf);
          return decodeUtf8(all, 0, all.length);
        }
        if (mode == 1) {
          return [for (final x in ints(n)) build(ascii.encode(x.toString()))];
        }
        if (cap(n) < n) throw WirePackException('eof');
        return List<String>.generate(n, (_) {
          final l = len();
          final s = skip(l);
          return build(Uint8List.sublistView(b, s, s + l));
        });
      case C_STR_ISO:
        final variant = u8();
        return [
          for (final x in ints(n))
            () {
              final s = formatIso(variant, x);
              chargeBytes(s.length);
              return s;
            }()
        ];
      default:
        return null;
    }
  }
}

/// u64 bit pattern (a negative int) to BigInt
BigInt bigU64(int x) => BigInt.from(x).toUnsigned(64);
