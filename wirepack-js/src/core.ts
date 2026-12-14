// Shared building blocks of WirePack: reading and writing bytes, varints, column encodings (same algorithm and bytes as the Rust implementation)

export type Int = number | bigint;

export class WirePackError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "WirePackError";
  }
}

/** Format revision of WirePack Dynamic (revision 2 added maps, tables whose rows have different keys, and tuple columns; the decoder reads 1 and 2) */
export const VERSION = 2;
export const VERSION_1 = 1;
export const VERSION_S = 0x53;
/** WirePack Schema format revision 2 (always used for encoding) */
export const VERSION_S2 = 0x54;

// value tags
export const T_NULL = 0x00, T_FALSE = 0x01, T_TRUE = 0x02, T_INT = 0x03, T_F32 = 0x04, T_F64 = 0x05,
  T_STR = 0x06, T_STR_REF = 0x07, T_ARR = 0x08, T_OBJ = 0x09, T_TABLE = 0x0a, T_U64 = 0x0b, T_COLARR = 0x0c, T_MAP = 0x0d;
export const FIXSTR = 0x20, FIXOBJ = 0x60, FIXARR = 0x70, SMALL_BASE = 0x80, SMALL_MIN = -16, SMALL_MAX = 111;

// column tags
export const C_GENERIC = 0, C_NULLABLE = 1, C_ALLNULL = 2, C_BOOL = 3, C_INT = 4, C_F32 = 5, C_F64 = 6,
  C_DEC = 7, C_STR_RAW = 8, C_STR_DICT = 9, C_STR_AFFIX = 10, C_STR_ISO = 11, C_TABLE = 12, C_LIST = 13,
  C_SPARSE = 14, C_TUPLE = 15;
export const I_RAW = 0, I_DELTA = 1;

const MAX_SAFE = Number.MAX_SAFE_INTEGER;
const SMALL_INT_LIMIT = 2 ** 50; // at or below this, deltas and zigzag can be computed exactly with plain numbers
const I64_MIN = -(2n ** 63n), I64_MAX = 2n ** 63n - 1n, U64_MAX = 2n ** 64n - 1n;

// ---------- UTF-8 ----------

// ignoreBOM: a U+FEFF at the start of a string is part of the string, not a byte order mark
const textDecoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export function utf8Len(s: string): number {
  let n = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c < 0x80) n += 1;
    else if (c < 0x800) n += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length && (s.charCodeAt(i + 1) & 0xfc00) === 0xdc00) {
      n += 4;
      i++;
    } else n += 3;
  }
  return n;
}

/** Writes a string as UTF-8 to buf[pos..] and returns the number of bytes written (lone surrogates become U+FFFD) */
function writeUtf8(s: string, buf: Uint8Array, pos: number): number {
  const start = pos;
  for (let i = 0; i < s.length; i++) {
    let c = s.charCodeAt(i);
    if (c < 0x80) {
      buf[pos++] = c;
      continue;
    }
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length && (s.charCodeAt(i + 1) & 0xfc00) === 0xdc00) {
      c = 0x10000 + ((c - 0xd800) << 10) + (s.charCodeAt(++i) - 0xdc00);
      buf[pos++] = 0xf0 | (c >> 18);
      buf[pos++] = 0x80 | ((c >> 12) & 0x3f);
      buf[pos++] = 0x80 | ((c >> 6) & 0x3f);
      buf[pos++] = 0x80 | (c & 0x3f);
    } else if (c < 0x800) {
      buf[pos++] = 0xc0 | (c >> 6);
      buf[pos++] = 0x80 | (c & 0x3f);
    } else {
      if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      buf[pos++] = 0xe0 | (c >> 12);
      buf[pos++] = 0x80 | ((c >> 6) & 0x3f);
      buf[pos++] = 0x80 | (c & 0x3f);
    }
  }
  return pos - start;
}

const UTF8_ENC = new TextEncoder();

/**
 * Converts several strings to UTF-8 at once (joins them, converts once and slices each range; faster than one allocation per string).
 * If a string ends with a high surrogate, it would pair with the next string when joined, so strings are then converted one by one
 */
export function utf8All(ss: string[]): Uint8Array[] {
  const n = ss.length;
  const lens = new Array<number>(n);
  let total = 0;
  for (let i = 0; i < n; i++) {
    const x = ss[i];
    const last = x.length ? x.charCodeAt(x.length - 1) : 0;
    if (last >= 0xd800 && last <= 0xdbff) return ss.map(utf8Bytes);
    total += lens[i] = utf8Len(x);
  }
  const big = new Uint8Array(total);
  const r = UTF8_ENC.encodeInto(ss.join(""), big);
  if (r.written !== total) return ss.map(utf8Bytes);
  const out = new Array<Uint8Array>(n);
  let p = 0;
  for (let i = 0; i < n; i++) {
    out[i] = big.subarray(p, p + lens[i]);
    p += lens[i];
  }
  return out;
}

export function utf8Bytes(s: string): Uint8Array {
  const b = new Uint8Array(utf8Len(s));
  writeUtf8(s, b, 0);
  return b;
}

