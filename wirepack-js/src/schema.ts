// WirePack Schema: produces the same bytes as wirepack_struct! / schema_dyn in Rust.
//
// Two ways to use it:
//  1) generate JS and .d.ts from a schema (.wpsc) with `wirepack generate` and import them (typed)
//  2) load the schema text at run time with loadSchema(text)

import { WirePackError, Int, I64_MAX, Reader, DecodeLimits, charge, chargeBytes, enter, leave, withLimits, toIntOut, VERSION_S, VERSION_S2, Writer, C_DEC, C_F32, C_F64,
  C_STR_AFFIX, C_STR_DICT, C_STR_ISO, C_STR_RAW, decodeUtf8, formatIso, parseIso, unzz } from "./core.js";

/** Reads and writes one kind of value as a column */
export interface Codec<T> {
  /** Writes n values (n = vals.length) as one column */
  enc(vals: unknown[], w: Writer): void;
  /** Reads n values as one column */
  dec(r: Reader, n: number): T[];
  /** Default value when the field is missing */
  def(): T;
  /** Whether the value is the default (fields with only default values are not written) */
  isDef?(v: unknown): boolean;
  /** Revision 2: writes a field (header + data). If absent, "length + data" is used */
  encField?(num: number, vals: unknown[], w: Writer): void;
  /** Revision 2: reads the data of a field. If absent, it is read as "length + data" */
  decField?(wt: number, b: Uint8Array, n: number): T[];
  /** Counts what n filled-in values would count if decoded (messages: rows and a nesting level) */
  fillCost?(n: number): void;
}

/**
 * Values filled in for a field missing from the data (schema evolution, omitted defaults). They are the
 * codec's defaults, and count against the decode limits as decoded values would: nothing for scalars
 * (WirePack Schema counts message rows, not the values inside them), n rows and a nesting level for a
 * message and its own message fields. Field names come from the schema and are not counted.
 */
function fillDefaults<T>(codec: Codec<T>, n: number): T[] {
  if (n === 0) return [];
  codec.fillCost?.(n);
  const d = new Array(n);
  for (let k = 0; k < n; k++) d[k] = codec.def();
  return d;
}

// Wire kinds of revision 2 fields (same as WT_* in Rust)
const WT_INT = 0, WT_BITS = 1, WT_LEN = 2, WT_ISO_S = 3, WT_ISO_MS = 4;
const nil = (v: unknown) => v === null || v === undefined;
const tag = (w: Writer, num: number, wt: number) => w.varint(num * 8 + wt);

function encField<T>(c: Codec<T>, num: number, vals: unknown[], w: Writer) {
  if (c.encField) return c.encField(num, vals, w);
  tag(w, num, WT_LEN);
  w.withLength(() => c.enc(vals, w));
}
function whole<T>(r: Reader, v: T[], len: number): T[] {
  if (r.p !== len) throw new WirePackError("trailing bytes");
  return v;
}
function decLen<T>(c: Codec<T>, wt: number, b: Uint8Array, n: number): T[] {
  if (wt !== WT_LEN) throw new WirePackError("unexpected wire type");
  const r = new Reader(b);
  r.v2 = true;
  return whole(r, c.dec(r, n), b.length);
}
function decField<T>(c: Codec<T>, wt: number, b: Uint8Array, n: number): T[] {
  return c.decField ? c.decField(wt, b, n) : decLen(c, wt, b, n);
}

export interface Message<T> extends Codec<T> {
  readonly name: string;
  encode(value: T): Uint8Array;
  /** Decodes a message (limits: protection against hostile input, default DEFAULT_LIMITS) */
  decode(bytes: Uint8Array, limits?: DecodeLimits): T;
  /** Field definitions (number, name, type) */
  fields(): FieldDef[];
}

export type FieldDef = [num: number, name: string, codec: Codec<unknown>];

// ---------- integers ----------

function toInt(v: unknown, what: string): Int {
  if (v === null || v === undefined) return 0;
  if (typeof v === "number") {
    if (!Number.isInteger(v)) throw new WirePackError(`${what}: expected an integer (${v})`);
    return Number.isSafeInteger(v) ? v : BigInt(v);
  }
  if (typeof v === "bigint") return toIntOut(v);
  throw new WirePackError(`${what}: expected an integer, got ${typeof v}`);
}

