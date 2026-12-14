// WirePack: adaptive binary serialization for Web APIs (pure JavaScript implementation)
//
//   import { encode, decode } from "wirepack";       // WirePack Dynamic (no schema)
//   import { loadSchema } from "wirepack";           // WirePack Schema, loading a .wpsc at run time
//   import { Track } from "./api.js";                // WirePack Schema, typed code from `wirepack generate`
//   import { StreamEncoder, readStream } from "wirepack"; // WirePack Stream (AI chat and other streaming responses)
//   import { initWasm } from "wirepack/wasm";        // WebAssembly build of the Rust implementation

/** The media type for WirePack payloads (`Content-Type` / `Accept`). */
export const MEDIA_TYPE = "application/vnd.wirepack";

export { encode, decode, KeyDict } from "./dynamic.js";
export type { Options } from "./dynamic.js";
export { message, optional, list, bool, i32, i64, u32, u64, f64, string, loadSchema } from "./schema.js";
export type { Codec, Message, FieldDef } from "./schema.js";
export { StreamEncoder, StreamDecoder, readStream, STREAM_MEDIA_TYPE } from "./stream.js";
export { WirePackError, DEFAULT_LIMITS } from "./core.js";
export type { Int, DecodeLimits } from "./core.js";
