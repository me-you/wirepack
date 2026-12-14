//! WirePack Stream: a sequence of WirePack Dynamic values sent one after another, for streaming
//! responses such as AI chat completions or server-sent events.
//!
//! Each value (a *frame*) can be decoded as soon as it arrives. Keys and strings sent in earlier
//! frames are remembered by both sides and referenced by number in later frames, so the repeated
//! parts of chunks like `{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}`
//! cost one byte each after the first chunk.
//!
//! ```
//! use serde_json::json;
//! use wirepack::stream::{StreamDecoder, StreamEncoder};
//!
//! let mut enc = StreamEncoder::new();
//! let mut wire = Vec::new();
//! for text in ["Hello", ", ", "world"] {
//!     wire.extend(enc.encode(&json!({"type": "text_delta", "text": text})));
//! }
//! wire.extend(enc.end());
//!
//! let mut dec = StreamDecoder::new();
//! dec.push(&wire); // bytes may arrive in pieces of any size
//! let mut texts = Vec::new();
//! while let Some(v) = dec.next().unwrap() {
//!     texts.push(v["text"].as_str().unwrap().to_string());
//! }
//! assert_eq!(texts.concat(), "Hello, world");
//! assert!(dec.is_ended());
//! ```
//!
//! The format is specified in `SPEC.md` (§6). The media type is [`MEDIA_TYPE`].

use crate::dynamic::{DecodeLimits, Enc, KeyDict, Node, P, R, Session, VERSION, Val, to_v};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// The media type for WirePack streams.
pub const MEDIA_TYPE: &str = "application/vnd.wirepack-stream";

/// First byte of a stream ('W').
pub const MAGIC: u8 = 0x57;

/// Number of keys and strings carried over from one frame to the next (each table).
pub const CARRY_LIMIT: usize = 1024;

/// Largest frame accepted by [`StreamDecoder`] (64 MiB).
pub const MAX_FRAME: usize = 64 << 20;

/// Size of the carried key table: the limit, or the shared key dictionary if it is larger
fn key_limit(dict_len: usize) -> usize {
    CARRY_LIMIT.max(dict_len)
}

fn put_varint(buf: &mut Vec<u8>, mut x: u64) {
    while x >= 0x80 {
        buf.push((x as u8) | 0x80);
        x >>= 7;
    }
    buf.push(x as u8);
}

/// Encodes values as the frames of a WirePack stream.
///
/// The first call writes the stream header in front of the first frame. Send the returned bytes
/// in order; call [`StreamEncoder::end`] to mark the end of the stream (optional).
#[derive(Default)]
pub struct StreamEncoder {
    e: Enc,
    started: bool,
    key_limit: usize,
    frame: Vec<u8>,
}

impl std::fmt::Debug for StreamEncoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamEncoder").field("started", &self.started).finish_non_exhaustive()
    }
}

impl StreamEncoder {
    pub fn new() -> Self {
        StreamEncoder { key_limit: CARRY_LIMIT, ..Default::default() }
    }

    /// Starts the key table with a key dictionary shared in advance (the decoder must use the same one)
    pub fn with_dict(dict: &KeyDict) -> Self {
        let mut s = Self::new();
        for (i, k) in dict.keys().iter().enumerate() {
            s.e.keys.insert(k.clone(), i as u64);
        }
        s.key_limit = key_limit(dict.keys().len());
        s
    }

    fn frame_of<T: Val>(&mut self, v: &T) -> Vec<u8> {
        self.e.buf.clear();
        self.e.value(v);
        // Carry over only the first entries of each table
        let (kl, sl) = (self.key_limit as u64, CARRY_LIMIT as u64);
        if self.e.keys.len() as u64 > kl {
            self.e.keys.retain(|_, i| *i < kl);
        }
        if self.e.strs.len() as u64 > sl {
            self.e.strs.retain(|_, i| *i < sl);
        }
        let mut out = std::mem::take(&mut self.frame);
        out.clear();
        if !self.started {
            out.extend_from_slice(&[MAGIC, VERSION]);
            self.started = true;
        }
        put_varint(&mut out, self.e.buf.len() as u64);
        out.extend_from_slice(&self.e.buf);
        out
    }

