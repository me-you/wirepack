#!/usr/bin/env python3
"""Measures every dataset with the Rust CLI (`wirepack benchmark`) and saves rust_measure.json.
Needs: `cargo build --release` in ../wirepack, the synthetic data (node ../wirepack-js/bench/datasets.mjs)
and the real-world data (data/fetch_real.sh).
"""
import json
import pathlib
import re
import subprocess
import tempfile

here = pathlib.Path(__file__).resolve().parent
cli = here.parent.parent / "wirepack/target/release/wirepack"
index = json.loads((here / "synth/index.json").read_text())
jobs = []
for d in index:
    ext = "jsonl" if d.get("stream") else "json"
    jobs.append((d["name"], [str(here / f"synth/{d['name']}.{ext}"), "--schema", str(here / f"synth/{d['name']}.wpsc"), "--message", d["top"]]))
for p in sorted((here / "real").glob("*.*json")):
    path = p
    if p.suffix == ".ndjson":
        # Converted to one JSON array for the CLI (same as on the Node.js side)
        path = pathlib.Path(tempfile.gettempdir()) / (p.stem + ".json")
        path.write_text("[" + ",".join(l for l in p.read_text().splitlines() if l.strip()) + "]")
    wpsc = here / "realschema" / (p.stem + ".wpsc")
    if wpsc.exists():
        # Inferred schema. If the root is an array, measure the data wrapped as { items }
        data = json.loads(path.read_text())
        if isinstance(data, list):
            path = pathlib.Path(tempfile.gettempdir()) / (p.stem + ".wrapped.json")
            path.write_text(json.dumps({"items": data}))
        jobs.append((p.stem, [str(path), "--schema", str(wpsc), "--message", "Root"]))
    else:
        jobs.append((p.stem, [str(path)]))

results = {}
row = re.compile(r"^\| (.+?) \| (\d+) \| ([\d.]+)% \| ([\d.]+) \| ([\d.]+) \|$")
for name, args in jobs:
    out = subprocess.run([str(cli), "benchmark", *args], capture_output=True, text=True)
    if out.returncode != 0:
        print(name, "failed:", out.stderr.strip())
        continue
    rows = []
    for line in out.stdout.splitlines():
        m = row.match(line)
        if m:
            rows.append({"name": m[1], "size": int(m[2]), "enc_us": float(m[4]), "dec_us": float(m[5])})
    msgs = int(re.search(r"Messages: (\d+)", out.stdout)[1])
    # The CLI reports time per message; convert to the total
    for r in rows:
        r["enc_us"] *= msgs
        r["dec_us"] *= msgs
    results[name] = {"messages": msgs, "rows": rows}
    print(name, "OK,", len(rows), "formats")
(here / "rust_measure.json").write_text(json.dumps(results, ensure_ascii=False, indent=2))
