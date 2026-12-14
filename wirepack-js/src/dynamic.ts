// WirePack Dynamic (no schema): JavaScript values <-> WirePack. Produces the same bytes as the Rust implementation.

import {
  C_ALLNULL, DecodeLimits, charge, chargeBytes, enter, leave, withLimits, C_BOOL, C_GENERIC, C_INT, C_LIST, C_NULLABLE, C_TABLE, WirePackError, FIXARR, FIXOBJ, FIXSTR,
  I64_MAX, I64_MIN, Int, Reader, SMALL_BASE, SMALL_MAX, SMALL_MIN, T_ARR, T_F32, T_F64, T_FALSE, T_INT, T_NULL,
  T_OBJ, T_STR, T_STR_REF, T_TABLE, T_TRUE, T_U64, T_COLARR, U64_MAX, utf8Len, VERSION, Writer, toIntOut, utf8Bytes,
  T_MAP, C_SPARSE, C_TUPLE, VERSION_1,
} from "./core.js";

const enum K {
  Null,
  Bool,
  Int,
  U64,
  F64,
  Str,
  Arr,
  Obj,
}

/** Calls toJSON like JSON.stringify and turns undefined into null */
function prep(v: unknown): unknown {
  // -0 becomes 0 (JSON.stringify also writes "0"; the Rust implementation reads the JSON -0 as 0)
  if (v === 0) return 0;
  if (v === undefined || typeof v === "function" || typeof v === "symbol") return null;
  if (v !== null && typeof v === "object" && typeof (v as { toJSON?: unknown }).toJSON === "function") {
    return (v as { toJSON: () => unknown }).toJSON();
  }
  return v;
}

function kindOf(v: unknown): K {
  switch (typeof v) {
    case "boolean":
      return K.Bool;
    case "number":
      if (Number.isSafeInteger(v)) return K.Int;
      if (!Number.isFinite(v)) throw new WirePackError(`NaN and Infinity cannot be encoded`);
      return K.F64;
    case "string":
      return K.Str;
    case "bigint":
      if (v >= I64_MIN && v <= I64_MAX) return K.Int;
      if (v >= 0n && v <= U64_MAX) return K.U64;
      throw new WirePackError(`integers beyond 64 bits cannot be encoded: ${v}`);
    case "object":
      if (v === null) return K.Null;
      return Array.isArray(v) ? K.Arr : K.Obj;
    default:
      return K.Null;
  }
}

/** Compares strings in UTF-8 byte order (the same as code point order; plain < compares UTF-16 code units) */
export function compareUtf8(a: string, b: string): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const x = a.charCodeAt(i), y = b.charCodeAt(i);
    if (x === y) continue;
    // A surrogate stands for a code point above U+FFFF, which comes after every other UTF-16 unit
    const xs = x >= 0xd800 && x <= 0xdfff, ys = y >= 0xd800 && y <= 0xdfff;
    if (xs !== ys) return xs ? 1 : -1;
    return x - y;
  }
  return a.length - b.length;
}

// Set while a canonical encode runs: object keys are then taken in UTF-8 byte order
let sortedKeys = false;

/** Keys that appear in JSON (keys whose value is undefined or a function are left out) */
function objKeys(o: Record<string, unknown>): string[] {
  return sortedKeys ? jsonKeys(o).sort(compareUtf8) : jsonKeys(o);
}
function jsonKeys(o: Record<string, unknown>): string[] {
  const ks = Object.keys(o);
  for (let i = 0; i < ks.length; i++) {
    const t = typeof o[ks[i]];
    if (t === "undefined" || t === "function" || t === "symbol") return ks.filter((k) => {
      const u = typeof o[k];
      return u !== "undefined" && u !== "function" && u !== "symbol";
    });
  }
  return ks;
}

function setProp(o: Record<string, unknown>, k: string, v: unknown) {
  if (k === "__proto__") Object.defineProperty(o, k, { value: v, enumerable: true, writable: true, configurable: true });
  else o[k] = v;
}

