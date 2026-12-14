# WirePack for WebAssembly

English | [日本語](README.ja.md)

The WebAssembly build of the Rust implementation of WirePack. It is not published on its own: the
module is bundled in the npm package [`wirepack`](../wirepack-js) and used through `wirepack/wasm`.
It reads and writes the same format as every other WirePack implementation.

See the [main README](../wirepack/README.md) for an overview and the [specification](../wirepack/SPEC.md).

## Usage (through the npm package)

```js
import { initWasm } from "wirepack/wasm";

const wp = await initWasm();                 // Node.js loads the bundled wirepack.wasm; in browsers pass a URL
const bytes = wp.encodeJson(jsonText);       // JSON text -> WirePack Dynamic
const text = wp.decodeToJson(bytes);         // WirePack -> JSON text
const canon = wp.encodeJson(jsonText, { canonical: true }); // the same bytes in every implementation

const schema = wp.loadSchema(schemaText);    // WirePack Schema (.wpsc)
const msg = schema.encodeJson("TrackList", jsonText);
const back = schema.decodeToJson("TrackList", msg);
```

- To convert JSON text directly (on servers or at the edge), `encodeJson` is about 1.5x faster than
  `JSON.parse` + `encode` of the pure JavaScript implementation.
- To build or read JavaScript objects, the pure JavaScript implementation is faster.
- Canonical form ([SPEC.md §7](../wirepack/SPEC.md)): `encodeJson(json, { canonical: true })` and
  `encode(value, { canonical: true })`. A JavaScript number with an integral value beyond 2^53 − 1 cannot
  pass through JSON text unchanged, so `encode` rejects it in canonical mode; use the pure JavaScript
  implementation for such values.
- Decoding has the same limits as the Rust crate (10,000,000 values, nesting depth 128, 64 MiB of string
  and key bytes per call).

## Build

```sh
rustup target add wasm32-unknown-unknown
./build.sh                                   # -> pkg/wirepack.wasm
```

Without the `wasm32-unknown-unknown` target, `build.sh` builds the standard library from source instead
(needs `rust-src`). If `wasm-opt` (binaryen) is available, the module is optimized: about 20% smaller and a
little faster. `npm run build` in [`wirepack-js`](../wirepack-js) copies `pkg/wirepack.wasm` into the package.

## Exports

The module does not use wasm-bindgen. Data is passed as bytes in WebAssembly memory and a length; the
result goes to an internal buffer read with `wp_out_ptr` / `wp_out_len`. Functions return 0 on success and
1 on failure (the result is then the error message).

| Function | Purpose |
|---|---|
| `wp_alloc(len)` / `wp_free(ptr, len)` | Allocate and free input memory |
| `wp_out_ptr()` / `wp_out_len()` | Location of the last result |
| `wp_encode_json(ptr, len)` | JSON text -> WirePack Dynamic |
| `wp_encode_json_canonical(ptr, len)` | JSON text -> WirePack Dynamic in canonical form |
| `wp_decode_json(ptr, len)` | WirePack -> JSON text |
| `wp_schema_load(ptr, len)` | Parse a schema; the result is a handle |
| `wp_s_encode_json(handle, name_len, ptr, len)` | JSON text -> WirePack Schema (input: message name + JSON) |
| `wp_s_decode_json(handle, name_len, ptr, len)` | WirePack Schema -> JSON text (input: message name + data) |

The JavaScript wrapper is [`wirepack-js/src/wasm.ts`](../wirepack-js/src/wasm.ts).

## Tests

The interoperability tests in [`wirepack-js`](../wirepack-js) check that this module, the pure JavaScript
implementation and the Rust command produce the same bytes:

```sh
./build.sh && (cd ../wirepack-js && npm run build && npm test)
```

## License

Licensed under either of [Apache License, Version 2.0](../LICENSE-APACHE) or [MIT license](../LICENSE-MIT) at your option.
