// Interoperability tests: Rust <-> JavaScript <-> WebAssembly
// Needs: `cargo build --release` in ../wirepack (target/release/wirepack) and `npm run build` (dist/, dist/wirepack.wasm)
import { test } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { encode, decode, loadSchema, KeyDict, WirePackError } from "../dist/index.js";
import { initWasm } from "../dist/wasm.js";
import * as music from "./gen/music.js";

const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const root = path.join(repo, "wirepack");
const CLI = path.join(root, "target/release/wirepack");
const SCHEMA_PATH = path.join(root, "tests/data/music.wpsc");
const schemaText = fs.readFileSync(SCHEMA_PATH, "utf8");
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "wirepack-test-"));

function rust(args, input) {
  const inFile = path.join(tmp, "in");
  const outFile = path.join(tmp, "out");
  fs.writeFileSync(inFile, input);
  execFileSync(CLI, [...args, inFile, "-o", outFile]);
  return new Uint8Array(fs.readFileSync(outFile));
}
const rustEncode = (json, schemaArgs = []) => rust(["encode", ...schemaArgs], json);
const rustDecode = (bytes, schemaArgs = []) => JSON.parse(Buffer.from(rust(["decode", ...schemaArgs], bytes)).toString("utf8"));
const S = (m) => ["--schema", SCHEMA_PATH, "--message", m];

// Rust's serde_json::Value sorts keys, so sort them before comparing
const sortKeys = (x) =>
  Array.isArray(x) ? x.map(sortKeys) : x && typeof x === "object" ? Object.fromEntries(Object.keys(x).sort().map((k) => [k, sortKeys(x[k])])) : x;
const eqBytes = (a, b) => Buffer.compare(Buffer.from(a), Buffer.from(b)) === 0;

// ---------- random JSON ----------
function rng(seed) {
  let s = seed >>> 0 || 1;
  return () => ((s ^= s << 13), (s ^= s >>> 17), (s ^= s << 5), (s >>> 0) / 4294967296);
}
const WORDS = ["a", "ab", "東京", "😀x", "https://cdn.example.com/img/1001.jpg", "https://cdn.example.com/img/1002.jpg",
  "2026-12-06T12:00:00Z", "2026-12-07T01:02:03Z", "2026-12-06T12:00:00.123Z", "0", "007", "x".repeat(40), "", "null"];
function randValue(r, depth = 0) {
  const t = r();
  if (depth > 3 || t < 0.25) {
    const u = r();
    if (u < 0.1) return null;
    if (u < 0.2) return r() < 0.5;
    if (u < 0.45) return Math.floor((r() - 0.5) * 2 ** (r() * 52));
    if (u < 0.6) return Math.round((r() - 0.5) * 1e4) / 10 ** Math.floor(r() * 4);
    if (u < 0.65) return (r() - 0.5) * 1e300;
    return WORDS[Math.floor(r() * WORDS.length)];
  }
  if (t < 0.55) {
    // arrays of same-shaped objects (become tables)
    const keys = ["id", "name", "score", "tags", "when", "opt"].filter(() => r() < 0.7);
    return Array.from({ length: Math.floor(r() * 6) }, () =>
      Object.fromEntries(keys.map((k) => [k, randValue(r, depth + 1)])),
    );
  }
  if (t < 0.75) return Array.from({ length: Math.floor(r() * 5) }, () => randValue(r, depth + 1));
  const o = {};
  for (let i = Math.floor(r() * 6); i > 0; i--) o["k" + Math.floor(r() * 20)] = randValue(r, depth + 1);
  return o;
}

const samples = {
  profile: JSON.parse(fs.readFileSync(path.join(repo, "benchmarks/samples/profile.json"), "utf8")),
  tracks: JSON.parse(fs.readFileSync(path.join(repo, "benchmarks/samples/tracks_100.json"), "utf8")),
};

