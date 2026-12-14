"""Prepares the interoperability tests of the Kotlin, Swift and Dart implementations.

1. Writes test cases (JSON) and the bytes the Rust implementation produces for them
   (`<name>.json`, `<name>.dyn`, the canonical form `<name>.canon`, and for cases with a schema
   `<name>.s` and `<name>.schema`), plus the decoder test vectors (`vectors/vectors.json`).
2. Generates Kotlin, Swift and Dart code from every benchmark schema with `wirepack generate`,
   plus a registry so the tests can call the generated types.

Usage (from the repository root, after `cargo build --release` in wirepack/):

    python3 tools/prepare_interop_tests.py [/tmp/wirepack_cases]

Then:

    cd wirepack-kotlin && ./build-local.sh src/test/kotlin /tmp/wirepack_cases/kotlin \
        && java -cp build/main:build/test:<kotlin-stdlib.jar> InteropTestKt /tmp/wirepack_cases
    cd wirepack-swift && WIREPACK_CASES=/tmp/wirepack_cases swift test
    cd wirepack-dart && dart pub get && WIREPACK_CASES=/tmp/wirepack_cases dart test
"""
import json
import os
import re
import subprocess
import sys

repo = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
cases = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "/tmp/wirepack_cases")
cli = os.path.join(repo, "wirepack/target/release/wirepack")
data = os.path.join(repo, "benchmarks/data")
if not os.path.exists(cli):
    sys.exit(f"{cli} not found: run `cargo build --release` in wirepack/ first")
os.makedirs(cases, exist_ok=True)


def sort_keys(v):
    """Sorts object keys the way Rust's serde_json::Value does (byte order)"""
    if isinstance(v, dict):
        return {k: sort_keys(v[k]) for k in sorted(v, key=lambda s: s.encode())}
    if isinstance(v, list):
        return [sort_keys(x) for x in v]
    return v


def ident(s):
    return re.sub(r"[^A-Za-z0-9_]", "_", s)


# ---------- 1. test cases and the Rust output ----------

index = json.load(open(f"{data}/synth/index.json"))
items = []
for d in index:
    p = f"{data}/synth/{d['name']}{'.jsonl' if d.get('stream') else '.json'}"
    text = open(p, encoding="utf-8").read()
    msgs = [json.loads(line) for line in text.strip().split("\n")][:20] if d.get("stream") else [json.loads(text)]
    for i, m in enumerate(msgs):
        items.append((f"{d['name']}_{i}", m, f"{data}/synth/{d['name']}.wpsc", d["top"]))
real = f"{data}/real"
if os.path.isdir(real):
    for f in sorted(os.listdir(real)):
        if not f.endswith(".json"):
            continue
        n = f[:-5]
        v = json.load(open(f"{real}/{f}", encoding="utf-8"))
        schema = f"{data}/realschema/{n}.wpsc"
        if os.path.exists(schema):
            items.append((n, {"items": v} if isinstance(v, list) else v, schema, "Root"))
        else:
            items.append((n, v, None, None))
else:
    print(f"note: {real} is missing (run benchmarks/data/fetch_real.sh for the real-world datasets)")
# canonical form: key orders, integer-like and non-ASCII keys, integral decimals
items.append(("canonical_keys", {
    "b": 1, "a": 2, "10": 3, "9": 4, "": 5, "\u00e9": 6, "e\u0301": 6.5, "\uffff": 7, "\U0001F600": 8, "Z": 9,
    "z": [1.5, 2.0, -0.0, 3], "f": 1.0, "big": 1152921504606846976.0,
    "rows": [{"y": 1, "x": "a"}, {"x": "b", "y": 2.0}, {"y": 3, "x": "c"}],
    "sparse": [{"q": 1}, {"p": 2}, {"q": 3, "p": 4}],
    "ids": {str(1000 - i * 7): {"n": i, "ok": i % 2 == 0} for i in range(20)},
}, None, None))
# edge values
items.append(("edge_values", {
    "a": [1, -1, 2**63 - 1, -2**63, 2**64 - 1, 0.1, 1e300, -0.5, 1.5, True, None, "", "日本語🎉"],
    "b": [[1, "x"], [2, "y"]],
    "c": {"k": None},
}, None, None))

for name, v, schema, top in items:
    v = sort_keys(v)
    jp = f"{cases}/{name}.json"
    with open(jp, "w", encoding="utf-8") as f:
        json.dump(v, f, ensure_ascii=False)
    subprocess.run([cli, "encode", jp, "-o", f"{cases}/{name}.dyn"], check=True, capture_output=True)
    subprocess.run([cli, "encode", "--canonical", jp, "-o", f"{cases}/{name}.canon"], check=True, capture_output=True)
    if schema:
        r = subprocess.run([cli, "encode", jp, "-o", f"{cases}/{name}.s", "--schema", schema, "--message", top],
                           capture_output=True)
        if r.returncode == 0:
            with open(f"{cases}/{name}.schema", "w") as f:
                f.write(f"{schema}\n{top}\n")
        else:
            print("schema encoding failed:", name, r.stderr.decode()[:200])

