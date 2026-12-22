//! WirePack Dynamic: a self-describing binary format (like MessagePack) with a key table,
//! column storage for arrays of same-shaped objects, and the best encoding for each column.
//!
//! Main techniques:
//! - Key names are written once as strings and then referenced by number (a key dictionary can also be shared in advance)
//! - Arrays of objects with the same keys are stored as a "table", column by column
//! - Integer columns: plain or delta, whichever is smaller (zigzag varints)
//! - Decimal columns: stored as integers when 10^k times the value is an integer (e.g. 4.3 -> 43, k = 1)
//! - Boolean columns: one bit per value
//! - String columns: plain / dictionary / shared prefix and suffix removed (integer column if the rest is digits) / ISO 8601 timestamps as integers
//! - Columns with null: a presence bitmap + a column of the non-null values
//! - List columns: a column of lengths + a column of all elements
//!
//! API
//! - Dynamic values: [`encode`]`(&serde_json::Value)` / [`decode`]`(&[u8]) -> Value`
//! - Typed (serde): [`to_vec`]`(&T)` / [`from_slice`]`::<T>(&[u8])`.
//!   Decoding borrows strings directly from the input buffer and builds no intermediate JSON value.

use serde::{Deserialize, Serialize, de, ser};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hasher};

// ---------- errors ----------

#[derive(Debug)]
pub struct Error(String);
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl ser::Error for Error {
    fn custom<T: fmt::Display>(m: T) -> Self {
        Error(m.to_string())
    }
}
impl de::Error for Error {
    fn custom<T: fmt::Display>(m: T) -> Self {
        Error(m.to_string())
    }
}
impl From<&str> for Error {
    fn from(s: &str) -> Self {
        Error(s.to_owned())
    }
}
impl From<String> for Error {
    fn from(s: String) -> Self {
        Error(s)
    }
}
pub type R<T> = Result<T, Error>;

// ---------- fast hash ----------

/// Fast hash for short keys (equivalent to FxHash)
#[derive(Default)]
pub(crate) struct Fx(u64);
impl Hasher for Fx {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        let mut c = bytes.chunks_exact(8);
        for w in &mut c {
            h = (h.rotate_left(5) ^ u64::from_le_bytes(w.try_into().unwrap())).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
        for &b in c.remainder() {
            h = (h.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
        self.0 = h;
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}
pub(crate) type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;

// ---------- constants ----------

/// Format revision 2 added maps, tables whose rows have different keys, and tuple columns (the decoder reads revisions 1 and 2)
pub(crate) const VERSION: u8 = 2;
const VERSION_1: u8 = 1;

// value tags
const T_NULL: u8 = 0x00;
const T_FALSE: u8 = 0x01;
const T_TRUE: u8 = 0x02;
const T_INT: u8 = 0x03;
const T_F32: u8 = 0x04;
const T_F64: u8 = 0x05;
const T_STR: u8 = 0x06;
const T_STR_REF: u8 = 0x07;
const T_ARR: u8 = 0x08;
const T_OBJ: u8 = 0x09;
const T_TABLE: u8 = 0x0A;
const T_U64: u8 = 0x0B;
const T_COLARR: u8 = 0x0C; // array stored as a column: varint count + column
const T_MAP: u8 = 0x0D; // object keyed by IDs or names: varint count + column of key strings + column of values
const FIXSTR: u8 = 0x20; // 0x20..=0x3F => new string of 0..31 bytes
const FIXOBJ: u8 = 0x60; // 0x60..=0x6F => object with 0..15 entries
const FIXARR: u8 = 0x70; // 0x70..=0x7F => array with 0..15 elements
const SMALL_BASE: u8 = 0x80; // 0x80..=0xFF => integer -16..=111
const SMALL_MIN: i64 = -16;
const SMALL_MAX: i64 = 111;

// column tags
const C_GENERIC: u8 = 0;
const C_NULLABLE: u8 = 1;
const C_ALLNULL: u8 = 2;
const C_BOOL: u8 = 3;
const C_INT: u8 = 4;
const C_F32: u8 = 5;
const C_F64: u8 = 6;
const C_DEC: u8 = 7;
const C_STR_RAW: u8 = 8;
const C_STR_DICT: u8 = 9;
const C_STR_AFFIX: u8 = 10;
const C_STR_ISO: u8 = 11;
const C_TABLE: u8 = 12;
const C_LIST: u8 = 13;
/// Table column for a key present in only some rows: presence bits + column of the values in those rows
const C_SPARSE: u8 = 14;
/// Column of same-length arrays (tuples): varint length L + L columns, one per position
const C_TUPLE: u8 = 15;

const I_RAW: u8 = 0;
const I_DELTA: u8 = 1;

// ---------- shared utilities ----------

#[inline]
fn put_varint(buf: &mut Vec<u8>, mut x: u64) {
    while x >= 0x80 {
        buf.push((x as u8) | 0x80);
        x >>= 7;
    }
    buf.push(x as u8);
}
#[inline]
fn varint_len(mut x: u64) -> usize {
    let mut n = 1;
    while x >= 0x80 {
        x >>= 7;
        n += 1;
    }
    n
}
#[inline]
fn zz(x: i64) -> u64 {
    ((x << 1) ^ (x >> 63)) as u64
}
#[inline]
fn unzz(x: u64) -> i64 {
    ((x >> 1) as i64) ^ -((x & 1) as i64)
}

/// Encoding and byte size of an integer column (plain / delta)
fn ints_plan(xs: &[i64]) -> (u8, usize) {
    let raw: usize = xs.iter().map(|&x| varint_len(zz(x))).sum();
    let mut delta = 0usize;
    let mut prev = 0i64;
    for &x in xs {
        delta += varint_len(zz(x.wrapping_sub(prev)));
        prev = x;
    }
    if delta < raw { (I_DELTA, delta + 1) } else { (I_RAW, raw + 1) }
}

pub fn bitmap(buf: &mut Vec<u8>, bits: impl Iterator<Item = bool>) {
    let mut cur = 0u8;
    let mut i = 0;
    for b in bits {
        if b {
            cur |= 1 << (i & 7);
        }
        i += 1;
        if i & 7 == 0 {
            buf.push(cur);
            cur = 0;
        }
    }
    if i & 7 != 0 {
        buf.push(cur);
    }
}

// ---------- ISO 8601 timestamps ----------

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
fn num(b: &[u8]) -> Option<i64> {
    let mut v = 0i64;
    for &c in b {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as i64;
    }
    Some(v)
}
/// "YYYY-MM-DDTHH:MM:SSZ" (variant 0, seconds) or "YYYY-MM-DDTHH:MM:SS.mmmZ" (variant 1, milliseconds)
pub fn parse_iso(s: &str) -> Option<(u8, i64)> {
    let b = s.as_bytes();
    let variant = match b.len() {
        20 => 0,
        24 => 1,
        _ => return None,
    };
    if b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[13] != b':' || b[16] != b':' || b[b.len() - 1] != b'Z' {
        return None;
    }
    let (y, mo, d) = (num(&b[0..4])?, num(&b[5..7])?, num(&b[8..10])?);
    let (h, mi, se) = (num(&b[11..13])?, num(&b[14..16])?, num(&b[17..19])?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 59 {
        return None;
    }
    // Reject dates that do not exist (February 30, ...). The digits are fixed-width, so formatting always gives back the same string
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let mdays = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][(mo - 1) as usize];
    if d > mdays {
        return None;
    }
    let secs = days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se;
    let v = if variant == 1 {
        if b[19] != b'.' {
            return None;
        }
        secs * 1000 + num(&b[20..23])?
    } else {
        secs
    };
    Some((variant, v))
}
pub fn format_iso(variant: u8, v: i64) -> String {
    let (secs, ms) = if variant == 1 { (v.div_euclid(1000), v.rem_euclid(1000)) } else { (v, 0) };
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    let (h, mi, s) = (rem / 3600, rem % 3600 / 60, rem % 60);
    if variant == 1 {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{ms:03}Z")
    } else {
        format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
    }
}

/// Returns the value of a decimal integer without leading zeros ("0" is allowed)
fn canonical_int(b: &[u8]) -> Option<i64> {
    if b.is_empty() || b.len() > 18 || (b.len() > 1 && b[0] == b'0') {
        return None;
    }
    num(b)
}

// =====================================================================
// Encoding
// =====================================================================

/// Kinds of values the encoder handles
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum K {
    Null,
    Bool,
    Int,
    U64,
    F64,
    Str,
    Arr,
    Obj,
}

/// Values the encoder can read (implemented for serde_json::Value and for V, a light value built from structs)
pub(crate) trait Val: Sized {
    fn kind(&self) -> K;
    fn b(&self) -> bool;
    fn i(&self) -> i64;
    fn u(&self) -> u64;
    fn f(&self) -> f64;
    fn s(&self) -> &str;
    fn arr(&self) -> &[Self];
    fn obj_len(&self) -> usize;
    fn each_kv<'s>(&'s self, f: &mut dyn FnMut(&'s str, &'s Self));
}

impl Val for Value {
    #[inline]
    fn kind(&self) -> K {
        match self {
            Value::Null => K::Null,
            Value::Bool(_) => K::Bool,
            Value::Number(n) => {
                if n.is_f64() {
                    K::F64
                } else if n.as_i64().is_some() {
                    K::Int
                } else {
                    K::U64
                }
            }
            Value::String(_) => K::Str,
            Value::Array(_) => K::Arr,
            Value::Object(_) => K::Obj,
        }
    }
    fn b(&self) -> bool {
        self.as_bool().unwrap()
    }
    fn i(&self) -> i64 {
        self.as_i64().unwrap()
    }
    fn u(&self) -> u64 {
        self.as_u64().unwrap()
    }
    fn f(&self) -> f64 {
        self.as_f64().unwrap()
    }
    fn s(&self) -> &str {
        self.as_str().unwrap()
    }
    fn arr(&self) -> &[Self] {
        self.as_array().unwrap()
    }
    fn obj_len(&self) -> usize {
        self.as_object().unwrap().len()
    }
    fn each_kv<'s>(&'s self, f: &mut dyn FnMut(&'s str, &'s Self)) {
        for (k, v) in self.as_object().unwrap() {
            f(k, v);
        }
    }
}

/// A light intermediate value built by serializing a struct.
/// Keys borrow the struct field names (&'static str) and no BTreeMap is built.
pub enum V {
    Null,
    Bool(bool),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    Arr(Vec<V>),
    Obj(Vec<(Cow<'static, str>, V)>),
}

impl Val for V {
    #[inline]
    fn kind(&self) -> K {
        match self {
            V::Null => K::Null,
            V::Bool(_) => K::Bool,
            V::I64(_) => K::Int,
            V::U64(_) => K::U64,
            V::F64(_) => K::F64,
            V::Str(_) => K::Str,
            V::Arr(_) => K::Arr,
            V::Obj(_) => K::Obj,
        }
    }
    fn b(&self) -> bool {
        matches!(self, V::Bool(true))
    }
    fn i(&self) -> i64 {
        if let V::I64(x) = self { *x } else { unreachable!() }
    }
    fn u(&self) -> u64 {
        if let V::U64(x) = self { *x } else { unreachable!() }
    }
    fn f(&self) -> f64 {
        if let V::F64(x) = self { *x } else { unreachable!() }
    }
    fn s(&self) -> &str {
        if let V::Str(x) = self { x } else { unreachable!() }
    }
    fn arr(&self) -> &[Self] {
        if let V::Arr(x) = self { x } else { unreachable!() }
    }
    fn obj_len(&self) -> usize {
        if let V::Obj(x) = self { x.len() } else { unreachable!() }
    }
    fn each_kv<'s>(&'s self, f: &mut dyn FnMut(&'s str, &'s Self)) {
        if let V::Obj(x) = self {
            for (k, v) in x {
                f(k, v);
            }
        }
    }
}

/// Whether all values have the same broad kind (number / string / boolean / array)
fn uniform_group<T: Val>(a: &[T]) -> bool {
    fn group(k: K) -> u8 {
        match k {
            K::Int | K::F64 => 1,
            K::Str => 2,
            K::Bool => 3,
            K::Arr => 4,
            _ => 0,
        }
    }
    let g = group(a[0].kind());
    g != 0 && a.iter().all(|x| group(x.kind()) == g)
}

fn uniform_group_refs<T: Val>(a: &[&T]) -> bool {
    fn group(k: K) -> u8 {
        match k {
            K::Int | K::F64 => 1,
            K::Str => 2,
            K::Bool => 3,
            K::Arr => 4,
            _ => 0,
        }
    }
    let g = group(a[0].kind());
    g != 0 && a.iter().all(|x| group(x.kind()) == g)
}

fn table_keys<'a, T: Val>(rows: &[&'a T]) -> Option<Vec<&'a str>> {
    let first = rows.first()?;
    if first.kind() != K::Obj {
        return None;
    }
    let mut keys: Vec<&'a str> = Vec::with_capacity(first.obj_len());
    first.each_kv(&mut |k, _| keys.push(k));
    for r in &rows[1..] {
        if r.kind() != K::Obj || r.obj_len() != keys.len() {
            return None;
        }
        let mut ok = true;
        let mut j = 0;
        r.each_kv(&mut |k, _| {
            if ok && keys[j] != k {
                ok = false;
            }
            j += 1;
        });
        if !ok {
            return None;
        }
    }
    Some(keys)
}