function intCodec(name: string, lo: bigint, hi: bigint, out: (x: Int) => Int): Codec<number> {
  // Bounds that fit within safe integers (±2^53)
  const loN = Math.max(Number(lo), -Number.MAX_SAFE_INTEGER);
  const hiN = Math.min(Number(hi), Number.MAX_SAFE_INTEGER);
  return {
    enc(vals, w) {
      const n = vals.length;
      if (n === 0) return;
      const xs: Int[] = new Array(n);
      for (let i = 0; i < n; i++) {
        const v = vals[i];
        // The common case (a safe integer within range) is stored directly, without BigInt
        if (typeof v === "number" && v >= loN && v <= hiN && Number.isSafeInteger(v)) {
          xs[i] = v;
          continue;
        }
        const x = toInt(v, name);
        const b = typeof x === "bigint" ? x : null;
        if ((b !== null && (b < lo || b > hi)) || (b === null && (x < Number(lo) || x > Number(hi)))) {
          throw new WirePackError(`${name}: value out of range (${x})`);
        }
        // u64 is handled as the bit pattern of an i64 (same as Rust)
        xs[i] = typeof x === "bigint" && x > I64_MAX ? toIntOut(BigInt.asIntN(64, x)) : x;
      }
      if (n === 1) w.zint(xs[0]);
      else w.ints(xs);
    },
    dec(r, n) {
      if (n === 0) return [];
      const xs = n === 1 ? [r.zint()] : r.ints(n);
      return xs.map(out) as number[];
    },
    def: () => 0,
    isDef: (v) => nil(v) || v === 0 || v === 0n,
    encField(num, vals, w) {
      if (vals.length === 1) {
        // A single value is just a varint (no length)
        const before = w.len;
        tag(w, num, WT_INT);
        try {
          this.enc(vals, w);
        } catch (e) {
          w.len = before;
          throw e;
        }
      } else {
        tag(w, num, WT_LEN);
        w.withLength(() => this.enc(vals, w));
      }
    },
    decField(wt, b, n) {
      if (wt !== WT_INT && wt !== WT_LEN) throw new WirePackError("unexpected wire type");
      const r = new Reader(b);
      return whole(r, this.dec(r, n), b.length);
    },
  };
}

const rangeCheck = (lo: number, hi: number) => (x: Int): Int => {
  if (typeof x !== "number" || x < lo || x > hi) throw new WirePackError("integer out of range");
  return x;
};

export const i32 = intCodec("i32", -(2n ** 31n), 2n ** 31n - 1n, rangeCheck(-(2 ** 31), 2 ** 31 - 1));
export const u32 = intCodec("u32", 0n, 2n ** 32n - 1n, rangeCheck(0, 2 ** 32 - 1));
export const i64 = intCodec("i64", -(2n ** 63n), 2n ** 63n - 1n, (x) => x);
export const u64 = intCodec("u64", 0n, 2n ** 64n - 1n, (x) =>
  (typeof x === "number" && x < 0) || (typeof x === "bigint" && x < 0n) ? toIntOut(BigInt.asUintN(64, BigInt(x))) : x,
);

// ---------- booleans, decimals, strings ----------

export const bool: Codec<boolean> = {
  enc(vals, w) {
    if (vals.length === 0) return;
    w.bitmap(vals.map((v) => {
      if (v === null || v === undefined) return false;
      if (typeof v !== "boolean") throw new WirePackError(`expected a bool, got ${typeof v}`);
      return v;
    }));
  },
  dec: (r, n) => (n === 0 ? [] : r.bits(n)),
  def: () => false,
  isDef: (v) => nil(v) || v === false,
  encField(num, vals, w) {
    tag(w, num, WT_BITS);
    this.enc(vals, w);
  },
  decField(wt, b, n) {
    if (wt !== WT_BITS) throw new WirePackError("unexpected wire type");
    const r = new Reader(b);
    return whole(r, r.bits(n), b.length);
  },
};

