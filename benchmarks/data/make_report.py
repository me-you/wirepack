#!/usr/bin/env python3
"""Builds benchmarks/COMPARISON.md from the measurement results:

- wirepack-js/bench/compare_results.json        (Node.js: node bench/compare.mjs)
- wirepack-js/bench/browser/browser_results.json (Chromium: node bench/browser/run.mjs)
- benchmarks/data/rust_measure.json             (Rust CLI: python3 data/run_rust.py)
- benchmarks/data/rust_typed.json               (Rust structs: cargo run --release --bin bench_typed)
"""
import json
import math
import pathlib

bench = pathlib.Path(__file__).resolve().parent.parent
repo = bench.parent
jsdir = repo / "wirepack-js"
cur = json.loads((jsdir / "bench/compare_results.json").read_text())
rust = json.loads((bench / "data/rust_measure.json").read_text())
R = cur["results"]


def gm(xs):
    return math.exp(sum(math.log(x) for x in xs) / len(xs))


def get(r, k):
    return next((x for x in r["rows"] if x["name"] == k and "size" in x), None)


def kb(n):
    return f"{n / 1024:.1f} KB"


def pct(r, k):
    x = get(r, k)
    return f"{x['size'] / r['jsonSize'] * 100:.1f}%" if x else "-"


def title(r):
    return ("Real: " if r["kind"] == "real" else "") + r["title"]


SIZE_COLS = ["JSON + gzip", "JSON + brotli", "MessagePack", "MessagePack (records)", "CBOR", "Protobuf",
             "Protobuf + gzip (gRPC)", "WirePack Dynamic", "WirePack Dynamic + zstd", "WirePack Dynamic + brotli",
             "WirePack Schema", "WirePack Schema + zstd", "WirePack Schema + brotli"]
SHORT = {"JSON + gzip": "gzip", "JSON + brotli": "brotli", "MessagePack": "MsgPack",
         "MessagePack (records)": "MsgPack (records)", "Protobuf + gzip (gRPC)": "Protobuf + gzip",
         "WirePack Dynamic": "WP Dynamic", "WirePack Dynamic + zstd": "WP Dynamic + zstd",
         "WirePack Dynamic + brotli": "WP Dynamic + brotli", "WirePack Dynamic (WASM)": "WP Dynamic (WASM)",
         "WirePack Schema": "WP Schema", "WirePack Schema + zstd": "WP Schema + zstd",
         "WirePack Schema + brotli": "WP Schema + brotli", "WirePack Schema (WASM)": "WP Schema (WASM)"}
n_synth = sum(r["kind"] == "synth" for r in R)
n_real = sum(r["kind"] == "real" for r in R)

out = []
w = out.append
w("# Benchmarks\n")
w(f"- Data: {n_synth} synthetic datasets (modeled on Web APIs, with schemas) and {n_real} real-world datasets "
  "(the JSON files of the simdjson benchmarks)")
w("- Compression: gzip 6 / brotli 5 / zstd 3. For \"sent one by one\" data, each message is encoded and compressed "
  "separately and the sizes are summed")
w(f"- Speed: Node.js {cur['node']} and Rust (a shared 2-core machine; median of 5 to 7 runs; expect variation of "
  "some tens of percent)")
w("- For every format, the decoded value was checked against the original data (Protocol Buffers semantically: "
  "proto3 cannot tell a default value such as 0 or \"\" from a missing field)")
w("- \"WP\" = WirePack. Sizes are relative to JSON (smaller is better)\n")

w("## Summary (geometric mean of the size, relative to JSON)\n")
w(f"| Format | Synthetic ({n_synth}) | Real-world ({n_real}) |\n|---|---:|---:|")
for k in SIZE_COLS:
    cells = []
    for kind in ["synth", "real"]:
        xs = [get(r, k)["size"] / r["jsonSize"] for r in R if r["kind"] == kind and get(r, k)]
        cells.append(f"{gm(xs) * 100:.1f}%" if xs else "-")
    w(f"| {k} | {cells[0]} | {cells[1]} |")