/// Keys of all rows (in order of first appearance) for a table of objects whose keys differ by row.
/// Used only when each row has at least half of all keys (sparser tables are smaller without presence bits)
fn union_keys<'a, T: Val>(rows: &[&'a T]) -> Option<Vec<&'a str>> {
    let mut idx: FxMap<&'a str, ()> = FxMap::default();
    let mut keys: Vec<&'a str> = Vec::new();
    let mut total = 0usize;
    for r in rows {
        if r.kind() != K::Obj {
            return None;
        }
        total += r.obj_len();
        r.each_kv(&mut |k, _| {
            if idx.insert(k, ()).is_none() {
                keys.push(k);
            }
        });
    }
    if keys.is_empty() || total * 2 < rows.len() * keys.len() {
        return None;
    }
    Some(keys)
}

fn is_ident(k: &str) -> bool {
    let b = k.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// Whether an object is a map keyed by IDs or names (stored as a column of keys + a column of values).
/// True for 8 or more entries with a key that is not a valid name or 64 or more entries, when the values have the same shape
fn map_like<T: Val>(v: &T) -> bool {
    let n = v.obj_len();
    if n < 8 {
        return false;
    }
    let mut ident = true;
    let mut vals: Vec<&T> = Vec::with_capacity(n);
    v.each_kv(&mut |k, x| {
        if ident && !is_ident(k) {
            ident = false;
        }
        vals.push(x);
    });
    if ident && n < 64 {
        return false;
    }
    if vals[0].kind() == K::Obj {
        return table_keys(&vals).is_some() || union_keys(&vals).is_some();
    }
    let g = |k: K| match k {
        K::Int | K::F64 => 1,
        K::Str => 2,
        K::Bool => 3,
        K::Arr => 4,
        _ => 0,
    };
    let g0 = g(vals[0].kind());
    g0 != 0 && vals.iter().all(|x| g(x.kind()) == g0)
}

/// A key dictionary shared by the sender and the receiver in advance.
/// Keys in the dictionary are referenced by number (usually one byte) from the first message.
#[derive(Clone, Default)]
pub struct KeyDict {
    keys: Vec<String>,
}
impl KeyDict {
    /// Builds a dictionary from a list of keys (share this exact list with other implementations such as JavaScript)
    pub fn new(keys: Vec<String>) -> Self {
        KeyDict { keys }
    }
    pub fn keys(&self) -> &[String] {
        &self.keys
    }
    /// Builds a dictionary from all keys that appear in sample values
    pub fn learn<'a>(samples: impl IntoIterator<Item = &'a Value>) -> Self {
        fn walk(v: &Value, seen: &mut FxMap<String, ()>, out: &mut Vec<String>) {
            match v {
                Value::Object(m) => {
                    for (k, x) in m {
                        if !seen.contains_key(k) {
                            seen.insert(k.clone(), ());
                            out.push(k.clone());
                        }
                        walk(x, seen, out);
                    }
                }
                Value::Array(a) => a.iter().for_each(|x| walk(x, seen, out)),
                _ => {}
            }
        }
        let mut seen = FxMap::default();
        let mut keys = Vec::new();
        for v in samples {
            walk(v, &mut seen, &mut keys);
        }
        KeyDict { keys }
    }
}

/// The encoding chosen for a column (reused for the next message when the encoder is reused)
#[derive(Clone)]
enum Plan {
    Unset,
    Int(u8),
    Dec(u8),
    StrIso(u8),
    StrRaw,
    StrDict,
    StrAffixInt { pre: Vec<u8>, suf: Vec<u8> },
}

/// A remembered encoding and the row count at that time (not used for data with a very different row count)
#[derive(Clone)]
struct PlanSlot {
    plan: Plan,
    rows: usize,
}

#[derive(Default)]
pub struct Enc {
    pub buf: Vec<u8>,
    pub(crate) keys: FxMap<String, u64>,
    pub(crate) strs: FxMap<String, u64>,
    plans: Vec<PlanSlot>,
    ord: usize,
    use_plans: bool,
}

/// A reusable encoder. It remembers the encoding chosen for each column, and for the next
/// message it only checks whether that encoding still works (skipping the comparison of candidates).
/// Columns are remembered by order of appearance, so create one encoder per message type (for example, per API endpoint).
/// The remembered encodings are only hints: if one no longer fits, a new one is chosen, so the output always decodes correctly.
#[derive(Default)]
pub struct Encoder {
    e: Enc,
    msgs: u64,
}
impl Encoder {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn begin(&mut self) -> &mut Enc {
        self.msgs += 1;
        if self.msgs % 16 == 0 {
            // Choose again from time to time so the encoder follows changes in the data
            self.e.plans.clear();
        }
        let cap = self.e.buf.capacity().max(1024);
        self.e.buf = Vec::with_capacity(cap);
        self.e.keys.clear();
        self.e.strs.clear();
        self.e.ord = 0;
        self.e.use_plans = true;
        self.e.buf.push(VERSION);
        &mut self.e
    }
    pub fn finish(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.e.buf)
    }
    pub fn encode(&mut self, v: &Value) -> Vec<u8> {
        self.begin().value(v);
        self.finish()
    }
    pub fn to_vec<T: Serialize + ?Sized>(&mut self, t: &T) -> R<Vec<u8>> {
        let v = t.serialize(VSer)?;
        self.begin().value(&v);
        Ok(self.finish())
    }
}

fn encode_val<T: Val>(v: &T, dict: Option<&KeyDict>) -> Vec<u8> {
    let mut e = Enc::default();
    if let Some(d) = dict {
        for (i, k) in d.keys.iter().enumerate() {
            e.keys.insert(k.clone(), i as u64);
        }
    }
    e.buf.reserve(1024);
    e.buf.push(VERSION);
    e.value(v);
    e.buf
}

/// Serializes a value into the light intermediate form used by the encoder
pub(crate) fn to_v<T: Serialize + ?Sized>(t: &T) -> R<V> {
    t.serialize(VSer)
}

/// Encodes a dynamic JSON value
pub fn encode(v: &Value) -> Vec<u8> {
    encode_val(v, None)
}
pub fn encode_with_dict(v: &Value, dict: &KeyDict) -> Vec<u8> {
    encode_val(v, Some(dict))
}
/// Encodes any `Serialize` type, such as a struct (without going through a JSON value)
pub fn to_vec<T: Serialize + ?Sized>(t: &T) -> R<Vec<u8>> {
    Ok(encode_val(&t.serialize(VSer)?, None))
}
pub fn to_vec_with_dict<T: Serialize + ?Sized>(t: &T, dict: &KeyDict) -> R<Vec<u8>> {
    Ok(encode_val(&t.serialize(VSer)?, Some(dict)))
}

// ---------- canonical form ----------