/** A key dictionary shared by the sender and the receiver in advance (same as KeyDict in Rust) */
export class KeyDict {
  readonly keys: string[];
  constructor(keys: string[]) {
    this.keys = keys;
  }
  /** Builds a dictionary from all keys that appear in sample values (pass the keys unsorted to get the same order as Rust) */
  static learn(samples: unknown[]): KeyDict {
    const seen = new Set<string>();
    const keys: string[] = [];
    const walk = (v: unknown) => {
      v = prep(v);
      if (Array.isArray(v)) v.forEach(walk);
      else if (v !== null && typeof v === "object") {
        for (const k of objKeys(v as Record<string, unknown>)) {
          if (!seen.has(k)) {
            seen.add(k);
            keys.push(k);
          }
          walk((v as Record<string, unknown>)[k]);
        }
      }
    };
    samples.forEach(walk);
    return new KeyDict(keys);
  }
}

export interface Options {
  /** Key dictionary shared in advance */
  dict?: KeyDict;
  /**
   * Encoding only: canonical form. Every implementation (Rust, JavaScript, WebAssembly, Kotlin,
   * Swift, Dart) then writes the same bytes for the same JSON value: object keys in UTF-8 byte order
   * (whatever their order in the object). JavaScript numbers are already canonical (integers up to
   * 2^53 - 1 are integers, -0 is 0).
   */
  canonical?: boolean;
  /** Decoding only: limits against hostile input (default DEFAULT_LIMITS) */
  limits?: DecodeLimits;
}

export class Enc {
  w = new Writer();
  keys = new Map<string, number>();
  strs = new Map<string, number>();

  key(k: string) {
    const id = this.keys.get(k);
    if (id !== undefined) return this.w.varint(id * 2);
    const b = utf8Bytes(k);
    this.w.varint(b.length * 2 + 1);
    this.w.bytes(b);
    this.keys.set(k, this.keys.size);
  }

  string(s: string) {
    const id = this.strs.get(s);
    if (id !== undefined) {
      this.w.u8(T_STR_REF);
      this.w.varint(id);
      return;
    }
    const n = utf8Len(s);
    if (n < 32) {
      this.w.u8(FIXSTR + n);
      const b = utf8Bytes(s);
      this.w.bytes(b);
    } else {
      this.w.u8(T_STR);
      this.w.str(s);
    }
    this.strs.set(s, this.strs.size);
  }

  value(v0: unknown) {
    const v = prep(v0);
    const w = this.w;
    switch (kindOf(v)) {
      case K.Null:
        return w.u8(T_NULL);
      case K.Bool:
        return w.u8(v ? T_TRUE : T_FALSE);
      case K.Int: {
        const i = typeof v === "bigint" ? toIntOut(v) : (v as number);
        if (typeof i === "number" && i >= SMALL_MIN && i <= SMALL_MAX) return w.u8(SMALL_BASE + i - SMALL_MIN);
        w.u8(T_INT);
        return w.zint(i);
      }
      case K.U64:
        w.u8(T_U64);
        return w.varintBig(v as bigint);
      case K.F64: {
        const f = v as number;
        if (Object.is(Math.fround(f), f)) {
          w.u8(T_F32);
          w.f32(f);
        } else {
          w.u8(T_F64);
          w.f64(f);
        }
        return;
      }
      case K.Str:
        return this.string(v as string);
      case K.Arr: {
        const a = (v as unknown[]).map(prep);
        if (a.length >= 2) {
          const keys = tableKeys(a);
          if (keys) {
            w.u8(T_TABLE);
            w.varint(a.length);
            return this.table(a as Record<string, unknown>[], keys);
          }
          const uk = unionKeys(a);
          if (uk) {
            w.u8(T_TABLE);
            w.varint(a.length);
            return this.sparseTable(a as Record<string, unknown>[], uk);
          }
        }
        // Arrays of only numbers, only strings, only booleans or only arrays are stored as one column (coordinates, ...)
        if (a.length >= 2 && uniformGroup(a)) {
          w.u8(T_COLARR);
          w.varint(a.length);
          return this.column(a);
        }
        if (a.length < 16) w.u8(FIXARR + a.length);
        else {
          w.u8(T_ARR);
          w.varint(a.length);
        }
        for (const x of a) this.value(x);
        return;
      }
      case K.Obj: {
        const o = v as Record<string, unknown>;
        const ks = objKeys(o);
        if (ks.length >= 8) {
          const vs = ks.map((k) => prep(o[k]));
          if (mapLike(ks, vs)) {
            // Maps keyed by IDs or names -> a column of keys + a column of values
            w.u8(T_MAP);
            w.varint(ks.length);
            w.strColumn(ks);
            return this.column(vs);
          }
        }
        if (ks.length < 16) w.u8(FIXOBJ + ks.length);
        else {
          w.u8(T_OBJ);
          w.varint(ks.length);
        }
        for (const k of ks) {
          this.key(k);
          this.value(o[k]);
        }
      }
    }
  }

