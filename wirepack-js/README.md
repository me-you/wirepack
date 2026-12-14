# WirePack for JavaScript and TypeScript

English | [日本語](README.ja.md)

**Pack smarter. Send less.** WirePack is an adaptive binary serialization format for Web API requests
and responses: *schema optional, optimization automatic.* This package is the pure JavaScript
implementation, with an optional WebAssembly build of the Rust implementation. It runs in browsers,
Node.js, Deno, Bun and edge runtimes, reads what every other WirePack implementation writes, and writes
identical bytes in canonical form.

See the [main README](../wirepack/README.md) for an overview and the [specification](../wirepack/SPEC.md).

```sh
npm install wirepack
```

## WirePack Dynamic (no schema)

```js
import { encode, decode } from "wirepack";

const bytes = encode({ items: [{ id: 1, title: "Intro" }, { id: 2, title: "Outro" }] });
const value = decode(bytes);
```

Integers beyond 2^53 can be passed as `bigint`, and come back as `bigint`.

## WirePack Schema

Generate typed code from a schema with the `wirepack` command (`cargo install wirepack`):

```sh
wirepack generate api.wpsc --js src/api.js      # writes api.js and api.d.ts
```

```js
import { TrackList } from "./api.js";
const bytes = TrackList.encode(list);
const list2 = TrackList.decode(bytes);
```

Or load the schema at run time:

```js
import { loadSchema } from "wirepack";
const { TrackList } = loadSchema(await (await fetch("/api.wpsc")).text());
```

## WirePack Stream (AI chat and other streaming responses)

```js
import { StreamEncoder, readStream, STREAM_MEDIA_TYPE } from "wirepack";

// Server (Node.js)
res.setHeader("Content-Type", STREAM_MEDIA_TYPE);
const enc = new StreamEncoder();
for await (const chunk of completion) res.write(enc.encode(chunk));
res.end(enc.end());

// Browser
const response = await fetch("/chat", { method: "POST", body });
for await (const chunk of readStream(response.body)) {
  if (chunk.type === "content_block_delta") output.append(chunk.delta.text);
}
```

Keys and strings are sent once per stream, so later chunks are mostly their text. `StreamDecoder`
(`push(bytes)` and `next()`) is available for other transports such as WebSockets.

## Key dictionary

```js
import { KeyDict, encode, decode } from "wirepack";
const dict = new KeyDict(["id", "title"]);      // share the exact same list with the other side
const bytes = encode(value, { dict });
const value2 = decode(bytes, { dict });
```

## WebAssembly build

```js
import { initWasm } from "wirepack/wasm";
const wp = await initWasm();            // Node.js loads the bundled wirepack.wasm; in browsers pass a URL
const bytes = wp.encodeJson(jsonText);  // JSON text -> WirePack, without building JavaScript objects
const text = wp.decodeToJson(bytes);
```

- To build or read JavaScript objects, the pure JavaScript implementation is faster.
- To convert JSON text directly (on servers or at the edge), `encodeJson` is about 1.5x faster than
  `JSON.parse` + `encode`.

## Canonical form and decode limits

```js
// The same bytes in every implementation for the same JSON value (to hash, sign or compare them):
// object keys in UTF-8 byte order, whatever their order in the object
const bytes = encode(value, { canonical: true });

// Every decode call is limited (default: 10,000,000 values, nesting depth 128, 64 MiB of string and key bytes); change it per call
const v = decode(bytes, { limits: { maxElements: 100_000, maxDepth: 32, maxBytes: 4 << 20 } });
const t = Track.decode(bytes, { maxDepth: 32 });           // WirePack Schema
const dec = new StreamDecoder({ limits: { maxDepth: 32 } }); // WirePack Stream
```

Without `canonical`, every implementation still decodes the bytes, but they can differ between
implementations (key order). The WebAssembly build also writes canonical bytes (`wp.encode(value, { canonical: true })`,
`wp.encodeJson(json, { canonical: true })`), but it receives JSON text, which cannot tell `2 ** 60` from `2n ** 60n`:
it rejects integral numbers beyond 2^53 − 1 in canonical mode, and the pure JavaScript `encode` handles them.
Every decode call is also limited to 64 MiB of string and key bytes by default (`maxBytes`).
See [SPEC.md §5 and §7](../wirepack/SPEC.md).

## Notes

- `encode` returns small results (4 KB or less) as views into a shared pool, like Node.js `Buffer`.
  Use the `Uint8Array` itself (or `bytes.slice()`), not `bytes.buffer`. Passing it to `fetch`, `postMessage`
  and similar APIs is fine.
- JavaScript cannot tell `2.0` from `2`, so a column mixing integers and decimals is stored as decimals.
- Errors (corrupt data, values that do not match the schema) throw `WirePackError`.
- Media types: `MEDIA_TYPE` (`application/vnd.wirepack`) and `STREAM_MEDIA_TYPE` (`application/vnd.wirepack-stream`).

## Development

```sh
(cd ../wirepack && cargo build --release)      # the Rust CLI, used by the tests
(cd ../wirepack-wasm && ./build.sh)
npm install && npm run build && npm test       # interoperability tests: Rust <-> JS <-> WASM
npm run bench                                  # Node.js benchmark
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