/// Largest integer a JavaScript number holds exactly (2^53 - 1)
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// Builds the canonical form of a value (see [`encode_canonical`])
fn canonical<T: Val>(v: &T) -> V {
    match v.kind() {
        K::Null => V::Null,
        K::Bool => V::Bool(v.b()),
        K::Int => V::I64(v.i()),
        K::U64 => V::U64(v.u()),
        K::F64 => {
            let f = v.f();
            // An integral decimal in the range every implementation holds exactly is an integer (-0 is 0)
            if f.fract() == 0.0 && f.abs() <= MAX_SAFE_INTEGER { V::I64(f as i64) } else { V::F64(f) }
        }
        K::Str => V::Str(v.s().to_owned()),
        K::Arr => V::Arr(v.arr().iter().map(canonical).collect()),
        K::Obj => {
            let mut kv: Vec<(Cow<'static, str>, V)> = Vec::with_capacity(v.obj_len());
            v.each_kv(&mut |k, x| kv.push((Cow::Owned(k.to_owned()), canonical(x))));
            // Keys in UTF-8 byte order (the same as code point order)
            kv.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            V::Obj(kv)
        }
    }
}

/// Encodes a value in **canonical form**: every implementation (Rust, JavaScript, WebAssembly,
/// Kotlin, Swift, Dart) produces the same bytes for the same JSON value, and so does every call.
///
/// - object keys are written in UTF-8 byte order (whatever the order of the input),
/// - a decimal with an integral value of at most 2^53 - 1 in magnitude is written as an integer
///   (`1.0` and `1` give the same bytes; `-0.0` is `0`),
/// - no encoding remembered from earlier messages is used (unlike a reused [`Encoder`]).
///
/// Decoding is the same as for [`encode`]. The canonical bytes can be hashed, signed or compared.
pub fn encode_canonical(v: &Value) -> Vec<u8> {
    encode_val(&canonical(v), None)
}
/// [`encode_canonical`] with a key dictionary shared in advance
pub fn encode_canonical_with_dict(v: &Value, dict: &KeyDict) -> Vec<u8> {
    encode_val(&canonical(v), Some(dict))
}
/// [`encode_canonical`] for any `Serialize` type, such as a struct
pub fn to_vec_canonical<T: Serialize + ?Sized>(t: &T) -> R<Vec<u8>> {
    Ok(encode_val(&canonical(&t.serialize(VSer)?), None))
}

impl Enc {
    /// Takes the next column number and returns the remembered encoding
    fn slot(&mut self, rows: usize) -> Option<(usize, usize)> {
        if !self.use_plans {
            return None;
        }
        let o = self.ord;
        self.ord += 1;
        if self.plans.len() <= o {
            self.plans.resize(o + 1, PlanSlot { plan: Plan::Unset, rows: 0 });
        }
        Some((o, rows))
    }
    fn plan(&self, slot: Option<(usize, usize)>) -> &Plan {
        match slot {
            // Use the remembered encoding if the row count is between half and twice the remembered one
            Some((o, rows)) if self.plans[o].rows <= rows * 2 && rows <= self.plans[o].rows * 2 => &self.plans[o].plan,
            _ => &Plan::Unset,
        }
    }
    fn set_plan(&mut self, slot: Option<(usize, usize)>, p: Plan) {
        if let Some((o, rows)) = slot {
            self.plans[o] = PlanSlot { plan: p, rows };
        }
    }

    fn key(&mut self, k: &str) {
        if let Some(&i) = self.keys.get(k) {
            put_varint(&mut self.buf, i << 1);
        } else {
            put_varint(&mut self.buf, ((k.len() as u64) << 1) | 1);
            self.buf.extend_from_slice(k.as_bytes());
            let id = self.keys.len() as u64;
            self.keys.insert(k.to_owned(), id);
        }
    }

    fn string(&mut self, s: &str) {
        if let Some(&i) = self.strs.get(s) {
            self.buf.push(T_STR_REF);
            put_varint(&mut self.buf, i);
        } else {
            if s.len() < 32 {
                self.buf.push(FIXSTR + s.len() as u8);
            } else {
                self.buf.push(T_STR);
                put_varint(&mut self.buf, s.len() as u64);
            }
            self.buf.extend_from_slice(s.as_bytes());
            let id = self.strs.len() as u64;
            self.strs.insert(s.to_owned(), id);
        }
    }

    pub(crate) fn value<T: Val>(&mut self, v: &T) {
        match v.kind() {
            K::Null => self.buf.push(T_NULL),
            K::Bool => self.buf.push(if v.b() { T_TRUE } else { T_FALSE }),
            K::Int => {
                let i = v.i();
                if (SMALL_MIN..=SMALL_MAX).contains(&i) {
                    self.buf.push(SMALL_BASE + (i - SMALL_MIN) as u8);
                } else {
                    self.buf.push(T_INT);
                    put_varint(&mut self.buf, zz(i));
                }
            }
            K::U64 => {
                self.buf.push(T_U64);
                put_varint(&mut self.buf, v.u());
            }
            K::F64 => {
                let f = v.f();
                if (f as f32) as f64 == f {
                    self.buf.push(T_F32);
                    self.buf.extend_from_slice(&(f as f32).to_le_bytes());
                } else {
                    self.buf.push(T_F64);
                    self.buf.extend_from_slice(&f.to_le_bytes());
                }
            }
            K::Str => self.string(v.s()),
            K::Arr => {
                let a = v.arr();
                if a.len() >= 2 {
                    let rows: Vec<&T> = a.iter().collect();
                    if let Some(keys) = table_keys(&rows) {
                        self.buf.push(T_TABLE);
                        put_varint(&mut self.buf, a.len() as u64);
                        self.table(&rows, &keys);
                        return;
                    }
                    if let Some(keys) = union_keys(&rows) {
                        self.buf.push(T_TABLE);
                        put_varint(&mut self.buf, a.len() as u64);
                        self.sparse_table(&rows, &keys);
                        return;
                    }
                }
                // Arrays of only numbers, only strings, only booleans or only arrays are stored as one column (coordinates, ...)
                if a.len() >= 2 && uniform_group(a) {
                    let rows: Vec<&T> = a.iter().collect();
                    self.buf.push(T_COLARR);
                    put_varint(&mut self.buf, a.len() as u64);
                    self.column(&rows);
                    return;
                }
                if a.len() < 16 {
                    self.buf.push(FIXARR + a.len() as u8);
                } else {
                    self.buf.push(T_ARR);
                    put_varint(&mut self.buf, a.len() as u64);
                }
                for x in a {
                    self.value(x);
                }
            }
            K::Obj => {
                let n = v.obj_len();
                if map_like(v) {
                    let mut ks: Vec<&str> = Vec::with_capacity(n);
                    let mut vs: Vec<&T> = Vec::with_capacity(n);
                    v.each_kv(&mut |k, x| {
                        ks.push(k);
                        vs.push(x);
                    });
                    self.buf.push(T_MAP);
                    put_varint(&mut self.buf, n as u64);
                    self.str_column(&ks);
                    self.column(&vs);
                    return;
                }
                if n < 16 {
                    self.buf.push(FIXOBJ + n as u8);
                } else {
                    self.buf.push(T_OBJ);
                    put_varint(&mut self.buf, n as u64);
                }
                v.each_kv(&mut |k, x| {
                    self.key(k);
                    self.value(x);
                });
            }
        }
    }

    fn table<T: Val>(&mut self, rows: &[&T], keys: &[&str]) {
        put_varint(&mut self.buf, keys.len() as u64);
        // Every row has the same keys in the same order, so each row's values go to the columns in turn
        let mut cols: Vec<Vec<&T>> = (0..keys.len()).map(|_| Vec::with_capacity(rows.len())).collect();
        for r in rows {
            let mut j = 0;
            r.each_kv(&mut |_, v| {
                cols[j].push(v);
                j += 1;
            });
        }
        for (k, col) in keys.iter().zip(&cols) {
            self.key(k);
            self.column(col);
        }
    }

    /// A table whose rows have different keys. A column for a key present in only some rows is presence bits + the values in those rows
    fn sparse_table<T: Val>(&mut self, rows: &[&T], keys: &[&str]) {
        put_varint(&mut self.buf, keys.len() as u64);
        let pos: FxMap<&str, usize> = keys.iter().enumerate().map(|(i, k)| (*k, i)).collect();
        let mut cols: Vec<Vec<&T>> = (0..keys.len()).map(|_| Vec::new()).collect();
        let mut present: Vec<Vec<bool>> = (0..keys.len()).map(|_| vec![false; rows.len()]).collect();
        for (i, r) in rows.iter().enumerate() {
            r.each_kv(&mut |k, v| {
                let j = pos[k];
                cols[j].push(v);
                present[j][i] = true;
            });
        }
        for ((k, col), pr) in keys.iter().zip(&cols).zip(&present) {
            self.key(k);
            if col.len() < rows.len() {
                self.buf.push(C_SPARSE);
                bitmap(&mut self.buf, pr.iter().copied());
            }
            self.column(col);
        }
    }

    pub fn ints(&mut self, xs: &[i64]) {
        let (mode, _) = ints_plan(xs);
        self.ints_mode(xs, mode);
    }
    /// Integer column. If the encoding (plain / delta) is remembered, it is used without comparing
    pub fn int_col(&mut self, xs: &[i64]) {
        let slot = self.slot(xs.len());
        let mode = match self.plan(slot) {
            Plan::Int(m) => *m,
            _ => {
                let m = ints_plan(xs).0;
                self.set_plan(slot, Plan::Int(m));
                m
            }
        };
        self.ints_mode(xs, mode);
    }
    fn ints_mode(&mut self, xs: &[i64], mode: u8) {
        self.buf.push(mode);
        let mut prev = 0i64;
        for &x in xs {
            let v = if mode == I_DELTA { x.wrapping_sub(prev) } else { x };
            put_varint(&mut self.buf, zz(v));
            prev = x;
        }
    }

    fn column<T: Val>(&mut self, vals: &[&T]) {
        let n = vals.len();
        let nulls = vals.iter().filter(|v| v.kind() == K::Null).count();
        if nulls == n {
            self.buf.push(C_ALLNULL);
            return;
        }
        if nulls > 0 {
            self.buf.push(C_NULLABLE);
            bitmap(&mut self.buf, vals.iter().map(|v| v.kind() != K::Null));
            let nn: Vec<&T> = vals.iter().copied().filter(|v| v.kind() != K::Null).collect();
            self.column(&nn);
            return;
        }
        let k0 = vals[0].kind();
        let same = vals.iter().all(|v| v.kind() == k0);
        if same {
            match k0 {
                K::Bool => {
                    self.buf.push(C_BOOL);
                    bitmap(&mut self.buf, vals.iter().map(|v| v.b()));
                    return;
                }
                K::Int => {
                    let xs: Vec<i64> = vals.iter().map(|v| v.i()).collect();
                    self.buf.push(C_INT);
                    self.int_col(&xs);
                    return;
                }
                K::F64 => {
                    let fs: Vec<f64> = vals.iter().map(|v| v.f()).collect();
                    self.floats(&fs);
                    return;
                }
                K::Str => {
                    let ss: Vec<&str> = vals.iter().map(|v| v.s()).collect();
                    self.str_column(&ss);
                    return;
                }
                K::Obj => {
                    if let Some(keys) = table_keys(vals) {
                        self.buf.push(C_TABLE);
                        self.table(vals, &keys);
                        return;
                    }
                    if let Some(keys) = union_keys(vals) {
                        self.buf.push(C_TABLE);
                        self.sparse_table(vals, &keys);
                        return;
                    }
                }
                K::Arr => {
                    // Same-length arrays with different types by position (tuples) are stored as one column per position
                    let l = vals[0].arr().len();
                    if (2..=64).contains(&l) && vals.iter().all(|v| v.arr().len() == l) {
                        let flat: Vec<&T> = vals.iter().flat_map(|v| v.arr().iter()).collect();
                        // If they contain objects, flattening them into a table is smaller
                        if !uniform_group_refs(&flat) && flat.iter().all(|x| x.kind() != K::Obj) {
                            self.buf.push(C_TUPLE);
                            put_varint(&mut self.buf, l as u64);
                            for j in 0..l {
                                let col: Vec<&T> = vals.iter().map(|v| &v.arr()[j]).collect();
                                self.column(&col);
                            }
                            return;
                        }
                    }
                    self.buf.push(C_LIST);
                    let lens: Vec<i64> = vals.iter().map(|v| v.arr().len() as i64).collect();
                    self.ints(&lens);
                    let flat: Vec<&T> = vals.iter().flat_map(|v| v.arr().iter()).collect();
                    self.column(&flat);
                    return;
                }
                _ => {}
            }
        }
        // A column of mixed integers and decimals is treated as decimals (JSON and JavaScript easily lose the difference between 2.0 and 2; same rule as the JS implementation)
        const EXACT: i64 = 1 << 53;
        if !same
            && vals.iter().all(|v| match v.kind() {
                K::F64 => true,
                K::Int => (-EXACT..=EXACT).contains(&v.i()),
                _ => false,
            })
        {
            let fs: Vec<f64> = vals.iter().map(|v| if v.kind() == K::Int { v.i() as f64 } else { v.f() }).collect();
            self.floats(&fs);
            return;
        }
        self.buf.push(C_GENERIC);
        for v in vals {
            self.value(*v);
        }
    }

    pub fn floats(&mut self, fs: &[f64]) {
        let slot = self.slot(fs.len());
        // Find, in one pass, the smallest number of digits that makes each value an integer, and start from the maximum kmax
        // (for k < kmax that value is not an integer, so k is not a candidate; the result equals trying k from 0)
        let exact = |f: f64, k: i32| {
            let s = 10f64.powi(k);
            let m = (f * s).round();
            m.abs() <= 9.0e15 && ((m as i64) as f64 / s).to_bits() == f.to_bits()
        };
        let mut kmax = match self.plan(slot) {
            Plan::Dec(k) => *k as i32,
            _ => 0,
        };
        let cached = kmax;
        for &f in fs {
            while kmax <= 6 && !exact(f, kmax) {
                kmax += 1;
            }
            if kmax > 6 {
                break;
            }
        }
        // When starting from the remembered k, check whether a smaller k works
        let start = if cached > 0 && kmax == cached {
            (0..cached).find(|&k| fs.iter().all(|&f| exact(f, k))).unwrap_or(cached)
        } else {
            kmax
        };
        'k: for k in start..=6i32 {
            let s = 10f64.powi(k);
            let mut ms = Vec::with_capacity(fs.len());
            for &f in fs {
                let m = (f * s).round();
                // Check that the value round-trips through the integer (-0.0 loses its sign as an integer, so it is excluded)
                if m.abs() > 9.0e15 || ((m as i64) as f64 / s).to_bits() != f.to_bits() {
                    continue 'k;
                }
                ms.push(m as i64);
            }
            self.set_plan(slot, Plan::Dec(k as u8));
            self.buf.push(C_DEC);
            self.buf.push(k as u8);
            self.ints(&ms);
            return;
        }
        if fs.iter().all(|&f| (f as f32) as f64 == f) {
            self.buf.push(C_F32);
            for &f in fs {
                self.buf.extend_from_slice(&(f as f32).to_le_bytes());
            }
        } else {
            self.buf.push(C_F64);
            for &f in fs {
                self.buf.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    pub fn str_column(&mut self, ss: &[&str]) {
        let slot = self.slot(ss.len());
        // If the remembered encoding still works, write it without comparing candidates
        match self.plan(slot).clone() {
            Plan::StrRaw => return self.str_raw(ss),
            Plan::StrDict => return self.str_dict(ss),
            Plan::StrIso(variant) => {
                let mut xs = Vec::with_capacity(ss.len());
                if ss.iter().all(|s| match parse_iso(s) {
                    Some((v2, x)) if v2 == variant => {
                        xs.push(x);
                        true
                    }
                    _ => false,
                }) {
                    self.buf.push(C_STR_ISO);
                    self.buf.push(variant);
                    self.ints(&xs);
                    return;
                }
            }
            Plan::StrAffixInt { pre, suf } => {
                let mut xs = Vec::with_capacity(ss.len());
                let ok = ss.iter().all(|s| {
                    let b = s.as_bytes();
                    if b.len() < pre.len() + suf.len() || !b.starts_with(&pre) || !b.ends_with(&suf) {
                        return false;
                    }
                    match canonical_int(&b[pre.len()..b.len() - suf.len()]) {
                        Some(x) => {
                            xs.push(x);
                            true
                        }
                        None => false,
                    }
                });
                if ok {
                    self.buf.push(C_STR_AFFIX);
                    put_varint(&mut self.buf, pre.len() as u64);
                    self.buf.extend_from_slice(&pre);
                    put_varint(&mut self.buf, suf.len() as u64);
                    self.buf.extend_from_slice(&suf);
                    self.buf.push(1);
                    self.ints(&xs);
                    return;
                }
            }
            _ => {}
        }
        self.str_column_full(ss, slot);
    }

    fn str_raw(&mut self, ss: &[&str]) {
        self.buf.push(C_STR_RAW);
        for s in ss {
            put_varint(&mut self.buf, s.len() as u64);
            self.buf.extend_from_slice(s.as_bytes());
        }
    }
    fn str_dict(&mut self, ss: &[&str]) {
        let mut dict: FxMap<&str, u64> = FxMap::default();
        let mut order: Vec<&str> = Vec::new();
        let mut idx: Vec<u64> = Vec::with_capacity(ss.len());
        for s in ss {
            let id = *dict.entry(s).or_insert_with(|| {
                order.push(s);
                (order.len() - 1) as u64
            });
            idx.push(id);
        }
        self.buf.push(C_STR_DICT);
        put_varint(&mut self.buf, order.len() as u64);
        for s in &order {
            put_varint(&mut self.buf, s.len() as u64);
            self.buf.extend_from_slice(s.as_bytes());
        }
        for i in idx {
            put_varint(&mut self.buf, i);
        }
    }

    fn str_column_full(&mut self, ss: &[&str], slot: Option<(usize, usize)>) {
        // 1) ISO 8601 timestamps
        if let Some((variant, _)) = parse_iso(ss[0]) {
            let mut xs = Vec::with_capacity(ss.len());
            let ok = ss.iter().all(|s| match parse_iso(s) {
                Some((v2, x)) if v2 == variant => {
                    xs.push(x);
                    true
                }
                _ => false,
            });
            if ok {
                self.set_plan(slot, Plan::StrIso(variant));
                self.buf.push(C_STR_ISO);
                self.buf.push(variant);
                self.ints(&xs);
                return;
            }
        }

        // 2) plain
        let raw: usize = ss.iter().map(|s| varint_len(s.len() as u64) + s.len()).sum();

        // 3) dictionary
        let mut dict: FxMap<&str, u64> = FxMap::default();
        let mut order: Vec<&str> = Vec::new();
        let mut idx: Vec<u64> = Vec::with_capacity(ss.len());
        for s in ss {
            let id = *dict.entry(s).or_insert_with(|| {
                order.push(s);
                (order.len() - 1) as u64
            });
            idx.push(id);
        }
        let dict_cost = varint_len(order.len() as u64)
            + order.iter().map(|s| varint_len(s.len() as u64) + s.len()).sum::<usize>()
            + idx.iter().map(|&i| varint_len(i)).sum::<usize>();

        // 4) shared prefix and suffix
        //    Try both the longest common part and a version that does not cut inside a run of digits
        //    (e.g. URLs with IDs from 100001: the prefix would grow to ".../10" and leave "0001")
        let mut affix: Option<(usize, usize, Option<Vec<i64>>, usize)> = None;
        if ss.len() >= 2 {
            let first = ss[0].as_bytes();
            let mut lcp = first.len();
            let mut minlen = first.len();
            for s in &ss[1..] {
                let b = s.as_bytes();
                lcp = lcp.min(b.iter().zip(first).take_while(|(a, b)| a == b).count());
                minlen = minlen.min(b.len());
            }
            let mut lcs = minlen - lcp;
            for s in &ss[1..] {
                let b = s.as_bytes();
                let c = b.iter().rev().zip(first.iter().rev()).take_while(|(a, b)| a == b).count();
                lcs = lcs.min(c);
            }
            let mut tp = lcp;
            while tp > 0 && first[tp - 1].is_ascii_digit() {
                tp -= 1;
            }
            let mut ts = lcs;
            while ts > 0 && first[first.len() - ts].is_ascii_digit() {
                ts -= 1;
            }
            let mut cands = vec![(lcp, lcs)];
            if (tp, ts) != (lcp, lcs) {
                cands.push((tp, ts));
            }
            for (lcp, lcs) in cands {
                if lcp + lcs == 0 {
                    continue;
                }
                let mids: Vec<&[u8]> = ss.iter().map(|s| &s.as_bytes()[lcp..s.len() - lcs]).collect();
                let as_ints: Option<Vec<i64>> = mids.iter().map(|m| canonical_int(m)).collect();
                let head = varint_len(lcp as u64) + lcp + varint_len(lcs as u64) + lcs + 1;
                let cost = match &as_ints {
                    Some(xs) => head + ints_plan(xs).1,
                    None => head + mids.iter().map(|m| varint_len(m.len() as u64) + m.len()).sum::<usize>(),
                };
                if affix.as_ref().is_none_or(|a| cost < a.3) {
                    affix = Some((lcp, lcs, as_ints, cost));
                }
            }
        }

        let affix_cost = affix.as_ref().map(|a| a.3).unwrap_or(usize::MAX);
        if affix_cost < raw && affix_cost < dict_cost {
            let (lcp, lcs, as_ints, _) = affix.unwrap();
            let first = ss[0].as_bytes();
            if as_ints.is_some() {
                self.set_plan(
                    slot,
                    Plan::StrAffixInt { pre: first[..lcp].to_vec(), suf: first[first.len() - lcs..].to_vec() },
                );
            }
            self.buf.push(C_STR_AFFIX);
            put_varint(&mut self.buf, lcp as u64);
            self.buf.extend_from_slice(&first[..lcp]);
            put_varint(&mut self.buf, lcs as u64);
            self.buf.extend_from_slice(&first[first.len() - lcs..]);
            match as_ints {
                Some(xs) => {
                    self.buf.push(1);
                    self.ints(&xs);
                }
                None => {
                    self.buf.push(0);
                    for s in ss {
                        let m = &s.as_bytes()[lcp..s.len() - lcs];
                        put_varint(&mut self.buf, m.len() as u64);
                        self.buf.extend_from_slice(m);
                    }
                }
            }
        } else if dict_cost < raw {
            self.set_plan(slot, Plan::StrDict);
            self.buf.push(C_STR_DICT);
            put_varint(&mut self.buf, order.len() as u64);
            for s in &order {
                put_varint(&mut self.buf, s.len() as u64);
                self.buf.extend_from_slice(s.as_bytes());
            }
            for i in idx {
                put_varint(&mut self.buf, i);
            }
        } else {
            self.set_plan(slot, Plan::StrRaw);
            self.str_raw(ss);
        }
    }
}

// ---------- serde Serializer (struct -> V) ----------

struct VSer;
struct SeqS(Vec<V>);
struct VarSeqS(&'static str, Vec<V>);
struct MapS(Vec<(Cow<'static, str>, V)>, Option<Cow<'static, str>>);
struct StructS(Vec<(Cow<'static, str>, V)>);
struct VarStructS(&'static str, Vec<(Cow<'static, str>, V)>);

impl ser::Serializer for VSer {
    type Ok = V;
    type Error = Error;
    type SerializeSeq = SeqS;
    type SerializeTuple = SeqS;
    type SerializeTupleStruct = SeqS;
    type SerializeTupleVariant = VarSeqS;
    type SerializeMap = MapS;
    type SerializeStruct = StructS;
    type SerializeStructVariant = VarStructS;

    fn serialize_bool(self, v: bool) -> R<V> {
        Ok(V::Bool(v))
    }
    fn serialize_i8(self, v: i8) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_i16(self, v: i16) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_i32(self, v: i32) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_i64(self, v: i64) -> R<V> {
        Ok(V::I64(v))
    }
    fn serialize_u8(self, v: u8) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_u16(self, v: u16) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_u32(self, v: u32) -> R<V> {
        Ok(V::I64(v as i64))
    }
    fn serialize_u64(self, v: u64) -> R<V> {
        Ok(if v <= i64::MAX as u64 { V::I64(v as i64) } else { V::U64(v) })
    }
    fn serialize_f32(self, v: f32) -> R<V> {
        Ok(V::F64(v as f64))
    }
    fn serialize_f64(self, v: f64) -> R<V> {
        Ok(V::F64(v))
    }
    fn serialize_char(self, v: char) -> R<V> {
        Ok(V::Str(v.to_string()))
    }
    fn serialize_str(self, v: &str) -> R<V> {
        Ok(V::Str(v.to_owned()))
    }
    fn serialize_bytes(self, v: &[u8]) -> R<V> {
        Ok(V::Arr(v.iter().map(|&b| V::I64(b as i64)).collect()))
    }
    fn serialize_none(self) -> R<V> {
        Ok(V::Null)
    }
    fn serialize_some<T: ?Sized + Serialize>(self, v: &T) -> R<V> {
        v.serialize(self)
    }
    fn serialize_unit(self) -> R<V> {
        Ok(V::Null)
    }
    fn serialize_unit_struct(self, _: &'static str) -> R<V> {
        Ok(V::Null)
    }
    fn serialize_unit_variant(self, _: &'static str, _: u32, variant: &'static str) -> R<V> {
        Ok(V::Str(variant.to_owned()))
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(self, _: &'static str, v: &T) -> R<V> {
        v.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _: &'static str,
        _: u32,
        variant: &'static str,
        v: &T,
    ) -> R<V> {
        Ok(V::Obj(vec![(Cow::Borrowed(variant), v.serialize(VSer)?)]))
    }
    fn serialize_seq(self, len: Option<usize>) -> R<SeqS> {
        Ok(SeqS(Vec::with_capacity(len.unwrap_or(0))))
    }
    fn serialize_tuple(self, len: usize) -> R<SeqS> {
        Ok(SeqS(Vec::with_capacity(len)))
    }
    fn serialize_tuple_struct(self, _: &'static str, len: usize) -> R<SeqS> {
        Ok(SeqS(Vec::with_capacity(len)))
    }
    fn serialize_tuple_variant(self, _: &'static str, _: u32, variant: &'static str, len: usize) -> R<VarSeqS> {
        Ok(VarSeqS(variant, Vec::with_capacity(len)))
    }
    fn serialize_map(self, len: Option<usize>) -> R<MapS> {
        Ok(MapS(Vec::with_capacity(len.unwrap_or(0)), None))
    }
    fn serialize_struct(self, _: &'static str, len: usize) -> R<StructS> {
        Ok(StructS(Vec::with_capacity(len)))
    }
    fn serialize_struct_variant(self, _: &'static str, _: u32, variant: &'static str, len: usize) -> R<VarStructS> {
        Ok(VarStructS(variant, Vec::with_capacity(len)))
    }
}

impl ser::SerializeSeq for SeqS {
    type Ok = V;
    type Error = Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> R<()> {
        self.0.push(v.serialize(VSer)?);
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Arr(self.0))
    }
}
impl ser::SerializeTuple for SeqS {
    type Ok = V;
    type Error = Error;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, v: &T) -> R<()> {
        self.0.push(v.serialize(VSer)?);
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Arr(self.0))
    }
}
impl ser::SerializeTupleStruct for SeqS {
    type Ok = V;
    type Error = Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> R<()> {
        self.0.push(v.serialize(VSer)?);
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Arr(self.0))
    }
}
impl ser::SerializeTupleVariant for VarSeqS {
    type Ok = V;
    type Error = Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, v: &T) -> R<()> {
        self.1.push(v.serialize(VSer)?);
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Obj(vec![(Cow::Borrowed(self.0), V::Arr(self.1))]))
    }
}
impl ser::SerializeMap for MapS {
    type Ok = V;
    type Error = Error;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, k: &T) -> R<()> {
        let k = match k.serialize(VSer)? {
            V::Str(s) => s,
            V::I64(i) => i.to_string(),
            V::U64(u) => u.to_string(),
            V::Bool(b) => b.to_string(),
            _ => return Err("map key must be a string or number".into()),
        };
        self.1 = Some(Cow::Owned(k));
        Ok(())
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, v: &T) -> R<()> {
        let k = self.1.take().ok_or("value without key")?;
        self.0.push((k, v.serialize(VSer)?));
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Obj(self.0))
    }
}
impl ser::SerializeStruct for StructS {
    type Ok = V;
    type Error = Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, key: &'static str, v: &T) -> R<()> {
        self.0.push((Cow::Borrowed(key), v.serialize(VSer)?));
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Obj(self.0))
    }
}
impl ser::SerializeStructVariant for VarStructS {
    type Ok = V;
    type Error = Error;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, key: &'static str, v: &T) -> R<()> {
        self.1.push((Cow::Borrowed(key), v.serialize(VSer)?));
        Ok(())
    }
    fn end(self) -> R<V> {
        Ok(V::Obj(vec![(Cow::Borrowed(self.0), V::Obj(self.1))]))
    }
}