  table(rows: Record<string, unknown>[], keys: string[]) {
    this.w.varint(keys.length);
    for (const k of keys) {
      this.key(k);
      const col = new Array(rows.length);
      for (let i = 0; i < rows.length; i++) col[i] = prep(rows[i][k]);
      this.column(col);
    }
  }

  /** A table whose rows have different keys. A column for a key present in only some rows is presence bits + the values in those rows */
  sparseTable(rows: Record<string, unknown>[], keys: string[]) {
    const n = rows.length;
    this.w.varint(keys.length);
    const pos = new Map(keys.map((k, i) => [k, i]));
    const cols: unknown[][] = keys.map(() => []);
    const present: boolean[][] = keys.map(() => new Array(n).fill(false));
    for (let i = 0; i < n; i++) {
      const r = rows[i];
      for (const k of objKeys(r)) {
        const j = pos.get(k)!;
        cols[j].push(prep(r[k]));
        present[j][i] = true;
      }
    }
    for (let j = 0; j < keys.length; j++) {
      this.key(keys[j]);
      if (cols[j].length < n) {
        this.w.u8(C_SPARSE);
        this.w.bitmap(present[j]);
      }
      this.column(cols[j]);
    }
  }

  column(vals: unknown[]): void {
    const w = this.w;
    const n = vals.length;
    let nulls = 0;
    for (const v of vals) if (v === null) nulls++;
    if (nulls === n) return w.u8(C_ALLNULL);
    if (nulls > 0) {
      w.u8(C_NULLABLE);
      w.bitmap(vals.map((v) => v !== null));
      return this.column(vals.filter((v) => v !== null));
    }
    const k0 = kindOf(vals[0]);
    let same = true;
    for (let i = 1; i < n; i++) if (kindOf(vals[i]) !== k0) {
      same = false;
      break;
    }
    if (same) {
      switch (k0) {
        case K.Bool:
          w.u8(C_BOOL);
          return w.bitmap(vals as boolean[]);
        case K.Int:
          w.u8(C_INT);
          return w.ints(vals as Int[]);
        case K.F64:
          return w.floats(vals as number[]);
        case K.Str:
          return w.strColumn(vals as string[]);
        case K.Obj: {
          const keys = tableKeys(vals);
          if (keys) {
            w.u8(C_TABLE);
            return this.table(vals as Record<string, unknown>[], keys);
          }
          const uk = unionKeys(vals);
          if (uk) {
            w.u8(C_TABLE);
            return this.sparseTable(vals as Record<string, unknown>[], uk);
          }
          break;
        }
        case K.Arr: {
          // Same-length arrays with different types by position (tuples) are stored as one column per position
          const arrs = vals as unknown[][];
          const l = arrs[0].length;
          if (l >= 2 && l <= 64 && arrs.every((a) => a.length === l)) {
            const flat: unknown[] = [];
            for (const a of arrs) for (const x of a) flat.push(prep(x));
            // If they contain objects, flattening them into a table is smaller
            if (!uniformGroup(flat) && flat.every((x) => kindOf(x) !== K.Obj)) {
              w.u8(C_TUPLE);
              w.varint(l);
              for (let j = 0; j < l; j++) this.column(arrs.map((a) => prep(a[j])));
              return;
            }
          }
          w.u8(C_LIST);
          w.ints((vals as unknown[][]).map((a) => a.length));
          const flat: unknown[] = [];
          for (const a of vals as unknown[][]) for (const x of a) flat.push(prep(x));
          return this.column(flat);
        }
      }
    }
    // JavaScript cannot tell 2.0 from 2, so a column of mixed integers and decimals is treated as decimals
    if (!same && vals.every((v) => typeof v === "number" && Number.isFinite(v))) {
      return w.floats(vals as number[]);
    }
    w.u8(C_GENERIC);
    for (const v of vals) this.value(v);
  }
}

function group(k: K): number {
  return k === K.Int || k === K.F64 ? 1 : k === K.Str ? 2 : k === K.Bool ? 3 : k === K.Arr ? 4 : 0;
}
/** Whether all values have the same broad kind (number / string / boolean / array) */
function uniformGroup(a: unknown[]): boolean {
  const g = group(kindOf(a[0]));
  if (g === 0) return false;
  for (let i = 1; i < a.length; i++) if (group(kindOf(a[i])) !== g) return false;
  return true;
}

