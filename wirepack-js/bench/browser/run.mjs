// Client-side measurement in a browser (Chromium)
// Measures the time from fetching until the JavaScript object is ready, under different network and CPU conditions.
// gzip / brotli / zstd are sent as HTTP Content-Encoding and decompressed natively by the browser.
// Needs: npm run build, the benchmark data (benchmarks/data), and Playwright:
//   npm install --no-save playwright && npx playwright install chromium
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";
import { encode as mpEncode } from "@msgpack/msgpack";
import protobuf from "protobufjs";
import { encode, loadSchema } from "../../dist/index.js";
import { chromium } from "playwright";

const here = path.dirname(fileURLToPath(import.meta.url));
const js = path.resolve(here, "../..");
const data = path.resolve(js, "../benchmarks/data");
const gz = (b) => zlib.gzipSync(b, { level: 6 });
const br = (b) => zlib.brotliCompressSync(b, { params: { [zlib.constants.BROTLI_PARAM_QUALITY]: 5 } });
const zs = (b) => zlib.zstdCompressSync(b, { params: { [zlib.constants.ZSTD_c_compressionLevel]: 3 } });

const sets = [
  ["profile", "Small response (one profile)", "synth"],
  ["music_tracks", "Music track list (100)", "synth"],
  ["ec_products", "E-commerce product list (200 items)", "synth"],
  ["news_articles", "Japanese news articles (100)", "synth"],
  ["stock_candles", "Stock candles (1,000 one-minute bars)", "synth"],
  ["nested_graphql", "Deep nesting (GraphQL-like, 5 levels)", "synth"],
  ["twitter", "Real: Twitter search results", "real"],
  ["canada", "Real: Canada borders (coordinates)", "real"],
];
const index = JSON.parse(fs.readFileSync(path.join(data, "synth/index.json"), "utf8"));

// ---------- payloads ----------
const payloads = new Map(); // id -> { body, enc }
const cases = [];
let nid = 0;
const put = (body, enc) => {
  const id = String(nid++);
  payloads.set(id, { body: Buffer.from(body), enc });
  return id;
};
for (const [name, title, kind] of sets) {
  const base = kind === "synth" ? path.join(data, "synth", name) : path.join(data, "real", name);
  const text = fs.readFileSync(base + ".json", "utf8");
  const v = JSON.parse(text);
  const schemaPath = kind === "synth" ? base + ".wpsc" : path.join(data, "realschema", name + ".wpsc");
  const protoPath = kind === "synth" ? base + ".proto" : path.join(data, "realschema", name + ".proto");
  const top = kind === "synth" ? index.find((d) => d.name === name).top : "Root";
  const wrap = Array.isArray(v);
  const sv = wrap ? { items: v } : v;
  const wpsc = fs.existsSync(schemaPath) ? fs.readFileSync(schemaPath, "utf8") : null;
  const proto = fs.existsSync(protoPath) ? fs.readFileSync(protoPath, "utf8") : null;
  const jsonBytes = Buffer.from(JSON.stringify(v));
  const f = [];
  f.push(["JSON (uncompressed)", "json", put(jsonBytes, null)]);
  f.push(["JSON + gzip", "json", put(gz(jsonBytes), "gzip")]);
  f.push(["JSON + brotli", "json", put(br(jsonBytes), "br")]);
  f.push(["JSON + zstd", "json", put(zs(jsonBytes), "zstd")]);
  f.push(["MessagePack + brotli", "msgpack", put(br(mpEncode(v)), "br")]);
  if (proto) {
    const P = protobuf.parse(proto, { keepCase: true }).root.lookupType(top);
    const pb = P.encode(sv).finish();
    f.push(["Protobuf + gzip", "proto", put(gz(pb), "gzip")]);
    f.push(["Protobuf + brotli", "proto", put(br(pb), "br")]);
  }
  const wp = encode(v);
  f.push(["WirePack Dynamic + brotli", "wirepack", put(br(wp), "br")]);
  if (wpsc) {
    const s = loadSchema(wpsc)[top].encode(sv);
    f.push(["WirePack Schema (uncompressed)", "wirepack-s", put(s, null)]);
    f.push(["WirePack Schema + brotli", "wirepack-s", put(br(s), "br")]);
    f.push(["WirePack Schema + zstd", "wirepack-s", put(zs(s), "zstd")]);
  }
  for (const [fname, dec, id] of f) {
    cases.push({ set: name, title, format: fname, dec, id, bytes: payloads.get(id).body.length, wpsc, proto, top, wrap });
  }
}