/** Decodes short strings by hand and long ones with TextDecoder (both reject invalid UTF-8) */
export function decodeUtf8(b: Uint8Array, start: number, end: number): string {
  if (end - start > 64) return textDecoder.decode(b.subarray(start, end));
  // ASCII-only strings are built with one call (concatenating one character at a time creates many temporary strings)
  for (let i = start; i < end; i++) if (b[i] >= 0x80) return textDecoder.decode(b.subarray(start, end));
  return String.fromCharCode.apply(null, b.subarray(start, end) as unknown as number[]);
}

// ---------- integer utilities ----------

export function zz(x: number): number {
  return x >= 0 ? x * 2 : -x * 2 - 1;
}
export function zzBig(x: bigint): bigint {
  x = BigInt.asIntN(64, x);
  return BigInt.asUintN(64, (x << 1n) ^ (x >> 63n));
}
export function unzz(u: Int): Int {
  if (typeof u === "number") return u % 2 === 0 ? u / 2 : -(u + 1) / 2;
  const v = BigInt.asIntN(64, (u >> 1n) ^ -(u & 1n));
  return toIntOut(v);
}
/** Turns a bigint into a number when it is exactly representable */
export function toIntOut(v: bigint): Int {
  return v >= -BigInt(MAX_SAFE) && v <= BigInt(MAX_SAFE) ? Number(v) : v;
}

const POW7 = [1, 2 ** 7, 2 ** 14, 2 ** 21, 2 ** 28, 2 ** 35, 2 ** 42, 2 ** 49, 2 ** 56];
export function varintLen(x: number): number {
  let n = 1;
  while (n < 9 && x >= POW7[n]) n++;
  return n;
}
function varintLenBig(x: bigint): number {
  let n = 1;
  while (x >= 128n) {
    x >>= 7n;
    n++;
  }
  return n;
}

/** Whether an integer column can safely stay as numbers */
function smallInts(xs: Int[]): boolean {
  for (const x of xs) if (typeof x !== "number" || x > SMALL_INT_LIMIT || x < -SMALL_INT_LIMIT) return false;
  return true;
}

/** Encoding of an integer column (plain / delta) and its byte size (same as ints_plan in Rust) */
export function intsPlan(xs: Int[]): [number, number] {
  let raw = 0, delta = 0;
  if (smallInts(xs)) {
    let prev = 0;
    for (const x of xs as number[]) {
      raw += varintLen(zz(x));
      delta += varintLen(zz(x - prev));
      prev = x;
    }
  } else {
    let prev = 0n;
    for (const x0 of xs) {
      const x = BigInt.asIntN(64, BigInt(x0));
      raw += varintLenBig(zzBig(x));
      delta += varintLenBig(zzBig(x - prev));
      prev = x;
    }
  }
  return delta < raw ? [I_DELTA, delta + 1] : [I_RAW, raw + 1];
}

// ---------- ISO 8601 timestamps ----------

function daysFromCivil(y: number, m: number, d: number): number {
  y = m <= 2 ? y - 1 : y;
  const era = Math.trunc((y >= 0 ? y : y - 399) / 400);
  const yoe = y - era * 400;
  const mp = (m + 9) % 12;
  const doy = Math.floor((153 * mp + 2) / 5) + d - 1;
  const doe = yoe * 365 + Math.floor(yoe / 4) - Math.floor(yoe / 100) + doy;
  return era * 146097 + doe - 719468;
}
function civilFromDays(z: number): [number, number, number] {
  z += 719468;
  const era = Math.trunc((z >= 0 ? z : z - 146096) / 146097);
  const doe = z - era * 146097;
  const yoe = Math.floor((doe - Math.floor(doe / 1460) + Math.floor(doe / 36524) - Math.floor(doe / 146096)) / 365);
  const y = yoe + era * 400;
  const doy = doe - (365 * yoe + Math.floor(yoe / 4) - Math.floor(yoe / 100));
  const mp = Math.floor((5 * doy + 2) / 153);
  const d = doy - Math.floor((153 * mp + 2) / 5) + 1;
  const m = mp < 10 ? mp + 3 : mp - 9;
  return [m <= 2 ? y + 1 : y, m, d];
}
function digits(s: string, a: number, b: number): number {
  let v = 0;
  for (let i = a; i < b; i++) {
    const c = s.charCodeAt(i) - 48;
    if (c < 0 || c > 9) return -1;
    v = v * 10 + c;
  }
  return v;
}
/** "YYYY-MM-DDTHH:MM:SSZ" (0, seconds) / "YYYY-MM-DDTHH:MM:SS.mmmZ" (1, milliseconds) */
export function parseIso(s: string): [number, number] | null {
  const len = s.length;
  if (len !== 20 && len !== 24) return null;
  const variant = len === 20 ? 0 : 1;
  if (s[4] !== "-" || s[7] !== "-" || s[10] !== "T" || s[13] !== ":" || s[16] !== ":" || s[len - 1] !== "Z") return null;
  const y = digits(s, 0, 4), mo = digits(s, 5, 7), d = digits(s, 8, 10);
  const h = digits(s, 11, 13), mi = digits(s, 14, 16), se = digits(s, 17, 19);
  if (y < 0 || mo < 1 || mo > 12 || d < 1 || d > 31 || h < 0 || h > 23 || mi < 0 || mi > 59 || se < 0 || se > 59) return null;
  const leap = (y % 4 === 0 && y % 100 !== 0) || y % 400 === 0;
  const mdays = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][mo - 1];
  if (d > mdays) return null;
  const secs = daysFromCivil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se;
  if (variant === 1) {
    if (s[19] !== ".") return null;
    const ms = digits(s, 20, 23);
    if (ms < 0) return null;
    return [1, secs * 1000 + ms];
  }
  return [0, secs];
}
const p2 = (x: number) => (x < 10 ? "0" : "") + x;
export function formatIso(variant: number, v: number): string {
  let secs = v, ms = 0;
  if (variant === 1) {
    secs = Math.floor(v / 1000);
    ms = v - secs * 1000;
  }
  const days = Math.floor(secs / 86400);
  const rem = secs - days * 86400;
  const [y, m, d] = civilFromDays(days);
  const base = `${String(y).padStart(4, "0")}-${p2(m)}-${p2(d)}T${p2(Math.floor(rem / 3600))}:${p2(Math.floor((rem % 3600) / 60))}:${p2(rem % 60)}`;
  return variant === 1 ? `${base}.${String(ms).padStart(3, "0")}Z` : base + "Z";
}