test("Dynamic: JS and Rust produce the same bytes and decode each other", () => {
  const r = rng(42);
  const cases = [samples.profile, samples.tracks];
  for (let i = 0; i < 150; i++) cases.push(sortKeys(randValue(r)));
  for (const v0 of cases) {
    const v = sortKeys(v0);
    const json = JSON.stringify(v);
    const fromJs = encode(v);
    const fromRust = rustEncode(json);
    assert.ok(eqBytes(fromJs, fromRust), `bytes differ for ${json.slice(0, 200)}`);
    assert.deepEqual(decode(fromRust), JSON.parse(json));
    // Rust may write 1 and 1.0 differently, so compare through JSON
    assert.deepEqual(rustDecode(fromJs), JSON.parse(json));
  }
});

test("Dynamic: WASM produces the same bytes", async () => {
  const wp = await initWasm();
  for (const v of [samples.profile, samples.tracks, sortKeys(randValue(rng(7)))]) {
    const b = wp.encode(sortKeys(v));
    assert.ok(eqBytes(b, encode(sortKeys(v))));
    assert.deepEqual(wp.decode(b), JSON.parse(JSON.stringify(sortKeys(v))));
  }
});

test("Schema: generated code, run-time schema, WASM and Rust all produce the same bytes", async () => {
  const wp = await initWasm();
  const ws = wp.loadSchema(schemaText);
  const rt = loadSchema(schemaText);
  for (const [msg, v] of [["UserProfile", samples.profile], ["TrackList", samples.tracks]]) {
    const a = music[msg].encode(v);
    const b = rt[msg].encode(v);
    const c = ws.encode(msg, v);
    const d = rustEncode(JSON.stringify(v), S(msg));
    assert.ok(eqBytes(a, b) && eqBytes(a, c) && eqBytes(a, d), `${msg}: bytes differ`);
    assert.deepEqual(sortKeys(music[msg].decode(d)), sortKeys(v));
    assert.deepEqual(sortKeys(ws.decode(msg, a)), sortKeys(v));
    assert.deepEqual(sortKeys(rustDecode(a, S(msg))), sortKeys(v));
  }
  // recursive structure
  const tree = { id: 1, body: "parent", parent: { id: 0, body: "ancestor", parent: null, replies: [] },
    replies: [{ id: 2, body: "child", parent: null, replies: [{ id: 3, body: "grandchild", parent: null, replies: [] }] }] };
  const tb = music.Comment.encode(tree);
  assert.ok(eqBytes(tb, rustEncode(JSON.stringify(tree), S("Comment"))));
  assert.deepEqual(music.Comment.decode(tb), tree);
});

test("Schema: fields can be added and removed (schema evolution)", () => {
  const v1 = loadSchema("message U { id: i64 = 1; name: string = 2; }").U;
  const v2 = loadSchema("message U { id: i64 = 1; email: string = 3; tags: [string] = 4; }").U;
  assert.deepEqual(v2.decode(v1.encode({ id: 5, name: "a" })), { id: 5, email: "", tags: [] });
  assert.deepEqual(v1.decode(v2.encode({ id: 6, email: "x@y", tags: ["t"] })), { id: 6, name: "" });
});

test("64-bit integers round-trip as bigint", () => {
  const big = { a: 2n ** 62n, b: -(2n ** 63n), c: 2n ** 64n - 1n, d: 9007199254740993n, small: 5n };
  const back = decode(encode(big));
  assert.deepEqual(back, { a: 2n ** 62n, b: -(2n ** 63n), c: 2n ** 64n - 1n, d: 9007199254740993n, small: 5 });
  const s = loadSchema("message M { x: i64 = 1; y: u64 = 2; z: [i64] = 3; }").M;
  const m = { x: -(2n ** 63n), y: 2n ** 64n - 1n, z: [1, 2n ** 60n, -3] };
  assert.deepEqual(s.decode(s.encode(m)), { x: -(2n ** 63n), y: 2n ** 64n - 1n, z: [1, 2n ** 60n, -3] });
  // Rust reads them correctly too (as JSON numbers)
  const json = Buffer.from(rust(["decode", ...S("TrackList")], music.TrackList.encode({ total: 2n ** 62n, items: [] }))).toString();
  assert.match(json, /"total":4611686018427387904/);
});