// =====================================================================
// Decoding
// =====================================================================
//
// Stage 1: read the bytes into a tree of column data (strings are borrowed from the input where possible)
// Stage 2: use that tree as a serde Deserializer and build the target type (a struct or a JSON value) directly

pub enum Node<'a> {
    Null,
    Bool(bool),
    Int(i64),
    U64(u64),
    F64(f64),
    Str(Cow<'a, str>),
    Arr(Vec<Node<'a>>),
    Obj(Vec<(&'a str, Node<'a>)>),
    Table {
        n: usize,
        keys: Vec<&'a str>,
        cols: Vec<Col<'a>>,
        /// Not used
        #[doc(hidden)]
        fmap: FieldMap,
    },
    ColArr {
        n: usize,
        col: Col<'a>,
    },
    /// An object written as a column of keys + a column of values
    MapCol {
        keys: Vec<Cow<'a, str>>,
        vals: Col<'a>,
    },
}

/// Not used. Kept, with the `fmap` fields, so that code written for 0.1.0 and 0.1.1 still compiles
#[doc(hidden)]
#[derive(Default)]
pub struct FieldMap(());

pub enum Col<'a> {
    Null,
    Bool(Vec<bool>),
    Int(Vec<i64>),
    F64(Vec<f64>),
    Str(Vec<Cow<'a, str>>),
    /// `map[i]` = position in the inner column (`u32::MAX` for null)
    Nullable {
        map: Vec<u32>,
        inner: Box<Col<'a>>,
    },
    Table {
        keys: Vec<&'a str>,
        cols: Vec<Col<'a>>,
        /// Not used
        #[doc(hidden)]
        fmap: FieldMap,
    },
    /// `offs[i]..offs[i + 1]` are the elements of row `i`
    List {
        offs: Vec<usize>,
        inner: Box<Col<'a>>,
    },
    Generic(Vec<Node<'a>>),
    /// Table column for a key present in only some rows. `map[i]` = position in the inner column (`u32::MAX` if the key is missing)
    Sparse {
        map: Vec<u32>,
        inner: Box<Col<'a>>,
    },
    /// Tuple column (one column per position)
    Tuple(Vec<Col<'a>>),
}

pub struct P<'a> {
    pub b: &'a [u8],
    pub p: usize,
    pub keys: Vec<&'a str>,
    pub strs: Vec<&'a str>,
    /// Whether a WirePack Schema message of format revision 2 is being read
    pub v2: bool,
}

impl<'a> P<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        P { b, p: 0, keys: Vec::new(), strs: Vec::new(), v2: false }
    }
}

