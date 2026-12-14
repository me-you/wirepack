// WebAssembly build of WirePack (the Rust implementation compiled to WebAssembly)
//
//   import { initWasm } from "wirepack/wasm";
//   const wp = await initWasm();                 // Node.js loads the bundled wirepack.wasm; in browsers pass a URL or a fetch result
//   const bytes = wp.encode(obj);
//   const obj2 = wp.decode(bytes);
//   const s = wp.loadSchema(schemaText);         // WirePack Schema
//   const b = s.encode("TrackList", obj);
//
// Data crosses between JS and WASM as JSON text (JSON.stringify / JSON.parse are built into the engine and fast).
// Strings are written straight into WASM memory with TextEncoder.encodeInto to avoid extra copies.

import { WirePackError } from "./core.js";

interface Exports {
  memory: WebAssembly.Memory;
  wp_alloc(len: number): number;
  wp_free(ptr: number, len: number): void;
  wp_out_ptr(): number;
  wp_out_len(): number;
  wp_encode_json_canonical(p: number, n: number): number;
  wp_encode_json(ptr: number, len: number): number;
  wp_decode_json(ptr: number, len: number): number;
  wp_schema_load(ptr: number, len: number): number;
  wp_s_encode_json(h: number, nameLen: number, ptr: number, len: number): number;
  wp_s_decode_json(h: number, nameLen: number, ptr: number, len: number): number;
}

export type WasmSource = BufferSource | WebAssembly.Module | Response | Promise<Response> | URL | string;

const enc = new TextEncoder();
const dec = new TextDecoder();

export class WasmWirePack {
  private x: Exports;
  private inPtr = 0;
  private inCap = 0;

  constructor(instance: WebAssembly.Instance) {
    this.x = instance.exports as unknown as Exports;
  }

  /** Reserves the input buffer on the WASM side (reused) and returns its range */
  private reserve(n: number): Uint8Array {
    if (n > this.inCap) {
      if (this.inCap) this.x.wp_free(this.inPtr, this.inCap);
      this.inCap = Math.max(n, this.inCap * 2, 4096);
      this.inPtr = this.x.wp_alloc(this.inCap);
    }
    return new Uint8Array(this.x.memory.buffer, this.inPtr, n);
  }
  private putString(s: string, prefix = ""): [number, number] {
    // Writes the name (prefix) and the body one after the other
    const max = (prefix.length + s.length) * 3;
    const view = this.reserve(max);
    const a = enc.encodeInto(prefix, view).written;
    const b = enc.encodeInto(s, view.subarray(a)).written;
    return [a, b];
  }
  private putBytes(b: Uint8Array, prefix = ""): [number, number] {
    const view = this.reserve(prefix.length * 3 + b.length);
    const a = enc.encodeInto(prefix, view).written;
    view.set(b, a);
    return [a, b.length];
  }
  private out(status: number): Uint8Array {
    const v = new Uint8Array(this.x.memory.buffer, this.x.wp_out_ptr(), this.x.wp_out_len());
    if (status !== 0) throw new WirePackError(dec.decode(v));
    return v;
  }

  /**
   * JSON text -> WirePack. With canonical, the bytes are the same in every implementation for the same
   * JSON value (keys in UTF-8 byte order, integral decimals up to 2^53 - 1 as integers; SPEC.md §7)
   */
  encodeJson(json: string, opts: { canonical?: boolean } = {}): Uint8Array {
    const [, n] = this.putString(json);
    const status = opts.canonical ? this.x.wp_encode_json_canonical(this.inPtr, n) : this.x.wp_encode_json(this.inPtr, n);
    return this.out(status).slice();
  }
  /** WirePack -> JSON text */
  decodeToJson(bytes: Uint8Array): string {
    const [, n] = this.putBytes(bytes);
    return dec.decode(this.out(this.x.wp_decode_json(this.inPtr, n)));
  }
  /**
   * JavaScript value -> WirePack (goes through JSON.stringify, so bigint is not supported).
   * With canonical, the bytes are the same as `encode(value, { canonical: true })` of the JavaScript build
   * and of every other implementation. JSON text cannot tell an integral JavaScript number above 2^53 - 1
   * from an integer, so such a number is an error in canonical mode (use the JavaScript build for it).
   */
  encode(value: unknown, opts: { canonical?: boolean } = {}): Uint8Array {
    if (!opts.canonical) return this.encodeJson(JSON.stringify(value));
    const json = JSON.stringify(value, (_k, v) => {
      if (typeof v === "number" && Number.isInteger(v) && !Number.isSafeInteger(v) && Math.abs(v) < 1e21) {
        throw new WirePackError("canonical: integral numbers beyond 2^53 - 1 need the JavaScript build of WirePack");
      }
      return v;
    });
    return this.encodeJson(json, { canonical: true });
  }
  /** WirePack -> JavaScript value */
  decode(bytes: Uint8Array): unknown {
    return JSON.parse(this.decodeToJson(bytes));
  }

  /** Loads a schema (.wpsc text) */
  loadSchema(src: string): WasmSchema {
    const [, n] = this.putString(src);
    const h = this.x.wp_schema_load(this.inPtr, n);
    if (h < 0) this.out(1);
    return new WasmSchema(this, h);
  }

  /** @internal */
  sEncode(h: number, name: string, json: string): Uint8Array {
    const [a, b] = this.putString(json, name);
    return this.out(this.x.wp_s_encode_json(h, a, this.inPtr, a + b)).slice();
  }
  /** @internal */
  sDecode(h: number, name: string, bytes: Uint8Array): string {
    const [a, b] = this.putBytes(bytes, name);
    return dec.decode(this.out(this.x.wp_s_decode_json(h, a, this.inPtr, a + b)));
  }
}

export class WasmSchema {
  constructor(private wp: WasmWirePack, private h: number) {}
  encodeJson(message: string, json: string): Uint8Array {
    return this.wp.sEncode(this.h, message, json);
  }
  decodeToJson(message: string, bytes: Uint8Array): string {
    return this.wp.sDecode(this.h, message, bytes);
  }
  encode(message: string, value: unknown): Uint8Array {
    return this.encodeJson(message, JSON.stringify(value));
  }
  decode(message: string, bytes: Uint8Array): unknown {
    return JSON.parse(this.decodeToJson(message, bytes));
  }
}

async function loadBytes(src: WasmSource): Promise<BufferSource | WebAssembly.Module> {
  if (src instanceof WebAssembly.Module || src instanceof ArrayBuffer || ArrayBuffer.isView(src)) return src;
  if (typeof Response !== "undefined" && (src instanceof Response || src instanceof Promise)) {
    return (await src).arrayBuffer();
  }
  const url = typeof src === "string" ? new URL(src, import.meta.url) : (src as URL);
  if (url.protocol === "file:") {
    const fs = await import("node:fs/promises");
    return fs.readFile(url);
  }
  return (await fetch(url)).arrayBuffer();
}

/** Loads the WebAssembly module. Without an argument, loads wirepack.wasm next to this file */
export async function initWasm(source: WasmSource = new URL("./wirepack.wasm", import.meta.url)): Promise<WasmWirePack> {
  const b = await loadBytes(source);
  const instance =
    b instanceof WebAssembly.Module
      ? await WebAssembly.instantiate(b, {})
      : (await WebAssembly.instantiate(b, {})).instance;
  return new WasmWirePack(instance);
}