test("a shared key dictionary makes payloads smaller", () => {
  const dict = new KeyDict(Object.keys(samples.profile));
  const a = encode(samples.profile), b = encode(samples.profile, { dict });
  assert.ok(b.length < a.length);
  assert.deepEqual(decode(b, { dict }), samples.profile);
});

test("corrupt data throws WirePackError and never crashes or hangs", async () => {
  const wp = await initWasm();
  const goods = [encode(samples.tracks), music.TrackList.encode(samples.tracks)];
  const r = rng(99);
  let n = 0;
  for (const good of goods) {
    for (let i = 0; i < 3000; i++) {
      const b = good.slice(0, Math.floor(r() * good.length) + 1);
      for (let k = 0; k < 3; k++) b[Math.floor(r() * b.length)] = Math.floor(r() * 256);
      for (const f of [() => decode(b), () => music.TrackList.decode(b)]) {
        try {
          f();
        } catch (e) {
          assert.ok(e instanceof WirePackError, `unexpected error: ${e}`);
          n++;
        }
      }
      try {
        wp.decode(b);
      } catch (e) {
        assert.ok(e instanceof WirePackError || e instanceof SyntaxError, `wasm: ${e}`);
      }
    }
  }
  assert.ok(n > 0);
});

// ---------- decoder test vectors shared by every implementation ----------

const vectors = JSON.parse(fs.readFileSync(path.join(root, "tests/data/vectors.json"), "utf8"));
const fromHex = (h) => Uint8Array.from(h.match(/../g) ?? [], (x) => parseInt(x, 16));
function vectorInput(v) {
  const parts = [fromHex(v.hex)];
  if (v.repeat) {
    const unit = fromHex(v.repeat.hex);
    const rep = new Uint8Array(unit.length * v.repeat.count);
    for (let i = 0; i < v.repeat.count; i++) rep.set(unit, i * unit.length);
    parts.push(rep);
  }
  if (v.suffix) parts.push(fromHex(v.suffix));
  return Uint8Array.from(Buffer.concat(parts));
}

test("decoder vectors: accepted inputs (JS and WASM)", async () => {
  const wp = await initWasm();
  for (const v of vectors.accept) {
    const b = vectorInput(v);
    for (const [who, dec] of [["js", decode], ["wasm", (x) => wp.decode(x)]]) {
      const got = dec(b);
      if ("json" in v) assert.deepEqual(got, v.json, `${who} ${v.name}`);
      // WASM goes through JSON text, so integers beyond 2^53 lose precision there
      if ("int" in v && who === "js") assert.equal(String(got), v.int, `${who} ${v.name}`);
    }
  }
});

test("decoder vectors: rejected inputs throw WirePackError (JS and WASM)", async () => {
  const wp = await initWasm();
  for (const v of vectors.reject) {
    const b = vectorInput(v);
    assert.throws(() => decode(b), WirePackError, `js ${v.name}`);
    assert.throws(() => wp.decode(b), WirePackError, `wasm ${v.name}`);
  }
});

test("decode limits can be changed per call", () => {
  const b = fromHex("020ae80700"); // 1000 empty objects
  assert.throws(() => decode(b, { limits: { maxElements: 999 } }), /too many elements/);
  assert.equal(decode(b, { limits: { maxElements: 1000 } }).length, 1000);
  const deep = fromHex("0271717191"); // [[[1]]]
  assert.throws(() => decode(deep, { limits: { maxDepth: 2 } }), /nesting too deep/);
  assert.deepEqual(decode(deep, { limits: { maxDepth: 3 } }), [[[1]]]);
  // String and key bytes: 100 rows of the key "abcd" and 100 two-byte values = 600 bytes
  const rows = encode(Array.from({ length: 100 }, (_, i) => ({ abcd: String(i % 10).repeat(2) })));
  assert.throws(() => decode(rows, { limits: { maxBytes: 599 } }), /too many string bytes/);
  assert.equal(decode(rows, { limits: { maxBytes: 600 } }).length, 100);
  // A recursive schema message shares the depth with the parsers of its nested fields
  let c = { id: 0, body: "", parent: null, replies: [] };
  for (let i = 1; i < 200; i++) c = { id: i, body: "", parent: null, replies: [c] };
  const sb = music.Comment.encode(c);
  assert.throws(() => music.Comment.decode(sb), /nesting too deep/);
  assert.equal(music.Comment.decode(sb, { maxDepth: 1000 }).id, 199);
});