export const f64: Codec<number> = {
  enc(vals, w) {
    if (vals.length === 0) return;
    w.floats(vals.map((v) => {
      if (v === null || v === undefined) return 0;
      if (typeof v !== "number" || !Number.isFinite(v)) throw new WirePackError(`expected a finite number (${String(v)})`);
      return v === 0 ? 0 : v; // -0 becomes 0 (as in JSON)
    }));
  },
  dec(r, n) {
    if (n === 0) return [];
    const t = r.b[r.p];
    if (t !== C_DEC && t !== C_F32 && t !== C_F64) throw new WirePackError("expected float column");
    return r.columnUncounted(n) as number[];
  },
  def: () => 0,
  isDef: (v) => nil(v) || v === 0,
};

const STR_TAGS = new Set([C_STR_RAW, C_STR_DICT, C_STR_AFFIX, C_STR_ISO]);
export const string: Codec<string> = {
  enc(vals, w) {
    const n = vals.length;
    if (n === 0) return;
    const ss = vals.map((v) => {
      if (v === null || v === undefined) return "";
      if (typeof v !== "string") throw new WirePackError(`expected a string, got ${typeof v}`);
      return v;
    });
    if (n === 1) w.str(ss[0]);
    else w.strColumn(ss);
  },
  dec(r, n) {
    if (n === 0) return [];
    if (n === 1) {
      const l = r.len();
      chargeBytes(l);
      return [r.str(l)];
    }
    if (!STR_TAGS.has(r.b[r.p])) throw new WirePackError("expected string column");
    return r.columnUncounted(n) as string[];
  },
  def: () => "",
  isDef: (v) => nil(v) || v === "",
  encField(num, vals, w) {
    if (vals.length !== 1) {
      tag(w, num, WT_LEN);
      w.withLength(() => this.enc(vals, w));
      return;
    }
    const v = vals[0];
    if (!nil(v) && typeof v !== "string") throw new WirePackError(`expected a string, got ${typeof v}`);
    const s = (v ?? "") as string;
    const iso = parseIso(s);
    if (iso) {
      // A single timestamp is written as an integer
      tag(w, num, iso[0] === 0 ? WT_ISO_S : WT_ISO_MS);
      w.zint(iso[1]);
    } else {
      // A single string is written without its inner length (the field length tells it)
      tag(w, num, WT_LEN);
      w.str(s);
    }
  },
  decField(wt, b, n) {
    if (n !== 1) return decLen(this, wt, b, n);
    if (wt === WT_LEN) {
      chargeBytes(b.length);
      return [decodeUtf8(b, 0, b.length)];
    }
    if (wt === WT_ISO_S || wt === WT_ISO_MS) {
      const r = new Reader(b);
      const x = unzz(r.varint());
      const s = formatIso(wt - WT_ISO_S, Number(x));
      chargeBytes(s.length);
      return whole(r, [s], b.length);
    }
    throw new WirePackError("unexpected wire type");
  },
};

// ---------- optional values, lists ----------

export function optional<T>(c: Codec<T>): Codec<T | null> {
  return {
    enc(vals, w) {
      if (vals.length === 0) return;
      const present = vals.map((v) => v !== null && v !== undefined);
      w.bitmap(present);
      c.enc(vals.filter((_, i) => present[i]), w);
    },
    dec(r, n) {
      if (n === 0) return [];
      const present = r.bits(n);
      let cnt = 0;
      for (const p of present) if (p) cnt++;
      const inner = c.dec(r, cnt);
      let j = 0;
      return present.map((p) => (p ? inner[j++] : null));
    },
    def: () => null,
    isDef: nil,
    encField(num, vals, w) {
      // A single present value is written without bits
      if (vals.length === 1 && !nil(vals[0])) encField(c, num, vals, w);
      else {
        tag(w, num, WT_LEN);
        w.withLength(() => this.enc(vals, w));
      }
    },
    decField(wt, b, n) {
      return n === 1 ? decField(c, wt, b, 1) : decLen(this, wt, b, n);
    },
  };
}