/** Returns the value of a decimal integer without leading zeros ("0" is allowed) */
function canonicalInt(b: Uint8Array, a: number, e: number): Int | null {
  const len = e - a;
  if (len <= 0 || len > 18 || (len > 1 && b[a] === 48)) return null;
  let v = 0;
  for (let i = a; i < e; i++) {
    const c = b[i] - 48;
    if (c < 0 || c > 9) return null;
    v = v * 10 + c;
  }
  if (len >= 16) {
    let big = 0n;
    for (let i = a; i < e; i++) big = big * 10n + BigInt(b[i] - 48);
    return toIntOut(big);
  }
  return v;
}

function canonicalIntStr(s: string, a: number, e: number): Int | null {
  const len = e - a;
  if (len <= 0 || len > 18 || (len > 1 && s.charCodeAt(a) === 48)) return null;
  let v = 0;
  for (let i = a; i < e; i++) {
    const c = s.charCodeAt(i) - 48;
    if (c < 0 || c > 9) return null;
    v = v * 10 + c;
  }
  return len >= 16 ? toIntOut(BigInt(s.slice(a, e))) : v;
}

const NON_ASCII = /[^\x00-\x7f]/;
const ASCII_ENC = new TextEncoder();
const POOL_SIZE = 64 * 1024, POOL_MAX = 4 * 1024;
let pool = new Uint8Array(POOL_SIZE);
let poolOff = 0;

// ---------- writing ----------

export class Writer {
  buf: Uint8Array;
  len = 0;
  private dv: DataView;
  constructor(cap = 1024) {
    this.buf = new Uint8Array(cap);
    this.dv = new DataView(this.buf.buffer);
  }
  /** Empties the writer for reuse (without reallocating) */
  reset() {
    this.len = 0;
  }
  ensure(n: number) {
    if (this.len + n <= this.buf.length) return;
    let cap = this.buf.length * 2;
    while (cap < this.len + n) cap *= 2;
    const nb = new Uint8Array(cap);
    nb.set(this.buf.subarray(0, this.len));
    this.buf = nb;
    this.dv = new DataView(nb.buffer);
  }
  u8(x: number) {
    if (this.len >= this.buf.length) this.ensure(1);
    this.buf[this.len++] = x;
  }
  bytes(b: Uint8Array) {
    this.bytesRange(b, 0, b.length);
  }
  /** Writes b[a..e]. Short ranges are copied byte by byte (faster than creating a subarray) */
  bytesRange(b: Uint8Array, a: number, e: number) {
    const n = e - a;
    this.ensure(n);
    if (n < 48) {
      const buf = this.buf;
      let p = this.len;
      for (let i = a; i < e; i++) buf[p++] = b[i];
    } else this.buf.set(a === 0 && e === b.length ? b : b.subarray(a, e), this.len);
    this.len += n;
  }
  varint(x: number) {
    if (x < 128) return this.u8(x);
    this.ensure(10);
    while (x >= 128) {
      this.buf[this.len++] = (x % 128) | 128;
      x = Math.floor(x / 128);
    }
    this.buf[this.len++] = x;
  }
  varintBig(x: bigint) {
    this.ensure(10);
    while (x >= 128n) {
      this.buf[this.len++] = Number(x & 127n) | 128;
      x >>= 7n;
    }
    this.buf[this.len++] = Number(x);
  }
  /** zigzag + varint (fast with numbers up to 2^50, exact with bigint beyond) */
  zint(x: Int) {
    if (typeof x === "number" && x <= SMALL_INT_LIMIT && x >= -SMALL_INT_LIMIT) this.varint(zz(x));
    else this.varintBig(zzBig(BigInt(x)));
  }
  f32(x: number) {
    this.ensure(4);
    this.dv.setFloat32(this.len, x, true);
    this.len += 4;
  }
  f64(x: number) {
    this.ensure(8);
    this.dv.setFloat64(this.len, x, true);
    this.len += 8;
  }
  /** Length (varint) + UTF-8 */
  str(s: string) {
    const n = s.length < 64 ? utf8Len(s) : -1;
    if (n >= 0) {
      this.varint(n);
      this.ensure(n);
      writeUtf8(s, this.buf, this.len);
      this.len += n;
    } else {
      const b = utf8Bytes(s);
      this.varint(b.length);
      this.bytes(b);
    }
  }
  finish(): Uint8Array {
    const n = this.len;
    // Small results are sliced from a shared pool (like Node.js Buffer; one allocation per message is expensive)
    if (n <= POOL_MAX) {
      if (poolOff + n > POOL_SIZE) {
        pool = new Uint8Array(POOL_SIZE);
        poolOff = 0;
      }
      const out = pool.subarray(poolOff, poolOff + n);
      out.set(this.buf.subarray(0, n));
      poolOff = (poolOff + n + 7) & ~7;
      return out;
    }
    return this.buf.slice(0, n);
  }
  /** Puts the byte length of what is written next in front of it (for WirePack Schema fields) */
  withLength(f: () => void) {
    const start = this.len;
    this.u8(0);
    f();
    const len = this.len - start - 1;
    if (len < 128) {
      this.buf[start] = len;
      return;
    }
    const k = varintLen(len);
    this.ensure(k - 1);
    this.buf.copyWithin(start + k, start + 1, this.len);
    let x = len, p = start;
    while (x >= 128) {
      this.buf[p++] = (x % 128) | 128;
      x = Math.floor(x / 128);
    }
    this.buf[p] = x;
    this.len += k - 1;
  }