test("WirePack Schema: single values and filled-in defaults count against the limits", () => {
  const One = loadSchema("message One { name: string = 1; }").One;
  // A single string: 3 bytes
  const b = One.encode({ name: "abc" });
  assert.throws(() => One.decode(b, { maxBytes: 2 }), /too many string bytes/);
  assert.deepEqual(One.decode(b, { maxBytes: 3 }), { name: "abc" });
  // A single timestamp is stored as an integer and rebuilt with its formatted length
  const ts = "2026-12-13T12:00:00.123Z";
  const tb = One.encode({ name: ts });
  assert.throws(() => One.decode(tb, { maxBytes: ts.length - 1 }), /too many string bytes/);
  assert.deepEqual(One.decode(tb, { maxBytes: ts.length }), { name: ts });
  // An old empty message read with a schema that added a required message field
  const oldB = loadSchema("message Outer { }").Outer.encode({});
  const Outer = loadSchema("message Inner { name: string = 1; } message Outer { inner: Inner = 1; }").Outer;
  assert.throws(() => Outer.decode(oldB, { maxDepth: 1 }), /nesting too deep/);
  assert.throws(() => Outer.decode(oldB, { maxElements: 1 }), /too many elements/);
  // Field names come from the schema, not the input: they are not counted as string bytes
  assert.deepEqual(Outer.decode(oldB, { maxDepth: 2, maxElements: 2, maxBytes: 0 }), { inner: { name: "" } });
  // A message row counts as one value; scalar values inside it do not count separately, so omitted
  // (0, 0.0, "") and written values count the same
  const Num = loadSchema("message Num { n: i32 = 1; x: f64 = 2; s: string = 3; }").Num;
  for (const v of [{ n: 0, x: 0, s: "" }, { n: 1, x: 1.5, s: "" }]) assert.deepEqual(Num.decode(Num.encode(v), { maxElements: 1 }), v);
  const Rows = loadSchema("message Num { n: i32 = 1; x: f64 = 2; s: string = 3; } message Rows { rows: [Num] = 1; }").Rows;
  const full = { rows: Array.from({ length: 10 }, (_, i) => ({ n: i, x: i + 0.5, s: "s" + i })) };
  const zero = { rows: Array.from({ length: 10 }, () => ({ n: 0, x: 0, s: "" })) };
  for (const v of [full, zero]) {
    // 1 (Rows) + 10 (list elements) + 10 (Num rows), as in Rust
    assert.deepEqual(Rows.decode(Rows.encode(v), { maxElements: 21 }), v);
    assert.throws(() => Rows.decode(Rows.encode(v), { maxElements: 20 }), /too many elements/);
  }
});

test("a leading U+FEFF is part of a string (keys, values, columns, dictionaries, streams)", async () => {
  const { StreamEncoder, StreamDecoder } = await import("../dist/index.js");
  const v = {
    "\uFEFFkey": "\uFEFF",
    list: ["\uFEFFa", "\uFEFFb", "\uFEFFa", "\uFEFFa"],
    long: "\uFEFF" + "x".repeat(100),
    rows: [{ s: "\uFEFFpre-1" }, { s: "\uFEFFpre-2" }, { s: "\uFEFFpre-3" }],
  };
  assert.deepEqual(decode(encode(v)), v);
  assert.deepEqual(rustDecode(encode(v)), v);
  assert.deepEqual(decode(rustEncode(JSON.stringify(v))), v);
  const se = new StreamEncoder(), sd = new StreamDecoder();
  sd.push(se.encode(v));
  sd.push(se.encode(v));
  assert.deepEqual(sd.next(), v);
  assert.deepEqual(sd.next(), v);
});

