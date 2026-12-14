// Compares JSON / MessagePack / CBOR / Protocol Buffers / WirePack on many datasets (Node.js)
// Needs: npm run build, node bench/datasets.mjs, and the real-world data (benchmarks/data/fetch_real.sh)
import fs from "node:fs";
import zlib from "node:zlib";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { encode as mpEncode, decode as mpDecode } from "@msgpack/msgpack";
import { Packr } from "msgpackr";
import { encode as cborEncode, decode as cborDecode } from "cbor-x";
import protobuf from "protobufjs";
import { encode, decode, loadSchema } from "../dist/index.js";
import { initWasm } from "../dist/wasm.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const dataDir = path.resolve(here, "../../benchmarks/data");
const only = process.argv[2] ? new RegExp(process.argv[2]) : null;
// SIZES_ONLY=1: measure sizes and round trips only (no timing); used to add rows to existing results
const sizesOnly = process.env.SIZES_ONLY === "1";

const te = new TextEncoder(), td = new TextDecoder();
const packr = new Packr({ useRecords: true });
const gz = (b) => zlib.gzipSync(b, { level: 6 });
const br = (b) => zlib.brotliCompressSync(b, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 5 } });
const zs = (b) => zlib.zstdCompressSync(b, { params: { [zlib.constants.ZSTD_c_compressionLevel]: 3 } });
const u8 = (b) => new Uint8Array(b.buffer, b.byteOffset, b.byteLength);
const unbr = (b) => u8(zlib.brotliDecompressSync(b));
const wasm = await initWasm();

function time(f, budgetMs = 30) {
  f();
  let iters = 1;
  for (;;) {
    const t = performance.now();
    for (let i = 0; i < iters; i++) f();
    const el = performance.now() - t;
    if (el > budgetMs) break;
    iters *= el < budgetMs / 8 ? 4 : 2;
  }
  const rounds = [];
  for (let k = 0; k < 5; k++) {
    const t = performance.now();
    for (let i = 0; i < iters; i++) f();
    rounds.push(((performance.now() - t) * 1000) / iters);
  }
  return rounds.sort((a, b) => a - b)[2];
}

// For comparison, align key order and nulls (WirePack Schema fills missing fields with null)
const canon = (x) =>
  typeof x === "bigint" ? Number(x)
  : Array.isArray(x) ? x.map(canon)
  : x && typeof x === "object" ? Object.fromEntries(Object.keys(x).sort().filter((k) => x[k] !== null).map((k) => [k, canon(x[k])]))
  : x;
const same = (a, b) => JSON.stringify(canon(a)) === JSON.stringify(canon(b));

// Protocol Buffers (proto3) cannot tell a default value (0, "", false, empty list) from a missing field,
// and decodes into its own objects. Compare semantically: defaults and nulls count as missing.
function pbNorm(x) {
  if (x === null || x === undefined || x === 0 || x === false || x === "" || x === 0n) return undefined;
  if (typeof x === "bigint") return Number(x);
  if (Array.isArray(x)) return x.length ? x.map(pbElem) : undefined;
  if (typeof x === "object") {
    const o = {};
    for (const k of Object.keys(x).sort()) {
      const v = pbNorm(x[k]);
      if (v !== undefined) o[k] = v;
    }
    return Object.keys(o).length ? o : undefined;
  }
  return x;
}
// Elements of a repeated field are always present (an all-default message is {})
const pbElem = (x) => (typeof x === "bigint" ? Number(x) : x && typeof x === "object" && !Array.isArray(x) ? pbNorm(x) ?? {} : x);
const pbSame = (P, decoded, original) =>
  JSON.stringify(pbNorm(P.toObject(decoded, { longs: Number, enums: String })) ?? {}) === JSON.stringify(pbNorm(original) ?? {});