// ---------- decode limits ----------

/// Limits that protect a decoder from hostile input.
///
/// WirePack can describe many values in very few bytes (an all-null column, a table of empty
/// objects), so the input size alone cannot bound the work. Instead, every decode call has a
/// budget of values it may produce and a maximum nesting depth. Going over either is an error,
/// never a crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeLimits {
    /// Maximum nesting of arrays, objects, columns and schema messages (default 128). Decoding is
    /// recursive, so a larger limit needs a larger stack: the default fits in the 2 MiB stack of a
    /// thread even in unoptimized builds, but a limit of a few hundred may not
    pub max_depth: u32,
    /// Maximum number of values a single decode call may produce, counted over the whole
    /// message: every element of an array or object, every row of a table, every entry of
    /// every column (default 10,000,000)
    pub max_elements: usize,
    /// Maximum total UTF-8 bytes of the strings and keys a single decode call may decode from the
    /// input, counted before they are built: a string referenced from a dictionary, rebuilt from a
    /// common prefix and suffix, or a key repeated on every row of a table counts each time it
    /// appears in the result (default 64 MiB). Strings supplied by defaults for missing schema
    /// fields (including custom `Default` implementations) and schema field names are not counted:
    /// they come from the application, not from the input
    pub max_bytes: usize,
}