// ---------- canonical form ----------

const rustCanonical = (json) => rust(["encode", "--canonical"], json);

/** Rebuilds a value with its keys in a random order (integer-like keys still enumerate first in JS) */
function shuffleKeys(x, r) {
  if (Array.isArray(x)) return x.map((y) => shuffleKeys(y, r));
  if (x && typeof x === "object") {
    const ks = Object.keys(x);
    for (let i = ks.length - 1; i > 0; i--) {
      const j = Math.floor(r() * (i + 1));
      [ks[i], ks[j]] = [ks[j], ks[i]];
    }
    return Object.fromEntries(ks.map((k) => [k, shuffleKeys(x[k], r)]));
  }
  return x;
}

test("canonical: JS, WASM and Rust write the same bytes whatever the key order", async () => {
  const wp = await initWasm();
  const r = rng(2026);
  const tricky = {
    b: 1, a: 2, "10": 3, "9": 4, "": 5, "\u00e9": 6, "\uffff": 7, "\u{1F600}": 8, Z: 9, z: [1.5, 2, -0],
    rows: [{ y: 1, x: "a" }, { x: "b", y: 2 }, { y: 3, x: "c" }],
    sparse: [{ q: 1 }, { p: 2 }, { q: 3, p: 4 }],
    ids: Object.fromEntries(Array.from({ length: 20 }, (_, i) => [String(1000 - i * 7), { n: i, ok: i % 2 === 0 }])),
  };
  const cases = [tricky, samples.profile, samples.tracks];
  for (let i = 0; i < 100; i++) cases.push(randValue(r));
  for (const v of cases) {
    const json = JSON.stringify(v);
    const mine = encode(v, { canonical: true });
    assert.ok(eqBytes(mine, rustCanonical(json)), `canonical bytes differ for ${json.slice(0, 200)}`);
    // The key order of the input does not matter
    assert.ok(eqBytes(encode(shuffleKeys(v, r), { canonical: true }), mine));
    // The WebAssembly build writes the same canonical bytes
    assert.ok(eqBytes(wp.encode(shuffleKeys(v, r), { canonical: true }), mine), `wasm canonical differs for ${json.slice(0, 200)}`);
    assert.ok(eqBytes(wp.encodeJson(json, { canonical: true }), mine));
    assert.deepEqual(decode(mine), JSON.parse(json));
  }
});

test("canonical: integral decimals are integers (Rust 1.0 and 1 give the same bytes)", async () => {
  assert.ok(eqBytes(rustCanonical("[1.0, 2.5, -0.0, 3]"), rustCanonical("[1, 2.5, 0, 3]")));
  assert.ok(eqBytes(rustCanonical('{"a": 1.0}'), encode({ a: 1 }, { canonical: true })));
  // Beyond 2^53 a decimal stays a decimal (a JS number cannot tell 2^60 from 2^60 + 1)
  assert.ok(!eqBytes(rustCanonical("1152921504606846976.0"), rustCanonical("1152921504606846976")));
  assert.ok(eqBytes(rustCanonical("1152921504606846976.0"), encode(2 ** 60, { canonical: true })));
  assert.ok(eqBytes(rustCanonical("1152921504606846976"), encode(2n ** 60n, { canonical: true })));
  // JSON text cannot carry that difference, so the WebAssembly build refuses it in canonical mode
  const wp = await initWasm();
  assert.throws(() => wp.encode({ big: 2 ** 60 }, { canonical: true }), WirePackError);
  assert.ok(eqBytes(wp.encode({ a: 1e21, b: 2 ** 53 - 1 }, { canonical: true }), encode({ a: 1e21, b: 2 ** 53 - 1 }, { canonical: true })));
});