// ---------- datasets ----------
const datasets = [];
const realTitles = JSON.parse(fs.readFileSync(path.join(dataDir, "titles.json"), "utf8"));
for (const d of JSON.parse(fs.readFileSync(path.join(dataDir, "synth/index.json"), "utf8"))) {
  const base = path.join(dataDir, "synth", d.name);
  const wpsc = fs.readFileSync(base + ".wpsc", "utf8");
  datasets.push({
    kind: "synth", name: d.name, title: d.title, top: d.top, stream: !!d.stream,
    text: fs.readFileSync(base + (d.stream ? ".jsonl" : ".json"), "utf8"),
    schema: loadSchema(wpsc)[d.top],
    wasmSchema: wasm.loadSchema(wpsc),
    proto: protobuf.parse(fs.readFileSync(base + ".proto", "utf8"), { keepCase: true }).root.lookupType(d.top),
  });
}
for (const [stem, title] of Object.entries(realTitles)) {
  const f = fs.existsSync(path.join(dataDir, "real", stem + ".ndjson")) ? stem + ".ndjson" : stem + ".json";
  const p = path.join(dataDir, "real", f);
  if (!fs.existsSync(p)) continue;
  let text = fs.readFileSync(p, "utf8");
  if (f.endsWith(".ndjson")) text = "[" + text.trim().split("\n").join(",") + "]";
  const name = f.replace(/\.n?d?json$/, "");
  const d = { kind: "real", name, title, text };
  // If an inferred schema exists (wirepack generate --infer), measure the schema formats too. Arrays at the root are wrapped as { items }
  const schemaPath = path.join(dataDir, "realschema", name + ".wpsc");
  if (fs.existsSync(schemaPath)) {
    const wpsc = fs.readFileSync(schemaPath, "utf8");
    d.top = "Root";
    d.schema = loadSchema(wpsc).Root;
    d.wasmSchema = wasm.loadSchema(wpsc);
    d.wrap = text.trimStart().startsWith("[");
    const protoPath = path.join(dataDir, "realschema", name + ".proto");
    if (fs.existsSync(protoPath)) d.proto = protobuf.parse(fs.readFileSync(protoPath, "utf8"), { keepCase: true }).root.lookupType("Root");
  }
  datasets.push(d);
}

