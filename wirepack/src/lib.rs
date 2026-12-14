//! # WirePack — Adaptive Binary Serialization Format
//!
//! *Schema optional. Optimization automatic.*
//!
//! WirePack is a binary serialization format for Web API requests and responses.
//! Arrays of objects with the same shape are stored column by column, and every column
//! gets the encoding that fits its values (deltas, dictionaries, shared prefixes and
//! suffixes, timestamps as integers, decimals as integers, booleans as bits).
//!
//! There are two flavors, which share the same column encodings:
//!
//! - **WirePack Dynamic** ([`dynamic`]): no schema. Use it like JSON or MessagePack.
//! - **WirePack Schema** ([`schema`], [`schema_dyn`]): both sides share a `.wpsc` schema,
//!   like Protocol Buffers. Fields can be added and removed at any time.
//!
//! ```
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Serialize, Deserialize, PartialEq, Debug)]
//! struct Track { id: i64, title: String, plays: u32 }
//!
//! let tracks = vec![
//!     Track { id: 1, title: "Intro".into(), plays: 120 },
//!     Track { id: 2, title: "Outro".into(), plays: 98 },
//! ];
//! let bytes = wirepack::to_vec(&tracks).unwrap();
//! let back: Vec<Track> = wirepack::from_slice(&bytes).unwrap();
//! assert_eq!(back, tracks);
//! ```
//!
//! With a schema, either generate Rust structs with `wirepack generate api.wpsc --rust api.rs`
//! and use [`schema::to_vec`] / [`schema::from_slice`], or load the schema at run time with
//! [`schema_dyn::Schema`]. Both produce the same bytes.
//!
//! The wire format is specified in `SPEC.md`. Implementations in Rust, JavaScript,
//! WebAssembly, Kotlin, Swift and Dart all decode each other's output. When the bytes themselves
//! must match (to hash, sign or compare them), use [`encode_canonical`]: every implementation
//! then writes the same bytes for the same JSON value.

pub mod dynamic;
pub mod schema;
pub mod schema_dyn;
pub mod schema_infer;
pub mod schema_lang;
pub mod stream;

#[cfg(test)]
mod test_data;

// Lets generated code (::wirepack::...) also be used inside this crate
extern crate self as wirepack;

pub use dynamic::{
    DecodeLimits, Encoder, Error, KeyDict, R, decode, decode_with_dict, decode_with_limits, encode, encode_canonical,
    encode_with_dict, from_slice, from_slice_with_limits, to_vec, to_vec_canonical,
};

/// The media type for WirePack payloads (`Content-Type` / `Accept`).
pub const MEDIA_TYPE: &str = "application/vnd.wirepack";