  // ---------- column encodings (same as Enc in Rust) ----------

  bitmap(bits: boolean[]) {
    const n = bits.length;
    this.ensure((n + 7) >> 3);
    let cur = 0;
    for (let i = 0; i < n; i++) {
      if (bits[i]) cur |= 1 << (i & 7);
      if ((i & 7) === 7) {
        this.buf[this.len++] = cur;
        cur = 0;
      }
    }
    if (n & 7) this.buf[this.len++] = cur;
  }

  /** Integer column (encoding byte + values) */
  ints(xs: Int[]) {
    const [mode] = intsPlan(xs);
    this.u8(mode);
    if (smallInts(xs)) {
      let prev = 0;
      for (const x of xs as number[]) {
        this.varint(zz(mode === I_DELTA ? x - prev : x));
        prev = x;
      }
    } else {
      let prev = 0n;
      for (const x0 of xs) {
        const x = BigInt.asIntN(64, BigInt(x0));
        this.varintBig(zzBig(mode === I_DELTA ? x - prev : x));
        prev = x;
      }
    }
  }

  floats(fs: number[]) {
    // Find, in one pass, the smallest number of digits that makes each value an integer, and start from the maximum (same result as trying from 0)
    const exact = (f: number, k: number) => {
      const s = 10 ** k;
      const a = Math.round(Math.abs(f * s));
      const m = f * s < 0 ? -a : a;
      return Math.abs(m) <= 9e15 && Object.is((m + 0) / s, f);
    };
    let kmax = 0;
    for (const f of fs) {
      while (kmax <= 6 && !exact(f, kmax)) kmax++;
      if (kmax > 6) break;
    }
    outer: for (let k = kmax; k <= 6; k++) {
      const s = 10 ** k;
      const ms: number[] = new Array(fs.length);
      for (let i = 0; i < fs.length; i++) {
        const f = fs[i];
        const a = Math.round(Math.abs(f * s));
        const m = f * s < 0 ? -a : a; // Rust's round (0.5 rounds away from zero)
        if (Math.abs(m) > 9e15 || !Object.is((m + 0) / s, f)) continue outer;
        ms[i] = m + 0;
      }
      this.u8(C_DEC);
      this.u8(k);
      this.ints(ms);
      return;
    }
    if (fs.every((f) => Object.is(Math.fround(f), f))) {
      this.u8(C_F32);
      for (const f of fs) this.f32(f);
    } else {
      this.u8(C_F64);
      for (const f of fs) this.f64(f);
    }
  }

  strColumn(ss: string[]) {
    // 1) ISO 8601 timestamps
    const first = parseIso(ss[0]);
    if (first) {
      const xs: number[] = [];
      let ok = true;
      for (const s of ss) {
        const r = parseIso(s);
        if (!r || r[0] !== first[0]) {
          ok = false;
          break;
        }
        xs.push(r[1]);
      }
      if (ok) {
        this.u8(C_STR_ISO);
        this.u8(first[0]);
        this.ints(xs);
        return;
      }
    }
    // Columns of only ASCII (letters, digits, ...) are processed as strings without converting to UTF-8 (the bytes are the same)
    let ascii = true;
    for (const x of ss) if (NON_ASCII.test(x)) {
      ascii = false;
      break;
    }
    if (ascii) return this.strColumnAscii(ss);
    this.strColumnBytes(ss, utf8All(ss));
  }

  private ascii(s: string, a: number, b: number) {
    this.ensure(b - a);
    if (b - a > 64) {
      // Long strings are written at once with the built-in UTF-8 conversion (ASCII, so bytes = characters)
      ASCII_ENC.encodeInto(a === 0 && b === s.length ? s : s.slice(a, b), this.buf.subarray(this.len, this.len + (b - a)));
      this.len += b - a;
      return;
    }
    const buf = this.buf;
    let p = this.len;
    for (let i = a; i < b; i++) buf[p++] = s.charCodeAt(i);
    this.len = p;
  }