impl DecodeLimits {
    pub const DEFAULT: DecodeLimits = DecodeLimits { max_depth: 128, max_elements: 10_000_000, max_bytes: 64 << 20 };
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

thread_local! {
    // One decode call = one session. Kept per thread so that the parsers created for nested
    // schema fields share the budget and depth of the call that created them.
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static DEPTH: Cell<u32> = const { Cell::new(0) };
    static MAX_DEPTH: Cell<u32> = const { Cell::new(DecodeLimits::DEFAULT.max_depth) };
    static BUDGET: Cell<usize> = const { Cell::new(DecodeLimits::DEFAULT.max_elements) };
    static BYTES: Cell<usize> = const { Cell::new(DecodeLimits::DEFAULT.max_bytes) };
}

/// The limits of one decode call. Nested calls (a field decoded inside a message) join the
/// session that is already running instead of starting a new budget.
#[doc(hidden)]
pub struct Session {
    owner: bool,
}

impl Session {
    pub fn begin(l: &DecodeLimits) -> Session {
        if ACTIVE.get() {
            return Session { owner: false };
        }
        ACTIVE.set(true);
        DEPTH.set(0);
        MAX_DEPTH.set(l.max_depth);
        BUDGET.set(l.max_elements);
        BYTES.set(l.max_bytes);
        Session { owner: true }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.owner {
            ACTIVE.set(false);
            DEPTH.set(0);
            MAX_DEPTH.set(DecodeLimits::DEFAULT.max_depth);
            BUDGET.set(DecodeLimits::DEFAULT.max_elements);
            BYTES.set(DecodeLimits::DEFAULT.max_bytes);
        }
    }
}

/// Counts `n` values against the budget of the running decode call
#[doc(hidden)]
#[inline]
pub fn charge(n: usize) -> R<()> {
    let b = BUDGET.get();
    if n > b {
        return Err("too many elements".into());
    }
    // Outside a decode call (direct use of the low-level parser) only the per-call cap applies
    if ACTIVE.get() {
        BUDGET.set(b - n);
    }
    Ok(())
}

/// Counts `n` bytes of strings or keys against the byte budget of the running decode call
#[doc(hidden)]
#[inline]
pub fn charge_bytes(n: usize) -> R<()> {
    let b = BYTES.get();
    if n > b {
        return Err("too many string bytes".into());
    }
    if ACTIVE.get() {
        BYTES.set(b - n);
    }
    Ok(())
}

/// One level of nesting; the level ends when the guard is dropped
#[doc(hidden)]
pub struct Depth(());

impl Depth {
    #[inline]
    pub fn enter() -> R<Depth> {
        let d = DEPTH.get();
        if d >= MAX_DEPTH.get() {
            return Err("nesting too deep".into());
        }
        DEPTH.set(d + 1);
        Ok(Depth(()))
    }
}

impl Drop for Depth {
    #[inline]
    fn drop(&mut self) {
        DEPTH.set(DEPTH.get() - 1);
    }
}

fn utf8(b: &[u8]) -> R<&str> {
    std::str::from_utf8(b).map_err(|_| "utf8".into())
}

fn parse<'a>(b: &'a [u8], dict: Option<&'a KeyDict>, limits: &DecodeLimits) -> R<Node<'a>> {
    let _s = Session::begin(limits);
    let keys = dict.map(|d| d.keys.iter().map(|s| s.as_str()).collect()).unwrap_or_default();
    let mut p = P { b, p: 0, keys, strs: Vec::new(), v2: false };
    let ver = p.u8()?;
    if ver != VERSION && ver != VERSION_1 {
        return Err("unknown version".into());
    }
    let n = p.node()?;
    if p.p != b.len() {
        return Err("trailing bytes".into());
    }
    Ok(n)
}

/// Typed decoding (directly into a struct)
pub fn from_slice<'a, T: Deserialize<'a>>(b: &'a [u8]) -> R<T> {
    from_slice_with_limits(b, &DecodeLimits::DEFAULT)
}
pub fn from_slice_with_dict<'a, T: Deserialize<'a>>(b: &'a [u8], dict: &'a KeyDict) -> R<T> {
    T::deserialize(&parse(b, Some(dict), &DecodeLimits::DEFAULT)?)
}
/// Same as [`from_slice`] with custom [`DecodeLimits`]
pub fn from_slice_with_limits<'a, T: Deserialize<'a>>(b: &'a [u8], limits: &DecodeLimits) -> R<T> {
    T::deserialize(&parse(b, None, limits)?)
}
/// Same as [`from_slice_with_dict`] with custom [`DecodeLimits`]
pub fn from_slice_with_dict_limits<'a, T: Deserialize<'a>>(
    b: &'a [u8],
    dict: &'a KeyDict,
    limits: &DecodeLimits,
) -> R<T> {
    T::deserialize(&parse(b, Some(dict), limits)?)
}
/// Decodes into a dynamic JSON value
pub fn decode(b: &[u8]) -> R<Value> {
    from_slice(b)
}
pub fn decode_with_dict(b: &[u8], dict: &KeyDict) -> R<Value> {
    from_slice_with_dict(b, dict)
}
/// Same as [`decode`] with custom [`DecodeLimits`]
pub fn decode_with_limits(b: &[u8], limits: &DecodeLimits) -> R<Value> {
    from_slice_with_limits(b, limits)
}

impl<'a> P<'a> {
    #[inline]
    pub fn u8(&mut self) -> R<u8> {
        let x = *self.b.get(self.p).ok_or("eof")?;
        self.p += 1;
        Ok(x)
    }
    #[inline]
    pub fn varint(&mut self) -> R<u64> {
        let mut x = 0u64;
        let mut shift = 0;
        loop {
            let c = self.u8()?;
            // The 10th byte holds only bit 63: anything else does not fit in 64 bits
            if shift == 63 && c > 1 {
                return Err("varint overflow".into());
            }
            x |= ((c & 0x7f) as u64) << shift;
            if c < 0x80 {
                return Ok(x);
            }
            shift += 7;
        }
    }
    pub fn bytes(&mut self, n: usize) -> R<&'a [u8]> {
        let end = self.p.checked_add(n).ok_or("len")?;
        let s = self.b.get(self.p..end).ok_or("eof")?;
        self.p = end;
        Ok(s)
    }
    /// Reads a length of something that takes at least one byte per unit (a byte string, the
    /// entries of a dictionary): it cannot be larger than the rest of the input
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&mut self) -> R<usize> {
        let n = self.varint()?;
        if n > (self.b.len() - self.p) as u64 {
            return Err("length too large".into());
        }
        Ok(n as usize)
    }
    /// Reads a number of values (rows, elements). Values can take less than one byte each, so
    /// this is checked against the budget of the decode call, not against the input size
    pub fn count(&mut self) -> R<usize> {
        let n = self.varint()?;
        let n = usize::try_from(n).map_err(|_| Error::from("too many elements"))?;
        charge(n)?;
        Ok(n)
    }
    pub fn cap(&self, n: usize) -> usize {
        n.min(self.b.len() - self.p + 1)
    }
    pub fn s(&mut self, n: usize) -> R<&'a str> {
        utf8(self.bytes(n)?)
    }
    fn key(&mut self) -> R<&'a str> {
        let k = self.varint()?;
        let s = if k & 1 == 1 {
            let n = (k >> 1) as usize;
            let s = self.s(n)?;
            self.keys.push(s);
            s
        } else {
            self.keys.get((k >> 1) as usize).copied().ok_or("bad key ref")?
        };
        // Counted by the caller: once in an object, once per row in a table
        Ok(s)
    }
    fn f32(&mut self) -> R<f64> {
        Ok(f32::from_le_bytes(self.bytes(4)?.try_into().unwrap()) as f64)
    }
    pub fn f64(&mut self) -> R<f64> {
        Ok(f64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }
    fn new_str(&mut self, n: usize) -> R<Node<'a>> {
        charge_bytes(n)?;
        let s = self.s(n)?;
        self.strs.push(s);
        Ok(Node::Str(Cow::Borrowed(s)))
    }
    fn arr(&mut self, n: usize) -> R<Node<'a>> {
        let mut a = Vec::with_capacity(self.cap(n));
        for _ in 0..n {
            a.push(self.node()?);
        }
        Ok(Node::Arr(a))
    }
    fn obj(&mut self, n: usize) -> R<Node<'a>> {
        let mut m = Vec::with_capacity(self.cap(n));
        for _ in 0..n {
            let k = self.key()?;
            charge_bytes(k.len())?;
            m.push((k, self.node()?));
        }
        Ok(Node::Obj(m))
    }

    pub(crate) fn node(&mut self) -> R<Node<'a>> {
        let t = self.u8()?;
        // Only containers nest (scalars cost no depth check)
        let _d = if matches!(t, T_ARR | T_OBJ | T_TABLE | T_COLARR | T_MAP | FIXOBJ..=0x7F) {
            Some(Depth::enter()?)
        } else {
            None
        };
        Ok(match t {
            T_NULL => Node::Null,
            T_FALSE => Node::Bool(false),
            T_TRUE => Node::Bool(true),
            T_INT => Node::Int(unzz(self.varint()?)),
            T_U64 => Node::U64(self.varint()?),
            T_F32 => Node::F64(self.f32()?),
            T_F64 => Node::F64(self.f64()?),
            T_STR => {
                let n = self.len()?;
                self.new_str(n)?
            }
            T_STR_REF => {
                let i = self.varint()? as usize;
                let s = self.strs.get(i).copied().ok_or("bad str ref")?;
                charge_bytes(s.len())?;
                Node::Str(Cow::Borrowed(s))
            }
            T_ARR => {
                let n = self.count()?;
                self.arr(n)?
            }
            T_OBJ => {
                let n = self.count()?;
                self.obj(n)?
            }
            T_TABLE => {
                let n = self.count()?;
                let (keys, cols) = self.table(n)?;
                Node::Table { n, keys, cols, fmap: FieldMap::default() }
            }
            T_COLARR => {
                let n = self.count()?;
                let col = self.column(n)?;
                Node::ColArr { n, col }
            }
            T_MAP => {
                let n = self.count()?;
                let keys = match self.column(n)? {
                    Col::Str(k) => k,
                    _ => return Err("map keys must be strings".into()),
                };
                let vals = self.column(n)?;
                Node::MapCol { keys, vals }
            }
            x @ FIXSTR..=0x3F => self.new_str((x - FIXSTR) as usize)?,
            x @ FIXOBJ..=0x6F => {
                charge((x - FIXOBJ) as usize)?;
                self.obj((x - FIXOBJ) as usize)?
            }
            x @ FIXARR..=0x7F => {
                charge((x - FIXARR) as usize)?;
                self.arr((x - FIXARR) as usize)?
            }
            x if x >= SMALL_BASE => Node::Int((x - SMALL_BASE) as i64 + SMALL_MIN),
            _ => return Err(format!("bad tag {t}").into()),
        })
    }

    fn table(&mut self, n: usize) -> R<(Vec<&'a str>, Vec<Col<'a>>)> {
        let ncols = self.len()?;
        let mut keys = Vec::with_capacity(self.cap(ncols));
        let mut cols = Vec::with_capacity(self.cap(ncols));
        for _ in 0..ncols {
            let k = self.key()?;
            keys.push(k);
            if self.b.get(self.p) == Some(&C_SPARSE) {
                self.p += 1;
                let present = self.bits(n)?;
                let cnt = present.iter().filter(|&&b| b).count();
                // The key is repeated on every row that has it
                charge_bytes(k.len().saturating_mul(cnt))?;
                let inner = Box::new(self.column(cnt)?);
                let mut j = 0u32;
                let map = present
                    .into_iter()
                    .map(|p| {
                        if p {
                            j += 1;
                            j - 1
                        } else {
                            u32::MAX
                        }
                    })
                    .collect();
                cols.push(Col::Sparse { map, inner });
            } else {
                charge_bytes(k.len().saturating_mul(n))?;
                cols.push(self.column(n)?);
            }
        }
        Ok((keys, cols))
    }

    pub fn ints(&mut self, n: usize) -> R<Vec<i64>> {
        let mode = self.u8()?;
        let mut out = Vec::with_capacity(self.cap(n));
        let mut prev = 0i64;
        for _ in 0..n {
            let v = unzz(self.varint()?);
            let x = if mode == I_DELTA { prev.wrapping_add(v) } else { v };
            out.push(x);
            prev = x;
        }
        Ok(out)
    }

    pub fn bits(&mut self, n: usize) -> R<Vec<bool>> {
        let b = self.bytes(n.div_ceil(8))?;
        Ok((0..n).map(|i| b[i >> 3] >> (i & 7) & 1 == 1).collect())
    }

    pub fn column(&mut self, n: usize) -> R<Col<'a>> {
        charge(n)?;
        self.column_uncounted(n)
    }
    /// Reads a column without counting its n values: WirePack Schema counts message rows instead of
    /// the scalar values inside them (string bytes are still counted)
    #[doc(hidden)]
    pub fn column_uncounted(&mut self, n: usize) -> R<Col<'a>> {
        let t = self.u8()?;
        // Only columns that contain other columns or values nest
        let _d =
            if matches!(t, C_GENERIC | C_NULLABLE | C_TABLE | C_LIST | C_TUPLE) { Some(Depth::enter()?) } else { None };
        Ok(match t {
            C_ALLNULL => Col::Null,
            C_NULLABLE => {
                let present = self.bits(n)?;
                let cnt = present.iter().filter(|&&b| b).count();
                let inner = Box::new(self.column(cnt)?);
                let mut j = 0u32;
                let map = present
                    .into_iter()
                    .map(|p| {
                        if p {
                            j += 1;
                            j - 1
                        } else {
                            u32::MAX
                        }
                    })
                    .collect();
                Col::Nullable { map, inner }
            }
            C_BOOL => Col::Bool(self.bits(n)?),
            C_INT => Col::Int(self.ints(n)?),
            C_DEC => {
                let k = self.u8()?;
                if k > 18 {
                    return Err("bad decimal scale".into());
                }
                let s = 10f64.powi(k as i32);
                Col::F64(self.ints(n)?.into_iter().map(|m| m as f64 / s).collect())
            }
            C_F32 => Col::F64((0..n).map(|_| self.f32()).collect::<R<_>>()?),
            C_F64 => Col::F64((0..n).map(|_| self.f64()).collect::<R<_>>()?),
            C_STR_RAW => {
                let mut v = Vec::with_capacity(self.cap(n));
                for _ in 0..n {
                    let l = self.len()?;
                    charge_bytes(l)?;
                    v.push(Cow::Borrowed(self.s(l)?));
                }
                Col::Str(v)
            }
            C_STR_DICT => {
                let u = self.len()?;
                let mut dict = Vec::with_capacity(self.cap(u));
                for _ in 0..u {
                    let l = self.len()?;
                    dict.push(self.s(l)?);
                }
                let mut v = Vec::with_capacity(self.cap(n));
                for _ in 0..n {
                    let i = self.varint()? as usize;
                    let s = *dict.get(i).ok_or("bad dict idx")?;
                    // Every reference becomes its own string
                    charge_bytes(s.len())?;
                    v.push(Cow::Borrowed(s));
                }
                Col::Str(v)
            }
            C_STR_AFFIX => {
                let lp = self.len()?;
                let pre = self.bytes(lp)?;
                let ls = self.len()?;
                let suf = self.bytes(ls)?;
                let mode = self.u8()?;
                let build = |mid: &[u8]| -> R<Cow<'a, str>> {
                    // Counted before the string is built
                    charge_bytes(pre.len() + mid.len() + suf.len())?;
                    let mut v = Vec::with_capacity(pre.len() + mid.len() + suf.len());
                    v.extend_from_slice(pre);
                    v.extend_from_slice(mid);
                    v.extend_from_slice(suf);
                    String::from_utf8(v).map(Cow::Owned).map_err(|_| "utf8".into())
                };
                let mut out = Vec::with_capacity(self.cap(n));
                if mode == 1 {
                    for x in self.ints(n)? {
                        out.push(build(x.to_string().as_bytes())?);
                    }
                } else {
                    for _ in 0..n {
                        let l = self.len()?;
                        let m = self.bytes(l)?;
                        out.push(build(m)?);
                    }
                }
                Col::Str(out)
            }
            C_STR_ISO => {
                let variant = self.u8()?;
                let mut out = Vec::with_capacity(self.cap(n));
                for x in self.ints(n)? {
                    let s = format_iso(variant, x);
                    charge_bytes(s.len())?;
                    out.push(Cow::Owned(s));
                }
                Col::Str(out)
            }
            C_TUPLE => {
                let l = self.len()?;
                if l > 64 {
                    return Err("tuple too long".into());
                }
                let mut cols = Vec::with_capacity(l);
                for _ in 0..l {
                    cols.push(self.column(n)?);
                }
                Col::Tuple(cols)
            }
            C_TABLE => {
                let (keys, cols) = self.table(n)?;
                Col::Table { keys, cols, fmap: FieldMap::default() }
            }
            C_LIST => {
                let lens = self.ints(n)?;
                let mut offs = Vec::with_capacity(lens.len() + 1);
                let mut total: usize = 0;
                offs.push(0);
                for &l in &lens {
                    if l < 0 {
                        return Err("negative list length".into());
                    }
                    total = total.checked_add(l as usize).ok_or("list length overflow")?;
                    offs.push(total);
                }
                let inner = Box::new(self.column(total)?);
                Col::List { offs, inner }
            }
            C_GENERIC => {
                let mut v = Vec::with_capacity(self.cap(n));
                for _ in 0..n {
                    v.push(self.node()?);
                }
                Col::Generic(v)
            }
            _ => return Err(format!("bad column tag {t}").into()),
        })
    }
}