# Decoder test vectors shared by every implementation (read by the Kotlin, Swift and Dart tests)
os.makedirs(f"{cases}/vectors", exist_ok=True)
with open(os.path.join(repo, "wirepack/tests/data/vectors.json"), encoding="utf-8") as f:
    vectors_text = f.read()
with open(f"{cases}/vectors/vectors.json", "w", encoding="utf-8") as f:
    f.write(vectors_text)

# WirePack Stream: an AI chat-like stream (stream_chat.jsonl -> stream_chat.wpk)
import random
rnd = random.Random(5)
chat = [{"type": "message_start", "message": {"id": "msg_01", "model": "m", "role": "assistant"}}]
for i in range(1500):
    chat.append({"type": "content_block_delta", "index": 0,
                 "delta": {"type": "text_delta", "text": f"w{rnd.randrange(3000)} "}})
    if i % 97 == 0:
        chat.append({"type": "ping", "n": i, "f": i / 8, "ok": i % 2 == 0, "list": [1, 2, i], "none": None})
chat.append({"type": "message_stop"})
with open(f"{cases}/stream_chat.jsonl", "w", encoding="utf-8") as f:
    for c in chat:
        f.write(json.dumps(sort_keys(c), ensure_ascii=False) + "\n")
subprocess.run([cli, "encode", "--stream", f"{cases}/stream_chat.jsonl", "-o", f"{cases}/stream_chat.wpk"], check=True)

# ---------- 2. generated code ----------

synth_top = {d["name"]: d["top"] for d in index}
schemas = []
for d in ["synth", "realschema"]:
    for f in sorted(os.listdir(f"{data}/{d}")):
        if f.endswith(".wpsc"):
            stem = f[:-5]
            top = synth_top.get(stem, "Root") if d == "synth" else "Root"
            schemas.append((d, stem, top, f"{data}/{d}/{f}"))


def generate(*args):
    subprocess.run([cli, "generate", *args], check=True, capture_output=True)


def clear(directory):
    os.makedirs(directory, exist_ok=True)
    for f in os.listdir(directory):
        os.remove(os.path.join(directory, f))


# Kotlin: one package per schema (gen.<dir>.<name>), compiled together with the test
kgen = f"{cases}/kotlin"
clear(kgen)
for d, stem, top, path in schemas:
    pkg = f"gen.{d}.{ident(stem)}"
    generate(path, "--kotlin", f"{kgen}/{ident(d + '_' + stem)}.kt", "--kotlin-package", pkg)

# Swift
sgen = os.path.join(repo, "wirepack-swift/Tests/WirePackTests/Generated")
clear(sgen)
reg = ["// Generated by tools/prepare_interop_tests.py: round trips through the generated structs", "import WirePack", "",
       "let typedRoundTrips: [String: ([UInt8]) throws -> [UInt8]] = ["]
for d, stem, top, path in schemas:
    ns = "Gen_" + ident(f"{d}_{stem}")
    generate(path, "--swift", f"{sgen}/{ns}.swift", "--swift-namespace", ns)
    reg.append(f'    "{d}_{stem}": {{ b in try {ns}.{top}.codec.encode(try {ns}.{top}.codec.decode(b)) }},')
reg.append("]")
open(f"{sgen}/Registry.swift", "w").write("\n".join(reg) + "\n")

# Dart
dgen = os.path.join(repo, "wirepack-dart/test/generated")
clear(dgen)
imports, entries = [], []
for i, (d, stem, top, path) in enumerate(schemas):
    fn = ident(f"{d}_{stem}").lower() + ".dart"
    generate(path, "--dart", f"{dgen}/{fn}")
    imports.append(f"import '{fn}' as g{i};")
    entries.append(f"  '{d}_{stem}': (b) => g{i}.{top}.codec.encode(g{i}.{top}.codec.decode(b)),")
open(f"{dgen}/registry.dart", "w").write("\n".join(
    ["// Generated by tools/prepare_interop_tests.py: round trips through the generated classes",
     "import 'dart:typed_data';", ""]
    + imports + ["", "final Map<String, Uint8List Function(Uint8List)> typedRoundTrips = {"] + entries + ["};", ""]))

print(f"{len(items)} cases in {cases}; Kotlin, Swift and Dart code generated for {len(schemas)} schemas")