// ---------- server ----------
const statics = {
  "/": [path.join(here, "page.html"), "text/html"],
};
const server = http.createServer((req, res) => {
  const u = new URL(req.url, "http://x");
  if (u.pathname.startsWith("/p/")) {
    const p = payloads.get(u.pathname.slice(3));
    const h = { "content-type": "application/octet-stream", "cache-control": "no-store", "content-length": p.body.length };
    if (p.enc) h["content-encoding"] = p.enc;
    res.writeHead(200, h);
    return res.end(p.body);
  }
  let file, type;
  if (statics[u.pathname]) [file, type] = statics[u.pathname];
  else if (u.pathname.startsWith("/dist/")) [file, type] = [path.join(js, u.pathname), "text/javascript"];
  else if (u.pathname.startsWith("/msgpack/")) [file, type] = [path.join(js, "node_modules/@msgpack/msgpack/dist.esm", u.pathname.slice(9)), "text/javascript"];
  else if (u.pathname === "/protobuf.min.js") [file, type] = [path.join(js, "node_modules/protobufjs/dist/protobuf.min.js"), "text/javascript"];
  if (!file || !fs.existsSync(file)) {
    res.writeHead(404);
    return res.end();
  }
  res.writeHead(200, { "content-type": type });
  fs.createReadStream(file).pipe(res);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const origin = `http://127.0.0.1:${server.address().port}`;

// ---------- conditions ----------
const conds = [
  { key: "pc_fast", label: "PC, no network limit", cpu: 1, net: null, runs: 15 },
  { key: "pc_4g", label: "PC, 4G (10 Mbps, 40 ms round trip)", cpu: 1, net: { latency: 40, down: 10e6 / 8 }, runs: 7 },
  { key: "sp_4g", label: "Phone-class, 4G (CPU 4x slower, 10 Mbps, 40 ms round trip)", cpu: 4, net: { latency: 40, down: 10e6 / 8 }, runs: 7 },
  { key: "sp_slow", label: "Phone-class, slow network (CPU 4x slower, 1.6 Mbps, 150 ms round trip)", cpu: 4, net: { latency: 150, down: 1.6e6 / 8 }, runs: 3 },
];

const browser = await chromium.launch({ executablePath: "/opt/pw-browsers/chromium-1243/chrome-linux64/chrome" });
const page = await browser.newPage();
const cdp = await page.context().newCDPSession(page);
await cdp.send("Network.enable");
await cdp.send("Network.setCacheDisabled", { cacheDisabled: true });
await page.goto(origin + "/");
await page.waitForFunction(() => window.ready === true);
console.log("Browser:", await page.evaluate(() => navigator.userAgent));

const results = [];
for (const c of conds) {
  await cdp.send("Emulation.setCPUThrottlingRate", { rate: c.cpu });
  await cdp.send("Network.emulateNetworkConditions", c.net
    ? { offline: false, latency: c.net.latency, downloadThroughput: c.net.down, uploadThroughput: 1e6 / 8 }
    : { offline: false, latency: 0, downloadThroughput: -1, uploadThroughput: -1 });
  console.log(`\n## ${c.label}`);
  for (const k of cases) {
    const r = await page.evaluate(([k, runs]) => window.bench(k, runs), [{ ...k, url: `/p/${k.id}` }, c.runs]);
    results.push({ cond: c.key, condLabel: c.label, set: k.set, title: k.title, format: k.format, bytes: k.bytes, ...r });
    console.log(`${k.title.padEnd(16)} ${k.format.padEnd(20)} ${String(k.bytes).padStart(8)} B  fetch -> object ${r.total.toFixed(1)} ms  decode only ${r.decode.toFixed(2)} ms`);
  }
}
fs.writeFileSync(path.join(here, "browser_results.json"), JSON.stringify({ ua: await page.evaluate(() => navigator.userAgent), conds, results }, null, 2));
await browser.close();
server.close();
