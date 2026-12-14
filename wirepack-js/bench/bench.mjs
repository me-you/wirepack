// Size and speed on Node.js (music API samples)
// Needs: npm run build (the samples are in benchmarks/samples)
import fs from "node:fs";
import zlib from "node:zlib";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { encode as mpEncode, decode as mpDecode } from "@msgpack/msgpack";
import protobuf from "protobufjs";
import { encode, decode } from "../dist/index.js";
import { initWasm } from "../dist/wasm.js";
import * as music from "../test/gen/music.js";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../..");
const samples = path.join(repo, "benchmarks/samples");
const pb = protobuf.parse(fs.readFileSync(path.join(here, "music.proto"), "utf8"), { keepCase: true }).root;
const wp = await initWasm();
const ws = wp.loadSchema(fs.readFileSync(path.join(repo, "wirepack/tests/data/music.wpsc"), "utf8"));
const te = new TextEncoder(), td = new TextDecoder();
const hasZstd = typeof zlib.zstdCompressSync === "function";

function time(f) {
  for (let i = 0; i < 3; i++) f();
  let iters = 1;
  for (;;) {
    const t = performance.now();
    for (let i = 0; i < iters; i++) f();
    if (performance.now() - t > 30) break;
    iters *= 2;
  }
  const rounds = [];
  for (let k = 0; k < 7; k++) {
    const t = performance.now();
    for (let i = 0; i < iters; i++) f();
    rounds.push(((performance.now() - t) * 1000) / iters);
  }
  return rounds.sort((a, b) => a - b)[3];
}

const datasets = [
  ["One profile", "profile.json", "UserProfile"],
  ["Track list (20)", "tracks_20.json", "TrackList"],
  ["Track list (100)", "tracks_100.json", "TrackList"],
  ["Track list (1000)", "tracks_1000.json", "TrackList"],
];

const results = [];
for (const [title, file, msg] of datasets) {
  const v = JSON.parse(fs.readFileSync(path.join(samples, file), "utf8"));
  const P = pb.lookupType(msg);
  const formats = [
    ["JSON", () => te.encode(JSON.stringify(v)), (b) => JSON.parse(td.decode(b))],
    ["JSON + gzip", () => zlib.gzipSync(JSON.stringify(v), { level: 6 }), (b) => JSON.parse(zlib.gunzipSync(b).toString())],
    ["JSON + brotli", () => zlib.brotliCompressSync(JSON.stringify(v), { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 5 } }),
      (b) => JSON.parse(zlib.brotliDecompressSync(b).toString())],
    ["MessagePack", () => mpEncode(v), (b) => mpDecode(b)],
    ["Protobuf (protobufjs)", () => P.encode(v).finish(), (b) => P.decode(b)],
    ["WirePack Dynamic (JS)", () => encode(v), (b) => decode(b)],
    ["WirePack Schema (JS, generated code)", () => music[msg].encode(v), (b) => music[msg].decode(b)],
    ["WirePack Dynamic (WASM)", () => wp.encode(v), (b) => wp.decode(b)],
    ["WirePack Schema (WASM)", () => ws.encode(msg, v), (b) => ws.decode(msg, b)],
  ];
  if (hasZstd) {
    formats.push(["WirePack Schema (JS) + zstd", () => zlib.zstdCompressSync(music[msg].encode(v)), (b) => music[msg].decode(new Uint8Array(zlib.zstdDecompressSync(b)))]);
  }
  const rows = [];
  for (const [name, enc, dec] of formats) {
    const b = enc();
    dec(b);
    rows.push({ name, size: b.length, enc: time(enc), dec: time(() => dec(b)) });
  }
  results.push({ title, rows });
  const j = rows[0].size;
  console.log(`\n### ${title} (JSON ${j} B)\n`);
  console.log("| Format | Size (B) | vs JSON | Encode (µs) | Decode (µs) |");
  console.log("|---|---:|---:|---:|---:|");
  for (const r of rows) console.log(`| ${r.name} | ${r.size} | ${((r.size / j) * 100).toFixed(1)}% | ${r.enc.toFixed(1)} | ${r.dec.toFixed(1)} |`);
}

// Direct conversion from and to JSON text (converting JSON API responses to WirePack on servers or at the edge)
console.log("\n### JSON text <-> WirePack (without building JavaScript objects)\n");
console.log("| Data | JS: JSON.parse -> encode | WASM: encodeJson | JS: decode -> JSON.stringify | WASM: decodeToJson |");
console.log("|---|---:|---:|---:|---:|");
const transcode = [];
for (const [title, file] of datasets) {
  const text = fs.readFileSync(path.join(samples, file), "utf8");
  const b = encode(JSON.parse(text));
  const r = {
    title,
    jsEnc: time(() => encode(JSON.parse(text))),
    wasmEnc: time(() => wp.encodeJson(text)),
    jsDec: time(() => JSON.stringify(decode(b))),
    wasmDec: time(() => wp.decodeToJson(b)),
  };
  transcode.push(r);
  console.log(`| ${title} | ${r.jsEnc.toFixed(1)} µs | ${r.wasmEnc.toFixed(1)} µs | ${r.jsDec.toFixed(1)} µs | ${r.wasmDec.toFixed(1)} µs |`);
}