# ---------- formats compared under the same compression ----------
LEVELS = [("Uncompressed", ""), ("gzip", " + gzip"), ("brotli", " + brotli"), ("zstd", " + zstd")]
FAMS = ["JSON", "MessagePack", "MessagePack (records)", "CBOR", "Protobuf", "WirePack Dynamic", "WirePack Schema"]


def size_of(r, name):
    x = get(r, name) or (get(r, "Protobuf + gzip (gRPC)") if name == "Protobuf + gzip" else None)
    return x["size"] if x else None


w("\n## Formats under the same compression\n")
w("Every format compressed the same way (or not at all), so the format itself is compared. Geometric mean of "
  "the size relative to uncompressed JSON, over the datasets each format can encode (Protobuf and WirePack "
  "Schema need a schema).\n")
w("| Format | " + " | ".join(lv for lv, _ in LEVELS) + " |\n|---|" + "---:|" * len(LEVELS))
for f in FAMS:
    cells = []
    for _, suf in LEVELS:
        xs = [size_of(r, f + suf) / r["jsonSize"] for r in R if size_of(r, f + suf)]
        cells.append(f"{gm(xs) * 100:.1f}%" if xs else "-")
    w(f"| {f} | " + " | ".join(cells) + " |")
w("")
w("| Compression | WirePack is the smallest | Exceptions (smallest format) |\n|---|---:|---|")
for lv, suf in LEVELS:
    n_win, exc = 0, []
    for r in R:
        c = {f: size_of(r, f + suf) for f in FAMS if size_of(r, f + suf)}
        best = min(c, key=c.get)
        if best.startswith("WirePack"):
            n_win += 1
        else:
            exc.append(f"{title(r)} ({best})")
    w(f"| {lv} | {n_win} of {len(R)} | {', '.join(exc) or '-'} |")

wins = 0
w("\n## Size (relative to JSON)\n")
w("| Data | JSON | " + " | ".join(SHORT.get(k, k) for k in SIZE_COLS) + " | Smallest |")
w("|---|---:|" + "---:|" * len(SIZE_COLS) + "---|")
for r in R:
    rows = [x for x in r["rows"] if "size" in x]
    best = min(rows, key=lambda x: x["size"])
    wins += best["name"].startswith("WirePack")
    w(f"| {title(r)} | {kb(r['jsonSize'])} | " + " | ".join(pct(r, k) for k in SIZE_COLS)
      + f" | {SHORT.get(best['name'], best['name'])} |")
w(f"\nAmong all measured configurations (every format, with or without compression), a WirePack variant "
  f"is the smallest in {wins} of {len(R)} datasets. The table shows a selection of the columns; "
  "`wirepack-js/bench/compare_results.json` has them all.")

SPEED_COLS = ["JSON", "JSON + gzip", "JSON + brotli", "MessagePack (records)", "CBOR", "Protobuf",
              "Protobuf + gzip (gRPC)", "WirePack Dynamic", "WirePack Dynamic + brotli", "WirePack Dynamic (WASM)",
              "WirePack Schema", "WirePack Schema + brotli"]
w("\n## Speed (Node.js, encode / decode in µs)\n")
w("| Data | " + " | ".join(SHORT.get(k, k) for k in SPEED_COLS) + " |")
w("|---|" + "---:|" * len(SPEED_COLS))
for r in R:
    cells = []
    for k in SPEED_COLS:
        x = get(r, k)
        cells.append(f"{x['enc']:.0f} / {x['dec']:.0f}" if x else "-")
    w(f"| {title(r)} | " + " | ".join(cells) + " |")

w("\n## Speed (Node.js, geometric mean of the time with JSON = 1)\n")
w("| Format | Synthetic: encode | Synthetic: decode | Real-world: encode | Real-world: decode |\n"
  "|---|---:|---:|---:|---:|")