export function list<T>(c: Codec<T>): Codec<T[]> {
  return {
    enc(vals, w) {
      const n = vals.length;
      if (n === 0) return;
      const lens: number[] = new Array(n);
      const flat: unknown[] = [];
      for (let i = 0; i < n; i++) {
        const v = vals[i];
        if (v === null || v === undefined) lens[i] = 0;
        else if (Array.isArray(v)) {
          lens[i] = v.length;
          for (const x of v) flat.push(x);
        } else throw new WirePackError(`expected an array, got ${typeof v}`);
      }
      if (n === 1) w.zint(lens[0]);
      else w.ints(lens);
      c.enc(flat, w);
    },
    dec(r, n) {
      if (n === 0) return [];
      const lens = n === 1 ? [r.zint()] : r.ints(n);
      let total = 0;
      for (const l of lens) {
        if (typeof l !== "number" || l < 0) throw new WirePackError("bad list length");
        total += l;
      }
      charge(total);
      const flat = c.dec(r, total);
      const out: T[][] = new Array(n);
      let k = 0;
      for (let i = 0; i < n; i++) {
        const l = lens[i] as number;
        out[i] = flat.slice(k, k + l);
        k += l;
      }
      return out;
    },
    def: () => [],
    isDef: (v) => nil(v) || (Array.isArray(v) && v.length === 0),
  };
}

// ---------- message ----------

let scratch: Writer | null = null;
let scratchBusy = false;
/** Recreate the reused buffer when it grows too large (so memory is not held forever) */
function scratchWriter(): void {
  if (!scratch || scratch.buf.length > 1 << 20) scratch = new Writer(4096);
}

function setProp(o: Record<string, unknown>, k: string, v: unknown) {
  if (k === "__proto__") Object.defineProperty(o, k, { value: v, enumerable: true, writable: true, configurable: true });
  else o[k] = v;
}