    /// Encodes a JSON value as the next frame
    pub fn encode(&mut self, v: &Value) -> Vec<u8> {
        self.frame_of(v)
    }

    /// Encodes any `Serialize` type as the next frame
    pub fn to_vec<T: Serialize + ?Sized>(&mut self, t: &T) -> R<Vec<u8>> {
        let v = to_v(t)?;
        Ok(self.frame_of(&v))
    }

    /// The end-of-stream marker (with the header if no frame was written)
    pub fn end(&mut self) -> Vec<u8> {
        let mut out = Vec::with_capacity(3);
        if !self.started {
            out.extend_from_slice(&[MAGIC, VERSION]);
            self.started = true;
        }
        out.push(0);
        out
    }
}

/// Decodes a WirePack stream. Push bytes as they arrive (in pieces of any size) with
/// [`StreamDecoder::push`], then call [`StreamDecoder::next`] until it returns `None`.
#[derive(Debug, Default)]
pub struct StreamDecoder {
    buf: Vec<u8>,
    pos: usize,
    keys: Vec<String>,
    strs: Vec<String>,
    key_limit: usize,
    header: bool,
    ended: bool,
    limits: DecodeLimits,
}

impl StreamDecoder {
    pub fn new() -> Self {
        StreamDecoder { key_limit: CARRY_LIMIT, ..Default::default() }
    }

    /// Starts the key table with a key dictionary shared in advance (the same one as the encoder)
    pub fn with_dict(dict: &KeyDict) -> Self {
        let mut s = Self::new();
        s.keys = dict.keys().to_vec();
        s.key_limit = key_limit(dict.keys().len());
        s
    }

    /// Sets the [`DecodeLimits`] applied to each frame (the default is [`DecodeLimits::DEFAULT`])
    pub fn set_limits(&mut self, limits: DecodeLimits) {
        self.limits = limits;
    }