for k in SPEED_COLS[1:] + ["WirePack Dynamic + zstd", "WirePack Schema (WASM)"]:
    cells = []
    for kind in ["synth", "real"]:
        for f in ["enc", "dec"]:
            xs = [get(r, k)[f] / get(r, "JSON")[f] for r in R if r["kind"] == kind and get(r, k)]
            cells.append(f"{gm(xs):.2f}x" if xs else "-")
    w(f"| {k} | " + " | ".join(cells) + " |")

w("\n## Speed (Rust, including conversion from and to serde_json::Value, encode / decode in µs)\n")
RC = ["JSON", "JSON + gzip", "JSON + brotli", "MessagePack", "WirePack Dynamic", "WirePack Dynamic + zstd",
      "WirePack Schema", "WirePack Schema + zstd"]
w("| Data | " + " | ".join(SHORT.get(k, k) for k in RC) + " |\n|---|" + "---:|" * len(RC))
for name, v in rust.items():
    cells = []
    for k in RC:
        x = next((y for y in v["rows"] if y["name"] == k), None)
        cells.append(f"{x['enc_us']:.0f} / {x['dec_us']:.0f}" if x else "-")
    w(f"| {name} | " + " | ".join(cells) + " |")

# ---------- schemas for the real-world data ----------
reasons = {
    "citm_catalog": "maps keyed by IDs (areaNames, ...)",
    "gsoc-2018": "the root is a map keyed by numbers",
    "update-center": "plugins is a map keyed by plugin names",
    "amazon_cellphones": "each row is an array of mixed types (a tuple)",
}
w("\n## About \"-\" for real-world data (inferred schemas)\n")
w("Protobuf and WirePack Schema need a schema. The real-world data has none, so schemas were inferred from the "
  "data with `wirepack generate --infer`. Datasets whose shape a schema cannot express cannot be measured with "
  "either format, and Protobuf cannot express lists of lists (series of coordinates, ...) either.\n")
w("| Data | WirePack Schema | Protobuf | Why not |\n|---|:-:|:-:|---|")
realdir = bench / "data/real"
names = sorted({p.stem for p in realdir.glob("*.*json")}) if realdir.is_dir() else sorted(
    r["name"] for r in R if r["kind"] == "real")
for n in names:
    has_schema = (bench / "data/realschema" / f"{n}.wpsc").exists()
    has_pb = (bench / "data/realschema" / f"{n}.proto").exists()
    why = reasons.get(n, "" if has_pb else ("lists of lists (not expressible in Protobuf)" if has_schema else ""))
    w(f"| {n} | {'yes' if has_schema else '-'} | {'yes' if has_pb else '-'} | {why} |")

# ---------- Rust with structs ----------
rt = json.loads((bench / "data/rust_typed.json").read_text())


def rget(r, k):
    return next((x for x in r["rows"] if x["name"] == k), None)


RT = ["JSON", "JSON + gzip", "JSON + brotli", "JSON + zstd", "MessagePack", "CBOR", "Protobuf",
      "Protobuf + gzip (gRPC)", "Protobuf + zstd", "WirePack Dynamic", "WirePack Schema", "WirePack Schema + zstd",
      "WirePack Schema + brotli"]
w("\n## Rust (directly from and to structs)\n")
w("Structs generated from the schemas, compared across serde_json, rmp-serde (MessagePack), ciborium (CBOR), "
  "prost (Protocol Buffers) and WirePack. Every format was checked to round-trip.\n")
w("| Format | Synthetic: size | Synthetic: encode | Synthetic: decode | Real-world: size | Real-world: encode | "
  "Real-world: decode |\n|---|---:|---:|---:|---:|---:|---:|")
for k in RT:
    cells = []
    for real in [False, True]:
        rr = [r for r in rt if r["title"].startswith("Real") == real and rget(r, k)]
        if not rr:
            cells += ["-", "-", "-"]
            continue
        cells.append(f"{gm([rget(r, k)['size'] / rget(r, 'JSON')['size'] for r in rr]) * 100:.1f}%")
        cells.append(f"{gm([rget(r, k)['enc'] / rget(r, 'JSON')['enc'] for r in rr]):.2f}x")
        cells.append(f"{gm([rget(r, k)['dec'] / rget(r, 'JSON')['dec'] for r in rr]):.2f}x")
    w(f"| {k} | " + " | ".join(cells) + " |")