// ---------- serde Deserializer (column data tree -> target type) ----------

#[inline]
fn visit_cow<'de, Vi: de::Visitor<'de>>(s: &Cow<'de, str>, v: Vi) -> R<Vi::Value> {
    match s {
        Cow::Borrowed(b) => v.visit_borrowed_str(b),
        Cow::Owned(o) => v.visit_str(o),
    }
}

/// Gives an array to the visitor and checks that it read every element. Without the check, reading
/// `[1, 2, 3]` as `(u8, u8)` would silently drop the last element.
/// `size_hint` of every `SeqAccess` in this file must be the exact number of elements left
#[inline]
fn visit_array<'de, A, Vi>(mut items: A, v: Vi) -> R<Vi::Value>
where
    A: de::SeqAccess<'de, Error = Error>,
    Vi: de::Visitor<'de>,
{
    let len = items.size_hint().unwrap_or(0);
    let value = v.visit_seq(&mut items)?;
    let left = items.size_hint();
    debug_assert!(left.is_some(), "size_hint must be exact");
    match left {
        None | Some(0) => Ok(value),
        Some(_) => Err(de::Error::invalid_length(len, &"fewer elements in array")),
    }
}

/// Reads an externally tagged enum from what `deserialize_any` finds: a string is a unit variant,
/// an object with one key is any other variant (the key is the variant name)
struct EnumVisitor<V>(V);

impl<'de, V: de::Visitor<'de>> de::Visitor<'de> for EnumVisitor<V> {
    type Value = V::Value;
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.expecting(f)
    }
    fn visit_str<E: de::Error>(self, s: &str) -> Result<Self::Value, E> {
        self.0.visit_enum(de::value::StrDeserializer::<E>::new(s))
    }
    fn visit_borrowed_str<E: de::Error>(self, s: &'de str) -> Result<Self::Value, E> {
        self.0.visit_enum(de::value::BorrowedStrDeserializer::<E>::new(s))
    }
    fn visit_string<E: de::Error>(self, s: String) -> Result<Self::Value, E> {
        self.visit_str(&s)
    }
    fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
        self.0.visit_enum(MapEnum(map))
    }
}

/// An object with one key, read as an enum variant
struct MapEnum<A>(A);

impl<'de, A: de::MapAccess<'de>> de::EnumAccess<'de> for MapEnum<A> {
    type Error = A::Error;
    type Variant = MapVariant<A>;
    fn variant_seed<S: de::DeserializeSeed<'de>>(mut self, seed: S) -> Result<(S::Value, Self::Variant), A::Error> {
        match self.0.next_key_seed(seed)? {
            Some(key) => Ok((key, MapVariant(self.0))),
            None => Err(de::Error::invalid_length(0, &"an object with one key (the variant name)")),
        }
    }
}

struct MapVariant<A>(A);

impl<A> MapVariant<A> {
    /// The object must have exactly one key
    fn end<'de, T>(mut self, value: T) -> Result<T, A::Error>
    where
        A: de::MapAccess<'de>,
    {
        match self.0.next_key::<de::IgnoredAny>()? {
            None => Ok(value),
            Some(_) => Err(de::Error::invalid_length(2, &"an object with one key (the variant name)")),
        }
    }
}

impl<'de, A: de::MapAccess<'de>> de::VariantAccess<'de> for MapVariant<A> {
    type Error = A::Error;
    fn unit_variant(mut self) -> Result<(), A::Error> {
        let () = self.0.next_value()?;
        self.end(())
    }
    fn newtype_variant_seed<S: de::DeserializeSeed<'de>>(mut self, seed: S) -> Result<S::Value, A::Error> {
        let v = self.0.next_value_seed(seed)?;
        self.end(v)
    }
    fn tuple_variant<V: de::Visitor<'de>>(mut self, _len: usize, visitor: V) -> Result<V::Value, A::Error> {
        let v = self.0.next_value_seed(SeqSeed(visitor))?;
        self.end(v)
    }
    fn struct_variant<V: de::Visitor<'de>>(
        mut self,
        _fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, A::Error> {
        let v = self.0.next_value_seed(MapSeed(visitor))?;
        self.end(v)
    }
}

struct SeqSeed<V>(V);
impl<'de, V: de::Visitor<'de>> de::DeserializeSeed<'de> for SeqSeed<V> {
    type Value = V::Value;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<V::Value, D::Error> {
        d.deserialize_seq(self.0)
    }
}

struct MapSeed<V>(V);
impl<'de, V: de::Visitor<'de>> de::DeserializeSeed<'de> for MapSeed<V> {
    type Value = V::Value;
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<V::Value, D::Error> {
        d.deserialize_map(self.0)
    }
}

macro_rules! forward_rest {
    () => {
        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
            bytes byte_buf unit unit_struct seq tuple
            tuple_struct map struct identifier ignored_any
        }
    };
}

impl<'de> de::Deserializer<'de> for &Node<'de> {
    type Error = Error;
    fn deserialize_any<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        match self {
            Node::Null => v.visit_unit(),
            Node::Bool(b) => v.visit_bool(*b),
            Node::Int(i) => v.visit_i64(*i),
            Node::U64(u) => v.visit_u64(*u),
            Node::F64(f) => v.visit_f64(*f),
            Node::Str(s) => visit_cow(s, v),
            Node::Arr(xs) => visit_array(NodeSeq(xs.iter()), v),
            Node::Obj(kv) => v.visit_map(NodeMap { it: kv.iter(), val: None }),
            Node::Table { n, keys, cols, .. } => visit_array(TableSeq { keys, cols, i: 0, n: *n }, v),
            Node::ColArr { n, col } => visit_array(ColSeq { col, i: 0, end: *n }, v),
            Node::MapCol { keys, vals } => v.visit_map(MapColAccess { keys, vals, i: 0 }),
        }
    }
    fn deserialize_option<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        if matches!(self, Node::Null) { v.visit_none() } else { v.visit_some(self) }
    }
    /// A newtype struct is written as the value it holds
    fn deserialize_newtype_struct<Vi: de::Visitor<'de>>(self, _name: &'static str, v: Vi) -> R<Vi::Value> {
        v.visit_newtype_struct(self)
    }
    /// Enums are written the way serde_json writes them: a unit variant as its name, any other
    /// variant as an object with one key (the name) holding its content
    fn deserialize_enum<Vi: de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        v: Vi,
    ) -> R<Vi::Value> {
        self.deserialize_any(EnumVisitor(v))
    }
    forward_rest!();
}

/// An object key. Keys are always stored as strings, so integer and boolean keys
/// (`BTreeMap<u32, _>` and so on) are parsed back from their text
#[derive(Clone, Copy)]
struct KeyDe<'x, 'de> {
    key: &'x str,
    /// The same key, when it is borrowed from the input
    input: Option<&'de str>,
}
impl<'de> KeyDe<'de, 'de> {
    #[inline]
    fn borrowed(key: &'de str) -> Self {
        KeyDe { key, input: Some(key) }
    }
}

/// Parses an integer key. Only the form the encoder writes is accepted (no `+`, `-0` or leading zeros),
/// so that two different keys never become the same number
fn parse_int_key<T: std::str::FromStr>(key: &str) -> Option<T> {
    let digits = key.strip_prefix('-').unwrap_or(key);
    let plain = match digits.as_bytes() {
        b"0" => digits.len() == key.len(),
        [b'1'..=b'9', ..] => true,
        _ => false,
    };
    if plain { key.parse().ok() } else { None }
}

macro_rules! int_key {
    ($($method:ident $visit:ident $t:ty;)*) => {$(
        fn $method<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
            match parse_int_key::<$t>(self.key) {
                Some(n) => v.$visit(n),
                None => self.deserialize_any(v),
            }
        }
    )*};
}

impl<'x, 'de> de::Deserializer<'de> for KeyDe<'x, 'de> {
    type Error = Error;
    #[inline]
    fn deserialize_any<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        match self.input {
            Some(s) => v.visit_borrowed_str(s),
            None => v.visit_str(self.key),
        }
    }
    int_key! {
        deserialize_i8 visit_i64 i64;
        deserialize_i16 visit_i64 i64;
        deserialize_i32 visit_i64 i64;
        deserialize_i64 visit_i64 i64;
        deserialize_u8 visit_u64 u64;
        deserialize_u16 visit_u64 u64;
        deserialize_u32 visit_u64 u64;
        deserialize_u64 visit_u64 u64;
    }
    fn deserialize_bool<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        match self.key {
            "true" => v.visit_bool(true),
            "false" => v.visit_bool(false),
            _ => self.deserialize_any(v),
        }
    }
    fn deserialize_option<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        v.visit_some(self)
    }
    fn deserialize_newtype_struct<Vi: de::Visitor<'de>>(self, _name: &'static str, v: Vi) -> R<Vi::Value> {
        v.visit_newtype_struct(self)
    }
    fn deserialize_enum<Vi: de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        v: Vi,
    ) -> R<Vi::Value> {
        self.deserialize_any(EnumVisitor(v))
    }
    serde::forward_to_deserialize_any! {
        i128 u128 f32 f64 char str string bytes byte_buf unit unit_struct seq tuple
        tuple_struct map struct identifier ignored_any
    }
}

struct NodeSeq<'x, 'de>(std::slice::Iter<'x, Node<'de>>);
impl<'x, 'de> de::SeqAccess<'de> for NodeSeq<'x, 'de> {
    type Error = Error;
    fn next_element_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        match self.0.next() {
            Some(n) => seed.deserialize(n).map(Some),
            None => Ok(None),
        }
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.0.len())
    }
}

struct NodeMap<'x, 'de> {
    it: std::slice::Iter<'x, (&'de str, Node<'de>)>,
    val: Option<&'x Node<'de>>,
}
impl<'x, 'de> de::MapAccess<'de> for NodeMap<'x, 'de> {
    type Error = Error;
    fn next_key_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        match self.it.next() {
            Some((k, v)) => {
                self.val = Some(v);
                seed.deserialize(KeyDe::borrowed(k)).map(Some)
            }
            None => Ok(None),
        }
    }
    fn next_value_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<S::Value> {
        seed.deserialize(self.val.take().ok_or("value before key")?)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.it.len())
    }
}

/// An object stored as a column of keys + a column of values
struct MapColAccess<'x, 'de> {
    keys: &'x [Cow<'de, str>],
    vals: &'x Col<'de>,
    i: usize,
}
impl<'x, 'de> de::MapAccess<'de> for MapColAccess<'x, 'de> {
    type Error = Error;
    fn next_key_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        let Some(k) = self.keys.get(self.i) else {
            return Ok(None);
        };
        let key = match k {
            Cow::Borrowed(b) => KeyDe::borrowed(b),
            Cow::Owned(o) => KeyDe { key: o, input: None },
        };
        seed.deserialize(key).map(Some)
    }
    fn next_value_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<S::Value> {
        let i = self.i;
        self.i += 1;
        seed.deserialize(ColElem { col: self.vals, i })
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.keys.len() - self.i)
    }
}

/// One row of a tuple column
struct TupleSeq<'x, 'de> {
    cols: &'x [Col<'de>],
    i: usize,
    j: usize,
}
impl<'x, 'de> de::SeqAccess<'de> for TupleSeq<'x, 'de> {
    type Error = Error;
    fn next_element_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        let Some(col) = self.cols.get(self.j) else {
            return Ok(None);
        };
        self.j += 1;
        seed.deserialize(ColElem { col, i: self.i }).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.cols.len() - self.j)
    }
}

/// A table presented as a sequence of rows
struct TableSeq<'x, 'de> {
    keys: &'x [&'de str],
    cols: &'x [Col<'de>],
    i: usize,
    n: usize,
}
impl<'x, 'de> de::SeqAccess<'de> for TableSeq<'x, 'de> {
    type Error = Error;
    fn next_element_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        if self.i >= self.n {
            return Ok(None);
        }
        let row = RowDe { keys: self.keys, cols: self.cols, i: self.i };
        self.i += 1;
        seed.deserialize(row).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.n - self.i)
    }
}