    /// Adds received bytes
    pub fn push(&mut self, bytes: &[u8]) {
        if self.pos > 0 && self.pos * 2 >= self.buf.len() {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        self.buf.extend_from_slice(bytes);
    }

    /// Whether the end-of-stream marker has been read
    pub fn is_ended(&self) -> bool {
        self.ended
    }

    /// Bytes received but not decoded yet (an incomplete frame)
    pub fn pending(&self) -> usize {
        self.buf.len() - self.pos
    }

    /// The next complete frame, or `None` if more bytes are needed or the stream has ended
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> R<Option<Value>> {
        self.next_as()
    }

    /// Same as [`StreamDecoder::next`], deserializing into any type
    pub fn next_as<T: DeserializeOwned>(&mut self) -> R<Option<T>> {
        if self.ended {
            return Ok(None);
        }
        if !self.header {
            if self.pending() < 2 {
                return Ok(None);
            }
            let (m, v) = (self.buf[self.pos], self.buf[self.pos + 1]);
            if m != MAGIC {
                return Err("not a WirePack stream".into());
            }
            if v != VERSION {
                return Err(format!("unsupported WirePack stream revision {v}").into());
            }
            self.pos += 2;
            self.header = true;
        }
        // Frame length
        let mut len = 0u64;
        let mut shift = 0;
        let mut i = self.pos;
        loop {
            let Some(&c) = self.buf.get(i) else { return Ok(None) };
            i += 1;
            if shift >= 63 {
                return Err("frame length overflow".into());
            }
            len |= ((c & 0x7f) as u64) << shift;
            shift += 7;
            if c < 0x80 {
                break;
            }
        }
        if len == 0 {
            self.pos = i;
            self.ended = true;
            return Ok(None);
        }
        if len as usize > MAX_FRAME {
            return Err("frame too large".into());
        }
        let len = len as usize;
        if self.buf.len() - i < len {
            return Ok(None);
        }
        let frame = &self.buf[i..i + len];
        let (value, new_keys, new_strs) = {
            let _s = Session::begin(&self.limits);
            let mut p = P::new(frame);
            p.keys = self.keys.iter().map(|s| s.as_str()).collect();
            p.strs = self.strs.iter().map(|s| s.as_str()).collect();
            let (k0, s0) = (p.keys.len(), p.strs.len());
            let node: Node<'_> = p.node()?;
            if p.p != frame.len() {
                return Err("trailing bytes in frame".into());
            }
            let value = T::deserialize(&node)?;
            let nk: Vec<String> =
                p.keys[k0..p.keys.len().min(self.key_limit).max(k0)].iter().map(|s| s.to_string()).collect();
            let ns: Vec<String> =
                p.strs[s0..p.strs.len().min(CARRY_LIMIT).max(s0)].iter().map(|s| s.to_string()).collect();
            (value, nk, ns)
        };
        self.keys.extend(new_keys);
        self.strs.extend(new_strs);
        self.pos = i + len;
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    fn chunks() -> Vec<Value> {
        let mut v =
            vec![json!({"type": "message_start", "message": {"id": "msg_01", "model": "m", "role": "assistant"}})];
        for t in ["Hello", ", ", "world", "!", " How", " can", " I", " help", "?"] {
            v.push(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": t}}));
        }
        v.push(json!({"type": "message_stop"}));
        v
    }

    #[test]
    fn roundtrip_in_pieces() {
        let mut enc = StreamEncoder::new();
        let mut wire = Vec::new();
        for c in chunks() {
            wire.extend(enc.encode(&c));
        }
        wire.extend(enc.end());
        for step in [1, 2, 3, 7, 1000] {
            let mut dec = StreamDecoder::new();
            let mut got = Vec::new();
            for piece in wire.chunks(step) {
                dec.push(piece);
                while let Some(v) = dec.next().unwrap() {
                    got.push(v);
                }
            }
            assert_eq!(got, chunks(), "step {step}");
            assert!(dec.is_ended());
            assert_eq!(dec.pending(), 0);
        }
    }

    #[test]
    fn later_frames_are_small() {
        let mut enc = StreamEncoder::new();
        let c = chunks();
        let first = enc.encode(&c[1]).len();
        let second = enc.encode(&c[2]).len();
        let json = serde_json::to_vec(&c[2]).unwrap().len();
        assert!(second * 4 < json, "second frame {second} B, JSON {json} B");
        assert!(second < first);
    }

    #[test]
    fn carry_limit_keeps_both_sides_in_sync() {
        let mut enc = StreamEncoder::new();
        let mut dec = StreamDecoder::new();
        for i in 0..3000 {
            let v = json!({"k": format!("s{i}"), "same": "repeated", format!("key{}", i % 1500): i});
            dec.push(&enc.encode(&v));
            assert_eq!(dec.next().unwrap(), Some(v));
        }
        assert!(dec.strs.len() <= CARRY_LIMIT && dec.keys.len() <= CARRY_LIMIT);
    }

    #[test]
    fn typed_frames_and_dict() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct Delta {
            r#type: String,
            text: String,
        }
        let dict = KeyDict::new(vec!["type".into(), "text".into()]);
        let mut enc = StreamEncoder::with_dict(&dict);
        let mut dec = StreamDecoder::with_dict(&dict);
        for t in ["a", "b"] {
            dec.push(&enc.to_vec(&Delta { r#type: "text_delta".into(), text: t.into() }).unwrap());
            let d: Delta = dec.next_as().unwrap().unwrap();
            assert_eq!(d.text, t);
        }
    }

    #[test]
    fn rejects_garbage() {
        let mut dec = StreamDecoder::new();
        dec.push(b"{\"a\":1}");
        assert!(dec.next().is_err());
        let mut enc = StreamEncoder::new();
        let mut wire = enc.encode(&json!({"a": [1, 2, 3], "b": "x"}));
        let n = wire.len();
        for i in 2..n {
            for bit in 0..8 {
                wire[i] ^= 1 << bit;
                let mut dec = StreamDecoder::new();
                dec.push(&wire);
                let _ = dec.next();
                wire[i] ^= 1 << bit;
            }
        }
    }
}