  private strColumnAscii(ss: string[]) {
    const n = ss.length;
    let raw = 0;
    for (const s of ss) raw += varintLen(s.length) + s.length;
    const dict = new Map<string, number>();
    const order: number[] = [];
    const idx: number[] = new Array(n);
    for (let i = 0; i < n; i++) {
      let id = dict.get(ss[i]);
      if (id === undefined) {
        id = order.length;
        dict.set(ss[i], id);
        order.push(i);
      }
      idx[i] = id;
    }
    let dictCost = varintLen(order.length);
    for (const i of order) dictCost += varintLen(ss[i].length) + ss[i].length;
    for (const i of idx) dictCost += varintLen(i);
    let affix: { lcp: number; lcs: number; ints: Int[] | null; cost: number } | null = null;
    if (n >= 2) {
      const f = ss[0];
      // Common parts are first checked at once with the built-in startsWith / endsWith (enough for most rows)
      // The common prefix of all strings equals the common prefix of the smallest and the largest string in sort order (fast built-in comparison)
      let minlen = f.length, lo = f, hi = f;
      for (let j = 1; j < n; j++) {
        const b = ss[j];
        if (b.length < minlen) minlen = b.length;
        if (b < lo) lo = b;
        else if (b > hi) hi = b;
      }
      let lcp = 0;
      const plim = Math.min(lo.length, hi.length);
      while (lcp < plim && lo.charCodeAt(lcp) === hi.charCodeAt(lcp)) lcp++;
      let lcs = minlen - lcp;
      let suf = f.slice(f.length - lcs);
      for (let j = 1; j < n; j++) {
        const b = ss[j];
        if (lcs === 0 || b.endsWith(suf)) continue;
        let c = 0;
        const lim = Math.min(lcs, b.length);
        while (c < lim && b.charCodeAt(b.length - 1 - c) === f.charCodeAt(f.length - 1 - c)) c++;
        lcs = c;
        suf = f.slice(f.length - lcs);
      }
      const isDigit = (x: number) => x >= 48 && x <= 57;
      let tp = lcp;
      while (tp > 0 && isDigit(f.charCodeAt(tp - 1))) tp--;
      let ts = lcs;
      while (ts > 0 && isDigit(f.charCodeAt(f.length - ts))) ts--;
      const cands: [number, number][] = [[lcp, lcs]];
      if (tp !== lcp || ts !== lcs) cands.push([tp, ts]);
      for (const [p, q] of cands) {
        if (p + q === 0) continue;
        let ints: Int[] | null = [];
        let midCost = 0;
        for (const b of ss) {
          const v = ints ? canonicalIntStr(b, p, b.length - q) : null;
          if (v === null) ints = null;
          else ints!.push(v);
          const ml = b.length - p - q;
          midCost += varintLen(ml) + ml;
        }
        const head = varintLen(p) + p + varintLen(q) + q + 1;
        const cost = head + (ints ? intsPlan(ints)[1] : midCost);
        if (!affix || cost < affix.cost) affix = { lcp: p, lcs: q, ints, cost };
      }
    }
    const affixCost = affix ? affix.cost : Infinity;
    if (affix && affixCost < raw && affixCost < dictCost) {
      const f = ss[0];
      this.u8(C_STR_AFFIX);
      this.varint(affix.lcp);
      this.ascii(f, 0, affix.lcp);
      this.varint(affix.lcs);
      this.ascii(f, f.length - affix.lcs, f.length);
      if (affix.ints) {
        this.u8(1);
        this.ints(affix.ints);
      } else {
        this.u8(0);
        for (const b of ss) {
          this.varint(b.length - affix.lcp - affix.lcs);
          this.ascii(b, affix.lcp, b.length - affix.lcs);
        }
      }
    } else if (dictCost < raw) {
      this.u8(C_STR_DICT);
      this.varint(order.length);
      for (const i of order) {
        this.varint(ss[i].length);
        this.ascii(ss[i], 0, ss[i].length);
      }
      for (const i of idx) this.varint(i);
    } else {
      this.u8(C_STR_RAW);
      for (const b of ss) {
        this.varint(b.length);
        this.ascii(b, 0, b.length);
      }
    }
  }