/// One row of a table (an object made of the i-th element of each column)
#[derive(Clone, Copy)]
struct RowDe<'x, 'de> {
    keys: &'x [&'de str],
    cols: &'x [Col<'de>],
    i: usize,
}
impl<'x, 'de> de::Deserializer<'de> for RowDe<'x, 'de> {
    type Error = Error;
    fn deserialize_any<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        v.visit_map(RowMap { row: self, j: 0 })
    }
    fn deserialize_option<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        v.visit_some(self)
    }
    /// A newtype struct is written as the value it holds
    fn deserialize_newtype_struct<Vi: de::Visitor<'de>>(self, _name: &'static str, v: Vi) -> R<Vi::Value> {
        v.visit_newtype_struct(self)
    }
    /// Enums are written the way serde_json writes them: a unit variant as its name, any other
    /// variant as an object with one key (the name) holding its content
    fn deserialize_enum<Vi: de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        v: Vi,
    ) -> R<Vi::Value> {
        self.deserialize_any(EnumVisitor(v))
    }
    forward_rest!();
}

struct RowMap<'x, 'de> {
    row: RowDe<'x, 'de>,
    j: usize,
}
impl<'x, 'de> de::MapAccess<'de> for RowMap<'x, 'de> {
    type Error = Error;
    fn next_key_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        // Skip keys that are not in this row (tables whose rows have different keys)
        while let Some(Col::Sparse { map, .. }) = self.row.cols.get(self.j) {
            if map[self.row.i] != u32::MAX {
                break;
            }
            self.j += 1;
        }
        let Some(k) = self.row.keys.get(self.j) else {
            return Ok(None);
        };
        // Always the name, never a field number: the field list that serde passes to `deserialize_struct` also
        // holds the names given with `#[serde(alias)]`, so a position in it is not the number of the field
        seed.deserialize(KeyDe::borrowed(k)).map(Some)
    }
    fn next_value_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<S::Value> {
        let col = self.row.cols.get(self.j).ok_or("value before key")?;
        self.j += 1;
        seed.deserialize(ColElem { col, i: self.row.i })
    }
    fn size_hint(&self) -> Option<usize> {
        None
    }
}

/// The i-th element of a column
#[derive(Clone, Copy)]
struct ColElem<'x, 'de> {
    col: &'x Col<'de>,
    i: usize,
}
impl<'x, 'de> ColElem<'x, 'de> {
    fn is_null(&self) -> bool {
        match self.col {
            Col::Null => true,
            Col::Nullable { map, .. } => map[self.i] == u32::MAX,
            Col::Generic(ns) => matches!(ns[self.i], Node::Null),
            Col::Sparse { map, inner } => ColElem { col: inner, i: map[self.i] as usize }.is_null(),
            _ => false,
        }
    }
}
impl<'x, 'de> de::Deserializer<'de> for ColElem<'x, 'de> {
    type Error = Error;
    fn deserialize_any<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        let i = self.i;
        match self.col {
            Col::Null => v.visit_unit(),
            Col::Bool(x) => v.visit_bool(x[i]),
            Col::Int(x) => v.visit_i64(x[i]),
            Col::F64(x) => v.visit_f64(x[i]),
            Col::Str(x) => visit_cow(&x[i], v),
            Col::Nullable { map, inner } => {
                let j = map[i];
                if j == u32::MAX { v.visit_unit() } else { ColElem { col: inner, i: j as usize }.deserialize_any(v) }
            }
            Col::Table { keys, cols, .. } => v.visit_map(RowMap { row: RowDe { keys, cols, i }, j: 0 }),
            Col::List { offs, inner } => visit_array(ColSeq { col: inner, i: offs[i], end: offs[i + 1] }, v),
            Col::Generic(ns) => (&ns[i]).deserialize_any(v),
            Col::Sparse { map, inner } => ColElem { col: inner, i: map[i] as usize }.deserialize_any(v),
            Col::Tuple(cols) => visit_array(TupleSeq { cols, i, j: 0 }, v),
        }
    }
    fn deserialize_option<Vi: de::Visitor<'de>>(self, v: Vi) -> R<Vi::Value> {
        if self.is_null() { v.visit_none() } else { v.visit_some(self) }
    }
    /// A newtype struct is written as the value it holds
    fn deserialize_newtype_struct<Vi: de::Visitor<'de>>(self, _name: &'static str, v: Vi) -> R<Vi::Value> {
        v.visit_newtype_struct(self)
    }
    /// Enums are written the way serde_json writes them: a unit variant as its name, any other
    /// variant as an object with one key (the name) holding its content
    fn deserialize_enum<Vi: de::Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        v: Vi,
    ) -> R<Vi::Value> {
        self.deserialize_any(EnumVisitor(v))
    }
    forward_rest!();
}

/// One row of a list column (a slice of the flattened elements)
struct ColSeq<'x, 'de> {
    col: &'x Col<'de>,
    i: usize,
    end: usize,
}
impl<'x, 'de> de::SeqAccess<'de> for ColSeq<'x, 'de> {
    type Error = Error;
    fn next_element_seed<S: de::DeserializeSeed<'de>>(&mut self, seed: S) -> R<Option<S::Value>> {
        if self.i >= self.end {
            return Ok(None);
        }
        let e = ColElem { col: self.col, i: self.i };
        self.i += 1;
        seed.deserialize(e).map(Some)
    }
    fn size_hint(&self) -> Option<usize> {
        Some(self.end - self.i)
    }
}

// =====================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rt(v: Value) {
        let b = encode(&v);
        assert_eq!(decode(&b).unwrap(), v, "roundtrip failed");
        // The typed path (through V) gives the same bytes
        let b2 = to_vec(&v).unwrap();
        assert_eq!(from_slice::<Value>(&b2).unwrap(), v, "typed roundtrip failed");
    }

    #[test]
    fn basics() {
        rt(json!(null));
        rt(json!([1, -1, 111, 112, -16, -17, i64::MAX, i64::MIN, u64::MAX]));
        rt(json!({"a": 1.5, "b": 0.1, "c": 1e300, "d": "x", "e": [true, false, null]}));
        rt(json!([{"a": 1}, {"a": 2}, {"a": null}]));
        rt(json!([{"a": "2026-01-01T00:00:00Z"}, {"a": "2026-02-30T00:00:00Z"}]));
        rt(json!([{"t": "2026-01-01T00:00:00.123Z"}, {"t": "1969-12-31T23:59:59.999Z"}]));
        rt(json!([{"u": "https://x/1.jpg"}, {"u": "https://x/01.jpg"}, {"u": "https://x/.jpg"}]));
        rt(json!([{"u": "あいう"}, {"u": "あいえ"}]));
        rt(json!([{"x": [1, 2]}, {"x": []}, {"x": [3]}]));
        rt(json!([{"x": {"p": 1}}, {"x": {"p": 2}}]));
        rt(json!([{"x": {"p": 1}}, {"x": {"q": 2}}]));
        rt(json!([{"x": 1}, {"x": "s"}, {"x": 2.5}]));
        rt(json!([{"x": 1.0}, {"x": 2.25}, {"x": -0.5}]));
        rt(json!([{"x": 0.30000000000000004}, {"x": 1e-300}]));
        rt(json!([{"x": [[1], [2, 3]]}, {"x": [[], null]}]));
        rt(json!([{"x": null, "y": [null, {"z": 1}]}, {"x": null, "y": []}]));
        rt(json!([]));
        rt(json!([[1.5, 2.25], [3.5, 4.125], [-1e300, 0.1]]));
        rt(
            json!({"v": [0.174694, 0.344983, 0.5, 1.25, 2.5], "i": [1, 2, 3], "s": ["a", "b", "a"], "b": [true, false, true], "x": [1, "a"]}),
        );
        // A sequence of mixed integers and decimals is treated as decimals (as specified)
        assert_eq!(decode(&encode(&json!([0, 0.5]))).unwrap(), json!([0.0, 0.5]));
        rt(json!([[[1, 2], [3]], [[4]]]));
        rt(json!([{}, {}]));
        // Revision 2: tables whose rows have different keys, maps, tuples
        rt(json!([{"a": 1, "b": "x"}, {"a": 2}, {"b": "y", "c": null}, {"a": 3, "b": "z"}]));
        rt(json!([{"r": [{"a": 1, "b": 2}, {"a": 3}]}, {"r": [{"b": 4}, {"a": 5, "b": null}]}]));
        let m: serde_json::Map<String, Value> =
            (0..20).map(|i| (format!("plugin-{i}"), json!({"v": format!("1.{i}"), "deps": [i], "opt": if i % 3 == 0 { json!(true) } else { json!(null) }}))).collect();
        rt(Value::Object(m));
        let m2: serde_json::Map<String, Value> = (0..70).map(|i| (format!("k{i}"), json!(i * 3))).collect();
        rt(Value::Object(m2));
        let mut m3: serde_json::Map<String, Value> = (0..9).map(|i| (format!("x-{i}"), json!({"p": i}))).collect();
        m3.insert("y-0".into(), json!({"q": "only"}));
        rt(Value::Object(m3));
        rt(json!([["a", 1, true], ["b", 2, null], ["c", -3, false]]));
        rt(json!({"rows": [["2026-01-01T00:00:00Z", 1, "x"], ["2026-01-02T00:00:00Z", 2, "y"]]}));
        rt(json!([[["a", 1], ["b", 2]], [["c", 3]]]));
    }

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Item<'a> {
        id: u32,
        #[serde(borrow)]
        name: &'a str,
        score: Option<f32>,
        tags: Vec<String>,
        inner: Inner,
    }
    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Inner {
        ok: bool,
        n: i8,
    }

    #[test]
    fn typed_zero_copy() {
        let items = vec![
            Item { id: 1, name: "alpha", score: Some(1.5), tags: vec!["a".into()], inner: Inner { ok: true, n: -3 } },
            Item { id: 2, name: "beta", score: None, tags: vec![], inner: Inner { ok: false, n: 7 } },
            Item {
                id: 3,
                name: "beta",
                score: Some(0.25),
                tags: vec!["b".into(), "c".into()],
                inner: Inner { ok: true, n: 0 },
            },
        ];
        let b = to_vec(&items).unwrap();
        let back: Vec<Item> = from_slice(&b).unwrap();
        assert_eq!(back, items);
        // &str fields point directly into the input buffer (no copy)
        let r = b.as_ptr_range();
        assert!(r.contains(&back[0].name.as_ptr()));
    }

    #[test]
    fn with_dict() {
        let v = json!({"a": 1, "b": [{"c": 2}, {"c": 3}], "z": {"y": "q"}});
        let d = KeyDict::learn([&json!({"a": 0, "b": [{"c": 0}]})]);
        let b = encode_with_dict(&v, &d);
        assert_eq!(decode_with_dict(&b, &d).unwrap(), v);
        assert!(b.len() < encode(&v).len());
    }

    #[test]
    fn garbage_does_not_panic() {
        let mut seed = 1u64;
        for _ in 0..50000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let len = (seed % 48) as usize;
            let mut b = vec![VERSION];
            let mut s = seed;
            for _ in 0..len {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1);
                b.push((s >> 56) as u8);
            }
            let _ = decode(&b);
        }
        // Corrupting valid data one byte at a time never panics
        let good = encode(&json!([{"a": 1, "b": "x", "c": [1, 2], "d": null}, {"a": 2, "b": "y", "c": [], "d": 1.5}]));
        for i in 1..good.len() {
            for x in [0u8, 1, 0x7f, 0x80, 0xff] {
                let mut b = good.clone();
                b[i] = x;
                let _ = decode(&b);
                let _ = decode(&b[..i]);
            }
        }
    }
}