/**
 * If all rows are objects with the same set of keys, returns the keys (in the order of the first row).
 * Rows with keys in a different order still form a table (JSON objects have no meaningful order, and the Rust implementation has none).
 * After decoding, the keys of all rows follow the order of the first row.
 */
function tableKeys(rows: unknown[]): string[] | null {
  const f = rows[0];
  if (f === null || typeof f !== "object" || Array.isArray(f)) return null;
  const keys = objKeys(f as Record<string, unknown>);
  let set: Set<string> | null = null;
  for (let i = 1; i < rows.length; i++) {
    const r = rows[i];
    if (r === null || typeof r !== "object" || Array.isArray(r)) return null;
    const ks = objKeys(r as Record<string, unknown>);
    if (ks.length !== keys.length) return null;
    let j = 0;
    while (j < ks.length && ks[j] === keys[j]) j++;
    if (j === ks.length) continue; // same order (the common case)
    set ??= new Set(keys);
    for (; j < ks.length; j++) if (!set.has(ks[j])) return null;
  }
  return keys;
}

/**
 * Keys of all rows (in order of first appearance) for a table of objects whose keys differ by row.
 * Used only when each row has at least half of all keys (same as union_keys in Rust)
 */
function unionKeys(rows: unknown[]): string[] | null {
  const seen = new Set<string>();
  const keys: string[] = [];
  let total = 0;
  for (const r of rows) {
    if (r === null || typeof r !== "object" || Array.isArray(r)) return null;
    const ks = objKeys(r as Record<string, unknown>);
    total += ks.length;
    for (const k of ks) if (!seen.has(k)) (seen.add(k), keys.push(k));
  }
  if (keys.length === 0 || total * 2 < rows.length * keys.length) return null;
  return keys;
}

const IDENT = /^[A-Za-z_][A-Za-z0-9_]*$/;
/** Whether an object is a map keyed by IDs or names (same as map_like in Rust) */
function mapLike(ks: string[], vs: unknown[]): boolean {
  const n = ks.length;
  if (n < 8) return false;
  if (n < 64 && ks.every((k) => IDENT.test(k))) return false;
  if (kindOf(vs[0]) === K.Obj) return tableKeys(vs) !== null || unionKeys(vs) !== null;
  return uniformGroup(vs);
}

/** Encodes a JavaScript value (anything JSON can represent, plus bigint) as WirePack */
export function encode(value: unknown, opts: Options = {}): Uint8Array {
  const e = new Enc();
  if (opts.dict) opts.dict.keys.forEach((k, i) => e.keys.set(k, i));
  e.w.u8(VERSION);
  if (!opts.canonical) {
    e.value(value);
    return e.w.finish();
  }
  const prev = sortedKeys;
  sortedKeys = true;
  try {
    e.value(value);
  } finally {
    sortedKeys = prev;
  }
  return e.w.finish();
}

// ---------- decoding ----------

const MISSING = Symbol("missing");

export class Dec {
  r: Reader;
  keys: string[];
  strs: string[] = [];
  readValue = (r: Reader): unknown => this.value(r);
  readTable = (r: Reader, n: number): unknown[] => this.table(r, n);
  constructor(b: Uint8Array, keys: string[]) {
    this.r = new Reader(b);
    this.keys = keys;
  }

  key(r: Reader): string {
    const k = r.varint();
    if (typeof k !== "number") throw new WirePackError("bad key");
    // The bytes are counted by the caller: once in an object, once per row in a table
    if (k % 2 === 1) {
      const s = r.str((k - 1) / 2);
      this.keys.push(s);
      return s;
    }
    const s = this.keys[k / 2];
    if (s === undefined) throw new WirePackError("bad key ref");
    return s;
  }

  newStr(r: Reader, n: number): string {
    chargeBytes(n);
    const s = r.str(n);
    this.strs.push(s);
    return s;
  }

  arr(r: Reader, n: number): unknown[] {
    if (n > r.remaining + 1) throw new WirePackError("eof");
    const a = new Array(n);
    for (let i = 0; i < n; i++) a[i] = this.value(r);
    return a;
  }