  private strColumnBytes(ss: string[], bs: Uint8Array[]) {
    // 2) plain
    let raw = 0;
    for (const b of bs) raw += varintLen(b.length) + b.length;
    // 3) dictionary
    const dict = new Map<string, number>();
    const order: number[] = [];
    const idx: number[] = new Array(ss.length);
    for (let i = 0; i < ss.length; i++) {
      let id = dict.get(ss[i]);
      if (id === undefined) {
        id = order.length;
        dict.set(ss[i], id);
        order.push(i);
      }
      idx[i] = id;
    }
    let dictCost = varintLen(order.length);
    for (const i of order) dictCost += varintLen(bs[i].length) + bs[i].length;
    for (const i of idx) dictCost += varintLen(i);
    // 4) shared prefix and suffix (also tries a version that does not cut inside a number)
    let affix: { lcp: number; lcs: number; ints: Int[] | null; cost: number } | null = null;
    if (bs.length >= 2) {
      const f = bs[0];
      let lcp = f.length, minlen = f.length;
      for (let j = 1; j < bs.length; j++) {
        const b = bs[j];
        let c = 0;
        const lim = Math.min(lcp, b.length);
        while (c < lim && b[c] === f[c]) c++;
        lcp = c;
        if (b.length < minlen) minlen = b.length;
      }
      let lcs = minlen - lcp;
      for (let j = 1; j < bs.length; j++) {
        const b = bs[j];
        let c = 0;
        const lim = Math.min(lcs, b.length);
        while (c < lim && b[b.length - 1 - c] === f[f.length - 1 - c]) c++;
        lcs = c;
      }
      const isDigit = (x: number) => x >= 48 && x <= 57;
      let tp = lcp;
      while (tp > 0 && isDigit(f[tp - 1])) tp--;
      let ts = lcs;
      while (ts > 0 && isDigit(f[f.length - ts])) ts--;
      const cands: [number, number][] = [[lcp, lcs]];
      if (tp !== lcp || ts !== lcs) cands.push([tp, ts]);
      for (const [p, q] of cands) {
        if (p + q === 0) continue;
        let ints: Int[] | null = [];
        let midCost = 0;
        for (const b of bs) {
          const v = ints ? canonicalInt(b, p, b.length - q) : null;
          if (v === null) ints = null;
          else ints!.push(v);
          const ml = b.length - p - q;
          midCost += varintLen(ml) + ml;
        }
        const head = varintLen(p) + p + varintLen(q) + q + 1;
        const cost = head + (ints ? intsPlan(ints)[1] : midCost);
        if (!affix || cost < affix.cost) affix = { lcp: p, lcs: q, ints, cost };
      }
    }
    const affixCost = affix ? affix.cost : Infinity;
    if (affix && affixCost < raw && affixCost < dictCost) {
      const f = bs[0];
      this.u8(C_STR_AFFIX);
      this.varint(affix.lcp);
      this.bytes(f.subarray(0, affix.lcp));
      this.varint(affix.lcs);
      this.bytes(f.subarray(f.length - affix.lcs));
      if (affix.ints) {
        this.u8(1);
        this.ints(affix.ints);
      } else {
        this.u8(0);
        for (const b of bs) {
          this.varint(b.length - affix.lcp - affix.lcs);
          this.bytesRange(b, affix.lcp, b.length - affix.lcs);
        }
      }
    } else if (dictCost < raw) {
      this.u8(C_STR_DICT);
      this.varint(order.length);
      for (const i of order) {
        this.varint(bs[i].length);
        this.bytes(bs[i]);
      }
      for (const i of idx) this.varint(i);
    } else {
      this.u8(C_STR_RAW);
      for (const b of bs) {
        this.varint(b.length);
        this.bytes(b);
      }
    }
  }
}

// ---------- decode limits ----------

/**
 * Limits that protect a decoder from hostile input. WirePack can describe many values in very few
 * bytes, so the input size alone cannot bound the work: each decode call has a budget of values it
 * may produce and a maximum nesting depth. Going over either throws a WirePackError.
 */
export interface DecodeLimits {
  /** Maximum nesting of arrays, objects, columns and schema messages (default 128) */
  maxDepth?: number;
  /** Maximum number of values one decode call may produce (default 10,000,000) */
  maxElements?: number;
  /**
   * Maximum total UTF-8 bytes of the strings and keys one decode call may decode from the input (default
   * 64 MiB). A string referenced from a dictionary, rebuilt from a prefix and suffix, or a key repeated on
   * every row of a table counts each time it appears in the result. Strings supplied by defaults for
   * missing schema fields and schema field names are not counted: they come from the application.
   */
  maxBytes?: number;
}
export const DEFAULT_LIMITS: Required<DecodeLimits> = Object.freeze({ maxDepth: 128, maxElements: 10_000_000, maxBytes: 64 * 1024 * 1024 });

// One decode call = one session; readers created for nested schema fields share it
let ctxActive = false, ctxDepth = 0, ctxMaxDepth = DEFAULT_LIMITS.maxDepth;
let ctxBudget = DEFAULT_LIMITS.maxElements, ctxMaxElements = DEFAULT_LIMITS.maxElements;
let ctxBytes = DEFAULT_LIMITS.maxBytes, ctxMaxBytes = DEFAULT_LIMITS.maxBytes;

/** Runs f as one decode call with the given limits (a call already running is joined instead) */
export function withLimits<T>(limits: DecodeLimits | undefined, f: () => T): T {
  if (ctxActive) return f();
  ctxActive = true;
  ctxDepth = 0;
  ctxMaxDepth = limits?.maxDepth ?? DEFAULT_LIMITS.maxDepth;
  ctxMaxElements = ctxBudget = limits?.maxElements ?? DEFAULT_LIMITS.maxElements;
  ctxMaxBytes = ctxBytes = limits?.maxBytes ?? DEFAULT_LIMITS.maxBytes;
  try {
    return f();
  } finally {
    ctxActive = false;
    ctxDepth = 0;
    ctxMaxDepth = DEFAULT_LIMITS.maxDepth;
    ctxMaxElements = ctxBudget = DEFAULT_LIMITS.maxElements;
    ctxMaxBytes = ctxBytes = DEFAULT_LIMITS.maxBytes;
  }
}
/** Counts n values against the budget of the running decode call */
export function charge(n: number): void {
  if (!ctxActive) {
    if (n > ctxMaxElements) throw new WirePackError("too many elements");
    return;
  }
  if (n > ctxBudget) throw new WirePackError("too many elements");
  ctxBudget -= n;
}
/** Counts n bytes of strings or keys against the byte budget of the running decode call */
export function chargeBytes(n: number): void {
  if (!ctxActive) {
    if (n > ctxMaxBytes) throw new WirePackError("too many string bytes");
    return;
  }
  if (n > ctxBytes) throw new WirePackError("too many string bytes");
  ctxBytes -= n;
}
/** Starts one level of nesting (end it with leave()) */
export function enter(): void {
  if (ctxDepth >= ctxMaxDepth) throw new WirePackError("nesting too deep");
  ctxDepth++;
}
export function leave(): void {
  ctxDepth--;
}