/** Builds the codec of a message (fields are given as a function, so mutual references and recursion work) */
export function message<T>(name: string, fieldsFn: () => FieldDef[]): Message<T> {
  let fs: FieldDef[] | null = null;
  const fields = () => (fs ??= fieldsFn());
  // Reads n rows of this message (the fields come as columns)
  const decRows = (r: Reader, n: number): T[] => {
      const f = fields();
      const cnt = r.len();
      const nums: Int[] = [];
      const wts: number[] = [];
      const ranges: [number, number][] = [];
      for (let i = 0; i < cnt; i++) {
        if (!r.v2) {
          nums.push(r.varint());
          wts.push(255);
          const len = r.len();
          const start = r.p;
          r.bytes(len);
          ranges.push([start, start + len]);
          continue;
        }
        const t = r.varint();
        const tn = typeof t === "bigint" ? Number(t) : t;
        const wt = tn % 8;
        nums.push((tn - wt) / 8);
        wts.push(wt);
        let start = r.p;
        if (wt === WT_INT || wt === WT_ISO_S || wt === WT_ISO_MS) r.varint();
        else if (wt === WT_BITS) r.bytes((n + 7) >> 3);
        else if (wt === WT_LEN) {
          const len = r.len();
          start = r.p;
          r.bytes(len);
        } else throw new WirePackError("unknown wire type");
        ranges.push([start, r.p]);
      }
      const cols: unknown[][] = [];
      let hint = 0;
      for (let i = 0; i < f.length; i++) {
        const [num, fname, codec] = f[i];
        let at = nums[hint] === num ? hint++ : nums.indexOf(num);
        if (at < 0) {
          // Missing fields get default values (schema evolution, omitted defaults)
          cols.push(fillDefaults(codec, n));
          continue;
        }
        const [s, e] = ranges[at];
        const sub = r.b.subarray(s, e);
        if (wts[at] === 255) {
          const sr = new Reader(sub);
          const col = codec.dec(sr, n);
          if (sr.p !== e - s) throw new WirePackError(`${name}.${fname}: trailing bytes`);
          cols.push(col);
        } else {
          try {
            cols.push(decField(codec, wts[at], sub, n));
          } catch (err) {
            if (err instanceof WirePackError && !err.message.startsWith(`${name}.`)) throw new WirePackError(`${name}.${fname}: ${err.message}`);
            throw err;
          }
        }
      }
      const out: T[] = new Array(n);
      for (let k = 0; k < n; k++) {
        const o: Record<string, unknown> = {};
        for (let i = 0; i < f.length; i++) setProp(o, f[i][1], cols[i][k]);
        out[k] = o as T;
      }
      return out;
  };
  const m: Message<T> = {
    name,
    fields,
    enc(vals, w) {
      const n = vals.length;
      if (n === 0) return;
      const f = fields();
      let hasNil = false;
      for (let i = 0; i < n; i++) {
        const v = vals[i];
        if (v === null || v === undefined) hasNil = true;
        else if (typeof v !== "object" || Array.isArray(v)) throw new WirePackError(`${name}: expected an object`);
      }
      const rows = vals as (Record<string, unknown> | null | undefined)[];
      const cols: unknown[][] = new Array(f.length);
      let cnt = 0;
      for (let k = 0; k < f.length; k++) {
        const [, fname, codec] = f[k];
        const isDef = codec.isDef;
        const col = new Array(n);
        let allDef = isDef !== undefined;
        if (hasNil) {
          for (let i = 0; i < n; i++) {
            const v = rows[i];
            col[i] = v === null || v === undefined ? undefined : v[fname];
          }
        } else for (let i = 0; i < n; i++) col[i] = rows[i]![fname];
        if (allDef) {
          for (let i = 0; i < n; i++) if (!isDef!(col[i])) {
            allDef = false;
            break;
          }
        }
        // Fields with only default values are not written
        if (!allDef) {
          cols[k] = col;
          cnt++;
        }
      }
      w.varint(cnt);
      for (let k = 0; k < f.length; k++) {
        if (!cols[k]) continue;
        const [num, fname, codec] = f[k];
        try {
          encField(codec, num, cols[k], w);
        } catch (e) {
          if (e instanceof WirePackError && !e.message.startsWith(`${name}.`)) {
            throw new WirePackError(`${name}.${fname}: ${e.message}`);
          }
          throw e;
        }
      }
    },
    dec(r, n) {
      if (n === 0) return [];
      enter();
      charge(n);
      const out = decRows(r, n);
      leave();
      return out;
    },
    def() {
      const o: Record<string, unknown> = {};
      for (const [, fname, codec] of fields()) setProp(o, fname, codec.def());
      return o as T;
    },
    // A message filled in for a missing field: n rows and a nesting level, and its own message fields
    fillCost(n) {
      if (n === 0) return;
      enter();
      charge(n);
      for (const [, , codec] of fields()) codec.fillCost?.(n);
      leave();
    },
    encode(value: T): Uint8Array {
      // The write buffer is reused (allocation dominates for small messages)
      if (!scratchBusy) scratchWriter();
      const w = scratch && !scratchBusy ? scratch : new Writer();
      const shared = w === scratch;
      if (shared) {
        scratchBusy = true;
        w.reset();
      }
      try {
        w.u8(VERSION_S2);
        m.enc([value], w);
        return w.finish();
      } finally {
        if (shared) scratchBusy = false;
      }
    },
    decode(bytes: Uint8Array, limits?: DecodeLimits): T {
      const r = new Reader(bytes);
      try {
        return withLimits(limits, () => {
          const ver = r.u8();
          if (ver === VERSION_S2) r.v2 = true;
          else if (ver !== VERSION_S) throw new WirePackError("not WirePack Schema data");
          const v = m.dec(r, 1)[0];
          if (r.p !== bytes.length) throw new WirePackError("trailing bytes");
          return v;
        });
      } catch (e) {
        if (e instanceof WirePackError) throw e;
        throw new WirePackError(`corrupt data: ${(e as Error).message}`);
      }
    },
  };
  return m;
}

// ---------- loading a schema at run time ----------

type Ty =
  | { k: "prim"; name: string }
  | { k: "msg"; name: string }
  | { k: "opt"; t: Ty }
  | { k: "list"; t: Ty };

const PRIMS: Record<string, Codec<unknown>> = { bool, i32, i64, u32, u64, f64, string };