w("\n(Size relative to JSON; times are geometric means with serde_json = 1.)\n")
w("### Per dataset (size relative to JSON / encode µs / decode µs)\n")
RT2 = ["JSON", "MessagePack", "Protobuf", "Protobuf + gzip (gRPC)", "WirePack Schema", "WirePack Schema + zstd"]
w("| Data | " + " | ".join(RT2) + " |\n|---|" + "---:|" * len(RT2))
for r in rt:
    j = rget(r, "JSON")["size"]
    cells = []
    for k in RT2:
        x = rget(r, k)
        cells.append(f"{x['size'] / j * 100:.1f}% / {x['enc']:.0f} / {x['dec']:.0f}" if x else "-")
    w(f"| {r['title']} | " + " | ".join(cells) + " |")

# ---------- browser ----------
br_path = jsdir / "bench/browser/browser_results.json"
if br_path.exists():
    br = json.loads(br_path.read_text())
    BR = br["results"]
    version = br["ua"].split("HeadlessChrome/")[1].split(" ")[0] if "HeadlessChrome/" in br["ua"] else br["ua"]
    w("\n## Browser (client side)\n")
    w(f"Headless Chromium ({version}), fetching from a local HTTP server; the time until the JavaScript object "
      "is ready (median, ms). gzip / brotli / zstd are sent as HTTP Content-Encoding and decompressed by the "
      "browser itself. Network and CPU throttling use the same mechanism as Chrome DevTools.\n")
    FM = ["JSON + gzip", "JSON + brotli", "MessagePack + brotli", "Protobuf + brotli", "WirePack Dynamic + brotli",
          "WirePack Schema (uncompressed)", "WirePack Schema + brotli", "WirePack Schema + zstd"]

    def bg(c, s, f):
        return next((x for x in BR if x["cond"] == c and x["set"] == s and x["format"] == f), None)

    sets = list(dict.fromkeys(x["set"] for x in BR))
    for c in br["conds"]:
        w(f"### {c['label']}\n")
        w("| Data | " + " | ".join(SHORT.get(f, f) for f in FM) + " |\n|---|" + "---:|" * len(FM))
        for s in sets:
            t = bg(c["key"], s, "JSON + brotli")["title"]
            w(f"| {t} | " + " | ".join(
                f"{bg(c['key'], s, f)['total']:.1f}" if bg(c['key'], s, f) else "-" for f in FM) + " |")
        xs = []
        for f in FM:
            r = [bg(c["key"], s, f)["total"] / bg(c["key"], s, "JSON + brotli")["total"] for s in sets
                 if bg(c["key"], s, f)]
            xs.append(f"{gm(r):.2f}")
        w("| Geometric mean (JSON + brotli = 1) | " + " | ".join(xs) + " |\n")
    w("### Decoding only (PC, from already fetched data, ms)\n")
    w("| Data | JSON.parse | MessagePack | Protobuf | WirePack Dynamic | WirePack Schema |\n"
      "|---|---:|---:|---:|---:|---:|")
    for s in sets:
        def dd(f):
            x = bg("pc_fast", s, f)
            return f"{x['decode']:.3f}" if x else "-"
        w(f"| {bg('pc_fast', s, 'JSON + brotli')['title']} | {dd('JSON + brotli')} | {dd('MessagePack + brotli')} | "
          f"{dd('Protobuf + brotli')} | {dd('WirePack Dynamic + brotli')} | {dd('WirePack Schema + brotli')} |")

(bench / "COMPARISON.md").write_text("\n".join(out) + "\n")
print("wrote", bench / "COMPARISON.md", f"({len(out)} lines)")