// ---------- reading ----------

export class Reader {
  b: Uint8Array;
  p = 0;
  /** Whether a WirePack Schema message of format revision 2 is being read */
  v2 = false;
  private dv: DataView;
  constructor(b: Uint8Array) {
    this.b = b;
    this.dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  }
  get remaining() {
    return this.b.length - this.p;
  }
  u8(): number {
    if (this.p >= this.b.length) throw new WirePackError("eof");
    return this.b[this.p++];
  }
  varint(): Int {
    const b = this.b;
    let x = 0, mul = 1;
    const start = this.p;
    for (let i = 0; i < 7; i++) {
      if (this.p >= b.length) throw new WirePackError("eof");
      const c = b[this.p++];
      x += (c & 127) * mul;
      if (c < 128) return x;
      mul *= 128;
    }
    // Values longer than 7 bytes are read again as bigint
    this.p = start;
    let big = 0n, shift = 0n;
    for (let i = 0; i < 10; i++) {
      if (this.p >= b.length) throw new WirePackError("eof");
      const c = b[this.p++];
      // The 10th byte holds only bit 63: anything else does not fit in 64 bits
      if (i === 9 && c > 1) throw new WirePackError("varint overflow");
      big |= BigInt(c & 127) << shift;
      if (c < 128) {
        if (big > U64_MAX) throw new WirePackError("varint overflow");
        return big <= BigInt(MAX_SAFE) ? Number(big) : big;
      }
      shift += 7n;
    }
    throw new WirePackError("varint overflow");
  }
  /** Reads a length of something that takes at least one byte per unit (a byte string, dictionary entries): it cannot exceed the rest of the input */
  len(): number {
    const n = this.varint();
    if (typeof n !== "number" || n > this.b.length - this.p) throw new WirePackError("length too large");
    return n;
  }
  /** Reads a number of values (rows, elements). Values can take less than a byte each, so this is checked against the decode budget */
  count(): number {
    const n = this.varint();
    if (typeof n !== "number") throw new WirePackError("too many elements");
    charge(n);
    return n;
  }
  bytes(n: number): Uint8Array {
    if (this.p + n > this.b.length) throw new WirePackError("eof");
    const s = this.b.subarray(this.p, this.p + n);
    this.p += n;
    return s;
  }
  str(n: number): string {
    if (this.p + n > this.b.length) throw new WirePackError("eof");
    const s = decodeUtf8(this.b, this.p, this.p + n);
    this.p += n;
    return s;
  }
  f32(): number {
    if (this.p + 4 > this.b.length) throw new WirePackError("eof");
    const v = this.dv.getFloat32(this.p, true);
    this.p += 4;
    return v;
  }
  f64(): number {
    if (this.p + 8 > this.b.length) throw new WirePackError("eof");
    const v = this.dv.getFloat64(this.p, true);
    this.p += 8;
    return v;
  }
  zint(): Int {
    return unzz(this.varint());
  }

  bits(n: number): boolean[] {
    const bytes = this.bytes((n + 7) >> 3);
    const out: boolean[] = new Array(n);
    for (let i = 0; i < n; i++) out[i] = ((bytes[i >> 3] >> (i & 7)) & 1) === 1;
    return out;
  }

  ints(n: number): Int[] {
    const mode = this.u8();
    const out: Int[] = new Array(n);
    let prev: Int = 0;
    for (let i = 0; i < n; i++) {
      const v = unzz(this.varint());
      let x: Int;
      if (mode === I_DELTA) {
        if (typeof v === "number" && typeof prev === "number") {
          x = prev + v;
          if (!Number.isSafeInteger(x)) x = toIntOut(BigInt.asIntN(64, BigInt(prev) + BigInt(v)));
        } else x = toIntOut(BigInt.asIntN(64, BigInt(prev) + BigInt(v)));
      } else x = v;
      out[i] = x;
      prev = x;
    }
    return out;
  }