test("-0 is treated as 0 (like JSON.stringify; same bytes as Rust)", () => {
  const v = { a: [-0, 0, 0.5], b: -0, c: [[-0, 1.25], [2, -0]] };
  const json = JSON.stringify(v);
  assert.ok(eqBytes(encode(v), rustEncode(json)));
  assert.ok(Object.is(decode(encode(-0)), 0));
  const s = loadSchema("message M { x: f64 = 1; ys: [f64] = 2; }").M;
  assert.ok(eqBytes(s.encode({ x: -0, ys: [-0, 0.25] }), s.encode({ x: 0, ys: [0, 0.25] })));
});

test("rows with keys in different orders still form a table (decoded in the order of the first row)", () => {
  const rows = [{ a: 1, b: "x" }, { b: "y", a: 2 }, { a: 3, b: "z" }];
  const same = [{ a: 1, b: "x" }, { a: 2, b: "y" }, { a: 3, b: "z" }];
  assert.ok(eqBytes(encode(rows), encode(same)));
  assert.deepEqual(decode(encode(rows)), same);
  assert.ok(eqBytes(encode(rows), rustEncode(JSON.stringify(rows))));
  // a different set of keys does not form a table
  const diff = [{ a: 1, b: 2 }, { a: 1, c: 2 }];
  assert.deepEqual(decode(encode(diff)), diff);
});

test("error messages", () => {
  assert.throws(() => music.Track.encode({ id: "x" }), /Track.id: .*expected an integer/);
  assert.throws(() => loadSchema("message A { a: A = 1; }"), /contains itself/);
  assert.throws(() => encode({ x: NaN }), WirePackError);
});

test("Stream: JS and Rust produce the same bytes and decode each other, in pieces of any size", async () => {
  const { StreamEncoder, StreamDecoder, readStream } = await import("../dist/index.js");
  const r = rng(11);
  const chunks = [{ type: "message_start", message: { id: "msg_01", role: "assistant", model: "m" } }];
  for (let i = 0; i < 300; i++) {
    chunks.push({ type: "content_block_delta", index: 0, delta: { type: "text_delta", text: `w${Math.floor(r() * 50)} ` } });
    if (i % 37 === 0) chunks.push(sortKeys(randValue(r)));
  }
  chunks.push({ type: "message_stop" });
  const sorted = chunks.map(sortKeys);
  const enc = new StreamEncoder();
  const parts = sorted.map((c) => enc.encode(c));
  parts.push(enc.end());
  const mine = Buffer.concat(parts);
  const rustBytes = rust(["encode", "--stream"], sorted.map((c) => JSON.stringify(c)).join("\n") + "\n");
  assert.deepEqual(new Uint8Array(mine), rustBytes);
  const back = Buffer.from(rust(["decode", "--stream"], mine)).toString("utf8").trim().split("\n").map((l) => JSON.parse(l));
  assert.deepEqual(back, JSON.parse(JSON.stringify(sorted)));
  for (const step of [1, 3, 64, 100000]) {
    const dec = new StreamDecoder();
    const got = [];
    for (let i = 0; i < mine.length; i += step) {
      dec.push(new Uint8Array(mine.subarray(i, i + step)));
      for (let v = dec.next(); v !== undefined; v = dec.next()) got.push(v);
    }
    assert.ok(dec.ended);
    assert.deepEqual(JSON.parse(JSON.stringify(got)), JSON.parse(JSON.stringify(sorted)));
  }
  const body = new ReadableStream({ start(c) { for (let i = 0; i < mine.length; i += 50) c.enqueue(new Uint8Array(mine.subarray(i, i + 50))); c.close(); } });
  const got = [];
  for await (const v of readStream(body)) got.push(v);
  assert.equal(got.length, sorted.length);
  // later text deltas are small
  assert.ok(parts[5].length < 20, `delta frame ${parts[5].length} B`);
});