  obj(r: Reader, n: number): Record<string, unknown> {
    const o: Record<string, unknown> = {};
    for (let i = 0; i < n; i++) {
      const k = this.key(r);
      chargeBytes(utf8Len(k));
      setProp(o, k, this.value(r));
    }
    return o;
  }

  value(r: Reader): unknown {
    const t = r.u8();
    if (t >= SMALL_BASE) return t - SMALL_BASE + SMALL_MIN;
    // Only containers nest (scalars cost no depth check)
    if (!((t >= FIXOBJ && t < SMALL_BASE) || t === T_ARR || t === T_OBJ || t === T_TABLE || t === T_COLARR || t === T_MAP)) {
      return this.valueBody(r, t);
    }
    enter();
    const v = this.valueBody(r, t);
    leave();
    return v;
  }

  private valueBody(r: Reader, t: number): unknown {
    if (t >= FIXARR) {
      charge(t - FIXARR);
      return this.arr(r, t - FIXARR);
    }
    if (t >= FIXOBJ) {
      charge(t - FIXOBJ);
      return this.obj(r, t - FIXOBJ);
    }
    if (t >= FIXSTR && t < FIXSTR + 32) return this.newStr(r, t - FIXSTR);
    switch (t) {
      case T_NULL:
        return null;
      case T_FALSE:
        return false;
      case T_TRUE:
        return true;
      case T_INT:
        return r.zint();
      case T_U64:
        return r.varint();
      case T_F32:
        return r.f32();
      case T_F64:
        return r.f64();
      case T_STR:
        return this.newStr(r, r.len());
      case T_STR_REF: {
        const i = r.varint();
        const s = typeof i === "number" ? this.strs[i] : undefined;
        if (s === undefined) throw new WirePackError("bad str ref");
        chargeBytes(utf8Len(s));
        return s;
      }
      case T_ARR:
        return this.arr(r, r.count());
      case T_OBJ:
        return this.obj(r, r.count());
      case T_TABLE:
        return this.table(r, r.count());
      case T_COLARR: {
        const n = r.count();
        return r.column(n, this.readValue, this.readTable);
      }
      case T_MAP: {
        const n = r.count();
        const keys = r.column(n);
        if (!keys.every((k) => typeof k === "string")) throw new WirePackError("map keys must be strings");
        const vals = r.column(n, this.readValue, this.readTable);
        const o: Record<string, unknown> = {};
        for (let i = 0; i < n; i++) setProp(o, keys[i] as string, vals[i]);
        return o;
      }
    }
    throw new WirePackError(`bad tag ${t}`);
  }

  table(r: Reader, n: number): unknown[] {
    const ncols = r.len();
    const keys: string[] = [];
    const cols: unknown[][] = [];
    for (let j = 0; j < ncols; j++) {
      const key = this.key(r);
      keys.push(key);
      if (r.b[r.p] === C_SPARSE) {
        // keys present in only some rows
        r.p++;
        const present = r.bits(n);
        let cnt = 0;
        for (const p of present) if (p) cnt++;
        // The key is repeated on every row that has it
        chargeBytes(utf8Len(key) * cnt);
        const inner = r.column(cnt, this.readValue, this.readTable);
        let k = 0;
        cols.push(present.map((p) => (p ? inner[k++] : MISSING)));
      } else {
        chargeBytes(utf8Len(key) * n);
        cols.push(r.column(n, this.readValue, this.readTable));
      }
    }
    const rows = new Array(n);
    for (let i = 0; i < n; i++) {
      const o: Record<string, unknown> = {};
      for (let j = 0; j < ncols; j++) {
        const v = cols[j][i];
        if (v !== MISSING) setProp(o, keys[j], v);
      }
      rows[i] = o;
    }
    return rows;
  }
}

/** Decodes WirePack (integers beyond 2^53 come back as bigint) */
export function decode(bytes: Uint8Array, opts: Options = {}): unknown {
  const d = new Dec(bytes, opts.dict ? [...opts.dict.keys] : []);
  try {
    return withLimits(opts.limits, () => {
      const ver = d.r.u8();
      if (ver !== VERSION && ver !== VERSION_1) throw new WirePackError("not WirePack data");
      const v = d.value(d.r);
      if (d.r.p !== bytes.length) throw new WirePackError("trailing bytes");
      return v;
    });
  } catch (e) {
    if (e instanceof WirePackError) throw e;
    throw new WirePackError(`corrupt data: ${(e as Error).message}`);
  }
}