/** Loads schema text (.wpsc) and returns a table from message name to codec */
export function loadSchema(src: string): Record<string, Message<any>> {
  // lexer
  const toks: { t: string; line: number }[] = [];
  let line = 1;
  for (let i = 0; i < src.length; ) {
    const c = src[i];
    if (c === "\n") {
      line++;
      i++;
    } else if (/\s/.test(c)) i++;
    else if (c === "/" && src[i + 1] === "/") while (i < src.length && src[i] !== "\n") i++;
    else if (/[A-Za-z_]/.test(c)) {
      const s = i;
      while (i < src.length && /[A-Za-z0-9_]/.test(src[i])) i++;
      toks.push({ t: src.slice(s, i), line });
    } else if (/[0-9]/.test(c)) {
      const s = i;
      while (i < src.length && /[0-9]/.test(src[i])) i++;
      toks.push({ t: src.slice(s, i), line });
    } else if ("{}:;=?[]".includes(c)) {
      toks.push({ t: c, line });
      i++;
    } else throw new WirePackError(`line ${line}: unexpected character '${c}'`);
  }
  let p = 0;
  const err = (m: string): never => {
    throw new WirePackError(`line ${toks[Math.min(p, toks.length - 1)]?.line ?? 0}: ${m}`);
  };
  const next = () => toks[p++]?.t;
  const expect = (s: string) => {
    if (next() !== s) {
      p--;
      err(`expected '${s}'`);
    }
  };
  const ident = () => {
    const t = next();
    if (!t || !/^[A-Za-z_]/.test(t)) {
      p--;
      err("expected a name");
    }
    return t!;
  };
  const ty = (): Ty => {
    let base: Ty;
    if (toks[p]?.t === "[") {
      p++;
      const inner = ty();
      expect("]");
      base = { k: "list", t: inner };
    } else {
      const n = ident();
      base = n in PRIMS ? { k: "prim", name: n } : { k: "msg", name: n };
    }
    if (toks[p]?.t === "?") {
      p++;
      return { k: "opt", t: base };
    }
    return base;
  };
  const defs: { name: string; fields: { name: string; ty: Ty; num: number }[] }[] = [];
  while (p < toks.length) {
    if (next() !== "message") {
      p--;
      err("expected 'message'");
    }
    const name = ident();
    expect("{");
    const fields: { name: string; ty: Ty; num: number }[] = [];
    while (toks[p]?.t !== "}") {
      if (p >= toks.length) err("expected '}'");
      const fname = ident();
      expect(":");
      const t = ty();
      expect("=");
      const numS = next();
      const num = Number(numS);
      if (!numS || !/^[0-9]+$/.test(numS) || num < 1 || num > 536870911) {
        p--;
        err("expected a field number (an integer of 1 or more)");
      }
      expect(";");
      fields.push({ name: fname, ty: t, num });
    }
    expect("}");
    defs.push({ name, fields });
  }
  // validation
  const names = new Set<string>();
  for (const d of defs) {
    if (names.has(d.name)) throw new WirePackError(`two messages have the same name: ${d.name}`);
    names.add(d.name);
  }
  const checkTy = (t: Ty, where: string) => {
    if (t.k === "msg" && !names.has(t.name)) throw new WirePackError(`${where}: undefined message: ${t.name}`);
    if (t.k === "opt" || t.k === "list") checkTy(t.t, where);
  };
  for (const d of defs) {
    const nums = new Set<number>(), fnames = new Set<string>();
    for (const f of d.fields) {
      if (nums.has(f.num)) throw new WirePackError(`${d.name}: field number ${f.num} is used twice`);
      if (fnames.has(f.name)) throw new WirePackError(`${d.name}: field name ${f.name} is used twice`);
      nums.add(f.num);
      fnames.add(f.name);
      checkTy(f.ty, `${d.name}.${f.name}`);
    }
  }
  const byName = new Map(defs.map((d) => [d.name, d]));
  for (const d of defs) {
    const stack = d.fields.filter((f) => f.ty.k === "msg").map((f) => (f.ty as { name: string }).name);
    const seen = new Set<string>();
    while (stack.length) {
      const n = stack.pop()!;
      if (n === d.name) throw new WirePackError(`${d.name}: contains itself through required fields only (use ? or [])`);
      if (seen.has(n)) continue;
      seen.add(n);
      for (const f of byName.get(n)!.fields) if (f.ty.k === "msg") stack.push(f.ty.name);
    }
  }
  // build the codecs
  const out: Record<string, Message<any>> = {};
  const codecOf = (t: Ty): Codec<unknown> => {
    switch (t.k) {
      case "prim":
        return PRIMS[t.name];
      case "msg":
        return out[t.name];
      case "opt":
        return optional(codecOf(t.t));
      case "list":
        return list(codecOf(t.t));
    }
  };
  for (const d of defs) {
    out[d.name] = message(d.name, () => d.fields.map((f) => [f.num, f.name, codecOf(f.ty)] as FieldDef));
  }
  return out;
}