  /** Reads a typed column (numbers, strings, ...). Tables, lists and generic columns are read with the given readValue */
  column(n: number, readValue?: (r: Reader) => unknown, readTable?: (r: Reader, n: number) => unknown[]): unknown[] {
    charge(n);
    return this.columnUncounted(n, readValue, readTable);
  }
  /** Reads a column without counting its n values (WirePack Schema counts message rows instead; string bytes still count) */
  columnUncounted(n: number, readValue?: (r: Reader) => unknown, readTable?: (r: Reader, n: number) => unknown[]): unknown[] {
    const t = this.u8();
    // Only columns that contain other columns or values nest
    if (t !== C_GENERIC && t !== C_NULLABLE && t !== C_TABLE && t !== C_LIST && t !== C_TUPLE) {
      return this.columnBody(t, n, readValue, readTable);
    }
    enter();
    const v = this.columnBody(t, n, readValue, readTable);
    leave();
    return v;
  }
  private columnBody(t: number, n: number, readValue?: (r: Reader) => unknown, readTable?: (r: Reader, n: number) => unknown[]): unknown[] {
    switch (t) {
      case C_ALLNULL:
        return new Array(n).fill(null);
      case C_NULLABLE: {
        const present = this.bits(n);
        let cnt = 0;
        for (const p of present) if (p) cnt++;
        const inner = this.column(cnt, readValue, readTable);
        let j = 0;
        return present.map((p) => (p ? inner[j++] : null));
      }
      case C_BOOL:
        return this.bits(n);
      case C_INT:
        return this.ints(n);
      case C_DEC: {
        const k = this.u8();
        if (k > 18) throw new WirePackError("bad decimal scale");
        const s = 10 ** k;
        return this.ints(n).map((m) => Number(m) / s);
      }
      case C_F32: {
        const out = new Array(n);
        for (let i = 0; i < n; i++) out[i] = this.f32();
        return out;
      }
      case C_F64: {
        const out = new Array(n);
        for (let i = 0; i < n; i++) out[i] = this.f64();
        return out;
      }
      case C_STR_RAW: {
        const out = new Array(n);
        for (let i = 0; i < n; i++) {
          const l = this.len();
          chargeBytes(l);
          out[i] = this.str(l);
        }
        return out;
      }
      case C_STR_DICT: {
        const u = this.len();
        const dict: string[] = new Array(u);
        const dictBytes: number[] = new Array(u);
        for (let i = 0; i < u; i++) {
          const l = this.len();
          dictBytes[i] = l;
          dict[i] = this.str(l);
        }
        const out = new Array(n);
        for (let i = 0; i < n; i++) {
          const j = this.varint();
          if (typeof j !== "number" || j >= u) throw new WirePackError("bad dict idx");
          // Every reference becomes its own string in the result
          chargeBytes(dictBytes[j]);
          out[i] = dict[j];
        }
        return out;
      }
      case C_STR_AFFIX: {
        const pre = this.bytes(this.len());
        const suf = this.bytes(this.len());
        // Prefixes and suffixes may be cut inside a character. If they decode on their own, join them as strings
        let preS = "", sufS = "", whole = true;
        try {
          preS = decodeUtf8(pre, 0, pre.length);
          sufS = decodeUtf8(suf, 0, suf.length);
        } catch {
          whole = false;
        }
        const mode = this.u8();
        const out = new Array(n);
        const join = (mid: Uint8Array): string => {
          const all = new Uint8Array(pre.length + mid.length + suf.length);
          all.set(pre, 0);
          all.set(mid, pre.length);
          all.set(suf, pre.length + mid.length);
          return decodeUtf8(all, 0, all.length);
        };
        // Each string is counted before it is built
        if (mode === 1) {
          const xs = this.ints(n);
          for (let i = 0; i < n; i++) {
            const m = String(xs[i]);
            chargeBytes(pre.length + m.length + suf.length);
            out[i] = whole ? preS + m + sufS : join(utf8Bytes(m));
          }
        } else {
          for (let i = 0; i < n; i++) {
            const mid = this.bytes(this.len());
            chargeBytes(pre.length + mid.length + suf.length);
            out[i] = whole ? preS + decodeUtf8(mid, 0, mid.length) + sufS : join(mid);
          }
        }
        return out;
      }
      case C_STR_ISO: {
        const variant = this.u8();
        return this.ints(n).map((x) => {
          const s = formatIso(variant, Number(x));
          chargeBytes(s.length);
          return s;
        });
      }
      case C_TABLE:
        if (!readTable) throw new WirePackError("unexpected table column");
        return readTable(this, n);
      case C_TUPLE: {
        const l = this.len();
        if (l > 64) throw new WirePackError("tuple too long");
        const cols: unknown[][] = [];
        for (let j = 0; j < l; j++) cols.push(this.column(n, readValue, readTable));
        const out = new Array(n);
        for (let i = 0; i < n; i++) {
          const row = new Array(l);
          for (let j = 0; j < l; j++) row[j] = cols[j][i];
          out[i] = row;
        }
        return out;
      }
      case C_LIST: {
        const lens = this.ints(n);
        let total = 0;
        for (const l of lens) {
          if (typeof l !== "number" || l < 0) throw new WirePackError("bad list length");
          total += l;
        }
        const flat = this.column(total, readValue, readTable);
        const out = new Array(n);
        let k = 0;
        for (let i = 0; i < n; i++) {
          const l = lens[i] as number;
          out[i] = flat.slice(k, k + l);
          k += l;
        }
        return out;
      }
      case C_GENERIC: {
        if (!readValue) throw new WirePackError("unexpected generic column");
        const out = new Array(n);
        for (let i = 0; i < n; i++) out[i] = readValue(this);
        return out;
      }
      default:
        throw new WirePackError(`bad column tag ${t}`);
    }
  }
}

export { I64_MIN, I64_MAX, U64_MAX };
