// WirePack Stream: WirePack Dynamic values sent one after another, for streaming responses such as
// AI chat completions or server-sent events. Each frame decodes as soon as it arrives. Keys and strings
// sent in earlier frames are remembered by both sides and referenced by number in later frames.
// Produces the same bytes as the Rust implementation (SPEC.md §6).
//
//   const enc = new StreamEncoder();
//   res.write(enc.encode({ type: "text_delta", text: "Hello" }));   // server
//   res.end(enc.end());
//
//   for await (const chunk of readStream(response.body)) { ... }     // client

import { VERSION, WirePackError, withLimits } from "./core.js";
import { Dec, Enc } from "./dynamic.js";
import type { Options } from "./dynamic.js";

/** The media type for WirePack streams (`Content-Type` / `Accept`). */
export const STREAM_MEDIA_TYPE = "application/vnd.wirepack-stream";
/** First byte of a stream ('W'). */
export const STREAM_MAGIC = 0x57;
/** Number of keys and strings carried over from one frame to the next (each table). */
export const CARRY_LIMIT = 1024;
/** Largest frame accepted by StreamDecoder (64 MiB). */
export const MAX_FRAME = 64 << 20;

function varintBytes(x: number): number[] {
  const out: number[] = [];
  while (x >= 0x80) {
    out.push((x & 0x7f) | 0x80);
    x = Math.floor(x / 128);
  }
  out.push(x);
  return out;
}

/** Encodes values as the frames of a WirePack stream. Send the returned bytes in order. */
export class StreamEncoder {
  private e = new Enc();
  private started = false;
  private keyLimit: number;

  constructor(opts: Options = {}) {
    if (opts.dict) opts.dict.keys.forEach((k, i) => this.e.keys.set(k, i));
    this.keyLimit = Math.max(CARRY_LIMIT, opts.dict ? opts.dict.keys.length : 0);
  }

  /** Encodes a value as the next frame (the first frame also carries the stream header) */
  encode(value: unknown): Uint8Array {
    const e = this.e;
    e.w.reset();
    e.value(value);
    // Carry over only the first entries of each table
    if (e.keys.size > this.keyLimit) for (const [k, i] of e.keys) if (i >= this.keyLimit) e.keys.delete(k);
    if (e.strs.size > CARRY_LIMIT) for (const [s, i] of e.strs) if (i >= CARRY_LIMIT) e.strs.delete(s);
    const head = this.started ? [] : [STREAM_MAGIC, VERSION];
    this.started = true;
    const len = varintBytes(e.w.len);
    const out = new Uint8Array(head.length + len.length + e.w.len);
    out.set(head, 0);
    out.set(len, head.length);
    out.set(e.w.buf.subarray(0, e.w.len), head.length + len.length);
    return out;
  }

  /** The end-of-stream marker (with the header if no frame was written) */
  end(): Uint8Array {
    const out = this.started ? new Uint8Array([0]) : new Uint8Array([STREAM_MAGIC, VERSION, 0]);
    this.started = true;
    return out;
  }
}

/** Decodes a WirePack stream. Push bytes as they arrive, then call next() until it returns undefined. */
export class StreamDecoder {
  private buf = new Uint8Array(0);
  private pos = 0;
  private keys: string[];
  private strs: string[] = [];
  private keyLimit: number;
  private header = false;
  private done = false;
  private limits: Options["limits"];

  constructor(opts: Options = {}) {
    this.limits = opts.limits;
    this.keys = opts.dict ? [...opts.dict.keys] : [];
    this.keyLimit = Math.max(CARRY_LIMIT, this.keys.length);
  }

  /** Adds received bytes (pieces of any size) */
  push(bytes: Uint8Array): void {
    const rest = this.buf.subarray(this.pos);
    const nb = new Uint8Array(rest.length + bytes.length);
    nb.set(rest, 0);
    nb.set(bytes, rest.length);
    this.buf = nb;
    this.pos = 0;
  }

  /** Whether the end-of-stream marker has been read */
  get ended(): boolean {
    return this.done;
  }

  /** Bytes received but not decoded yet (an incomplete frame) */
  get pending(): number {
    return this.buf.length - this.pos;
  }

  /** The next complete frame, or undefined if more bytes are needed or the stream has ended */
  next(): unknown | undefined {
    if (this.done) return undefined;
    const b = this.buf;
    if (!this.header) {
      if (b.length - this.pos < 2) return undefined;
      if (b[this.pos] !== STREAM_MAGIC) throw new WirePackError("not a WirePack stream");
      if (b[this.pos + 1] !== VERSION) throw new WirePackError(`unsupported WirePack stream revision ${b[this.pos + 1]}`);
      this.pos += 2;
      this.header = true;
    }
    let len = 0, mul = 1, i = this.pos;
    for (;;) {
      if (i >= b.length) return undefined;
      const c = b[i++];
      len += (c & 0x7f) * mul;
      mul *= 128;
      if (c < 0x80) break;
      if (mul > 2 ** 49) throw new WirePackError("frame length overflow");
    }
    if (len === 0) {
      this.pos = i;
      this.done = true;
      return undefined;
    }
    if (len > MAX_FRAME) throw new WirePackError("frame too large");
    if (b.length - i < len) return undefined;
    const frame = b.subarray(i, i + len);
    const d = new Dec(frame, [...this.keys]);
    d.strs = [...this.strs];
    const k0 = this.keys.length, s0 = this.strs.length;
    let v: unknown;
    try {
      v = withLimits(this.limits, () => {
        const x = d.value(d.r);
        if (d.r.p !== frame.length) throw new WirePackError("trailing bytes in frame");
        return x;
      });
    } catch (e) {
      if (e instanceof WirePackError) throw e;
      throw new WirePackError(`corrupt data: ${(e as Error).message}`);
    }
    for (let j = k0; j < Math.min(d.keys.length, this.keyLimit); j++) this.keys.push(d.keys[j]);
    for (let j = s0; j < Math.min(d.strs.length, CARRY_LIMIT); j++) this.strs.push(d.strs[j]);
    this.pos = i + len;
    return v;
  }
}

/**
 * Reads a WirePack stream from a ReadableStream (for example `(await fetch(url)).body`) and yields
 * each value as soon as its frame has arrived.
 */
export async function* readStream(body: ReadableStream<Uint8Array>, opts: Options = {}): AsyncGenerator<unknown> {
  const dec = new StreamDecoder(opts);
  const reader = body.getReader();
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (value) {
        dec.push(value);
        for (let v = dec.next(); v !== undefined; v = dec.next()) yield v;
      }
      if (done || dec.ended) break;
    }
  } finally {
    reader.releaseLock();
  }
  if (dec.pending > 0 && !dec.ended) throw new WirePackError("the stream ends inside a frame");
}