// ---------- measurement ----------
const results = [];
for (const d of datasets) {
  if (only && !only.test(d.name)) continue;
  // stream: one message per line. Each is encoded separately; sizes are summed and times cover all messages
  const msgs = d.stream ? d.text.trim().split("\n").map((l) => JSON.parse(l)) : [JSON.parse(d.text)];
  const big = d.text.length > 1e6;
  const budget = big ? 200 : 30;
  // [name, schema, encode one, decode one]
  const one = [
    ["JSON", "no", (v) => te.encode(JSON.stringify(v)), (b) => JSON.parse(td.decode(b))],
    ["JSON + gzip", "no", (v) => gz(JSON.stringify(v)), (b) => JSON.parse(zlib.gunzipSync(b).toString())],
    ["JSON + brotli", "no", (v) => br(JSON.stringify(v)), (b) => JSON.parse(zlib.brotliDecompressSync(b).toString())],
    ["JSON + zstd", "no", (v) => zs(JSON.stringify(v)), (b) => JSON.parse(zlib.zstdDecompressSync(b).toString())],
    ["MessagePack", "no", (v) => mpEncode(v), (b) => mpDecode(b)],
    ["MessagePack (records)", "no", (v) => packr.pack(v), (b) => packr.unpack(b)],
    // Every format with the same compressors, so formats are also compared under equal compression
    ["MessagePack + gzip", "no", (v) => gz(mpEncode(v)), (b) => mpDecode(zlib.gunzipSync(b))],
    ["MessagePack + brotli", "no", (v) => br(mpEncode(v)), (b) => mpDecode(unbr(b))],
    ["MessagePack + zstd", "no", (v) => zs(mpEncode(v)), (b) => mpDecode(u8(zlib.zstdDecompressSync(b)))],
    ["MessagePack (records) + gzip", "no", (v) => gz(packr.pack(v)), (b) => packr.unpack(zlib.gunzipSync(b))],
    ["MessagePack (records) + brotli", "no", (v) => br(packr.pack(v)), (b) => packr.unpack(unbr(b))],
    ["MessagePack (records) + zstd", "no", (v) => zs(packr.pack(v)), (b) => packr.unpack(u8(zlib.zstdDecompressSync(b)))],
    ["CBOR", "no", (v) => cborEncode(v), (b) => cborDecode(b)],
    ["CBOR + gzip", "no", (v) => gz(cborEncode(v)), (b) => cborDecode(zlib.gunzipSync(b))],
    ["CBOR + brotli", "no", (v) => br(cborEncode(v)), (b) => cborDecode(unbr(b))],
    ["CBOR + zstd", "no", (v) => zs(cborEncode(v)), (b) => cborDecode(u8(zlib.zstdDecompressSync(b)))],
    ["WirePack Dynamic", "no", (v) => encode(v), (b) => decode(b)],
    ["WirePack Dynamic + gzip", "no", (v) => gz(encode(v)), (b) => decode(u8(zlib.gunzipSync(b)))],
    ["WirePack Dynamic + zstd", "no", (v) => zs(encode(v)), (b) => decode(u8(zlib.zstdDecompressSync(b)))],
    ["WirePack Dynamic + brotli", "no", (v) => br(encode(v)), (b) => decode(unbr(b))],
    ["WirePack Dynamic (WASM)", "no", (v) => wasm.encode(v), (b) => wasm.decode(b)],
  ];
  if (d.proto) {
    const P = d.proto;
    const w = d.wrap ? (v) => ({ items: v }) : (v) => v;
    one.push(
      ["Protobuf", "yes", (v) => P.encode(w(v)).finish(), (b) => P.decode(b)],
      ["Protobuf + gzip (gRPC)", "yes", (v) => gz(P.encode(w(v)).finish()), (b) => P.decode(zlib.gunzipSync(b))],
      ["Protobuf + brotli", "yes", (v) => br(P.encode(w(v)).finish()), (b) => P.decode(unbr(b))],
      ["Protobuf + zstd", "yes", (v) => zs(P.encode(w(v)).finish()), (b) => P.decode(u8(zlib.zstdDecompressSync(b)))],
    );
  }
  if (d.schema) {
    const S = d.schema, W = d.wasmSchema, top = d.top;
    const w = d.wrap ? (v) => ({ items: v }) : (v) => v;
    const uw = d.wrap ? (v) => v.items : (v) => v;
    one.push(
      ["WirePack Schema", "yes", (v) => S.encode(w(v)), (b) => uw(S.decode(b))],
      ["WirePack Schema + gzip", "yes", (v) => gz(S.encode(w(v))), (b) => uw(S.decode(u8(zlib.gunzipSync(b))))],
      ["WirePack Schema + zstd", "yes", (v) => zs(S.encode(w(v))), (b) => uw(S.decode(u8(zlib.zstdDecompressSync(b))))],
      ["WirePack Schema + brotli", "yes", (v) => br(S.encode(w(v))), (b) => uw(S.decode(unbr(b)))],
      ["WirePack Schema (WASM)", "yes", (v) => W.encode(top, w(v)), (b) => uw(W.decode(top, b))],
    );
  }
  const fmts = one.map(([name, schema, e1, d1]) => [name, schema, () => msgs.map(e1), (bs) => bs.map(d1)]);
  const rows = [];
  for (const [name, schema, enc, dec] of fmts) {
    let bs;
    try {
      bs = enc();
    } catch (e) {
      rows.push({ name, schema, error: String(e.message || e).slice(0, 100) });
      continue;
    }
    const back = dec(bs);
    // Round-trip check: every format must give back the original data (Protobuf: semantically, see pbSame)
    const wrap = d.wrap ? (v) => ({ items: v }) : (v) => v;
    const ok = name.startsWith("Protobuf")
      ? back.every((x, i) => pbSame(d.proto, x, wrap(msgs[i])))
      : back.every((x, i) => same(x, msgs[i]));
    const size = bs.reduce((a, b) => a + b.length, 0);
    if (sizesOnly) rows.push({ name, schema, size, ok });
    else rows.push({ name, schema, size, ok, enc: time(enc, budget), dec: time(() => dec(bs), budget) });
  }
  const jsonSize = rows[0].size;
  results.push({ kind: d.kind, name: d.name, title: d.title, messages: msgs.length, jsonSize, rows });
  console.log(`\n### ${d.title} (${d.name}、JSON ${(jsonSize / 1024).toFixed(1)} KB)`);
  console.log("| Format | Size | vs JSON | Encode | Decode | Round trip |\n|---|---:|---:|---:|---:|:-:|");
  for (const r of rows) {
    if (r.error) console.log(`| ${r.name} | error: ${r.error} | | | | |`);
    else console.log(`| ${r.name} | ${r.size} | ${((r.size / jsonSize) * 100).toFixed(1)}% | ${r.enc?.toFixed(1) ?? "-"} | ${r.dec?.toFixed(1) ?? "-"} | ${r.ok ? "✓" : "✗"} |`);
  }
}
fs.writeFileSync(path.join(here, `compare_results${only || sizesOnly ? "_partial" : ""}.json`), JSON.stringify({ node: process.version, results }, null, 2));
