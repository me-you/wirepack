//! WirePack Schema (compiled)
//!
//! As with Protocol Buffers, both sides share a schema and use code generated for each type.
//! `wirepack generate api.wpsc --rust api.rs` writes struct definitions and calls to
//! [`wirepack_struct!`](crate::wirepack_struct) (you can also write `wirepack_struct!` by hand).
//!
//! Differences from WirePack Dynamic:
//! - No key names and no value type tags. Each field is written as "field number + data"
//! - Columns are built directly from struct fields, without intermediate values (such as JSON values)
//! - The column encodings (delta, dictionary, prefix removal, timestamps as integers, bit packing, ...) are the same
//! - A column with a single value omits the byte that names its encoding
//!
//! Format revision 2 (`0x54`). The encoder always writes revision 2; the decoder reads revisions 1 (`0x53`) and 2.
//! - A field header is `number × 8 + wire kind`. Kind 0: one integer (varint only), 1: bits for booleans,
//!   2: length + data, 3 / 4: one ISO 8601 timestamp (seconds / milliseconds) as an integer
//! - Fields with only default values (0, false, "", null, empty list) are not written
//! - A single string is written without its inner length; a single optional value with a value is written without bits
//!
//! Schema evolution (same rules as Protocol Buffers):
//! - Adding fields: old readers skip unknown field numbers
//! - Removing fields: new readers fill missing fields with defaults (0, "", false, None, empty list)
//! - Never reuse a field number and never change a field's type (add a new number instead)

use crate::dynamic::{
    Col, DecodeLimits, Enc, Encoder, Error, P, R, Session, bitmap, charge, charge_bytes, format_iso, parse_iso,
};
use std::borrow::Cow;

pub const VERSION_S: u8 = 0x53; // 'S' (format revision 1)
pub const VERSION_S2: u8 = 0x54; // 'T' (format revision 2)

pub const WT_INT: u8 = 0;
pub const WT_BITS: u8 = 1;
pub const WT_LEN: u8 = 2;
pub const WT_ISO_S: u8 = 3;
pub const WT_ISO_MS: u8 = 4;

/// Encoding of a field (column) whose type is fixed by the schema
pub trait Field: Sized + Default {
    /// Writes n values as one column (n = vals.len())
    fn enc(vals: &[&Self], e: &mut Enc);
    /// Reads n values as one column
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>>;
    /// Whether the value is the default (fields with only default values are not written)
    fn is_default(&self) -> bool {
        false
    }
    /// Revision 2: writes a field (header + data)
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        enc_len_field::<Self>(num, vals, e)
    }
    /// Revision 2: reads the data of a field
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        dec_len_field::<Self>(wt, b, n)
    }
    /// Counts against the decode limits what n values filled in for a missing field (schema
    /// evolution, omitted defaults) would count if they were decoded: nothing for scalars, n rows and
    /// a nesting level for a message (and its own message fields). The values themselves are
    /// `Default::default()`, so custom defaults are kept
    fn fill_cost(_n: usize) -> R<()> {
        Ok(())
    }
}

#[inline]
fn tag(e: &mut Enc, num: u32, wt: u8) {
    put_varint(&mut e.buf, ((num as u64) << 3) | wt as u64);
}

/// Writes "length + data"
#[doc(hidden)]
pub fn enc_len_field<T: Field>(num: u32, vals: &[&T], e: &mut Enc) {
    tag(e, num, WT_LEN);
    let start = e.buf.len();
    e.buf.push(0); // placeholder for the length (most columns are under 128 bytes and fit in one byte)
    T::enc(vals, e);
    let len = e.buf.len() - start - 1;
    if len < 0x80 {
        e.buf[start] = len as u8;
    } else {
        let mut v = Vec::with_capacity(5);
        put_varint(&mut v, len as u64);
        e.buf.splice(start..start + 1, v);
    }
}

/// Reads data as revision 2 (nested messages are revision 2 too)
#[doc(hidden)]
pub fn sub_v2(b: &[u8]) -> P<'_> {
    let mut p = P::new(b);
    p.v2 = true;
    p
}

#[doc(hidden)]
pub fn dec_len_field<T: Field>(wt: u8, b: &[u8], n: usize) -> R<Vec<T>> {
    if wt != WT_LEN {
        return Err("unexpected wire type".into());
    }
    let mut sp = sub_v2(b);
    let v = T::dec(&mut sp, n)?;
    if sp.p != b.len() {
        return Err("trailing bytes".into());
    }
    Ok(v)
}

// ---------- integers ----------

#[inline]
pub fn put_varint(buf: &mut Vec<u8>, mut x: u64) {
    while x >= 0x80 {
        buf.push((x as u8) | 0x80);
        x >>= 7;
    }
    buf.push(x as u8);
}
#[inline]
fn zz(x: i64) -> u64 {
    ((x << 1) ^ (x >> 63)) as u64
}
#[inline]
fn unzz(x: u64) -> i64 {
    ((x >> 1) as i64) ^ -((x & 1) as i64)
}

fn enc_ints(xs: &[i64], e: &mut Enc) {
    match xs.len() {
        0 => {}
        1 => put_varint(&mut e.buf, zz(xs[0])),
        _ => e.int_col(xs),
    }
}
fn dec_ints(p: &mut P, n: usize) -> R<Vec<i64>> {
    match n {
        0 => Ok(Vec::new()),
        1 => Ok(vec![unzz(p.varint()?)]),
        _ => p.ints(n),
    }
}

macro_rules! int_field {
    ($($t:ty),*) => {$(
        impl Field for $t {
            fn enc(vals: &[&Self], e: &mut Enc) {
                let xs: Vec<i64> = vals.iter().map(|&&x| x as i64).collect();
                enc_ints(&xs, e);
            }
            fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
                dec_ints(p, n)?
                    .into_iter()
                    .map(|x| <$t>::try_from(x).map_err(|_| Error::from("integer out of range")))
                    .collect()
            }
            fn is_default(&self) -> bool {
                *self == 0
            }
            fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
                int_field_enc(num, vals.iter().map(|&&x| x as i64), vals.len(), e, |e| Self::enc(vals, e))
            }
            fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
                int_field_dec(wt, b, n)?
                    .into_iter()
                    .map(|x| <$t>::try_from(x).map_err(|_| Error::from("integer out of range")))
                    .collect()
            }
        }
    )*};
}
int_field!(i8, i16, i32, i64, u8, u16, u32);

/// Integer column: a single value is just a varint (kind 0); two or more get a length
fn int_field_enc(num: u32, mut xs: impl Iterator<Item = i64>, n: usize, e: &mut Enc, col: impl FnOnce(&mut Enc)) {
    if n == 1 {
        tag(e, num, WT_INT);
        put_varint(&mut e.buf, zz(xs.next().unwrap()));
    } else {
        tag(e, num, WT_LEN);
        let start = e.buf.len();
        e.buf.push(0);
        col(e);
        let len = e.buf.len() - start - 1;
        if len < 0x80 {
            e.buf[start] = len as u8;
        } else {
            let mut v = Vec::with_capacity(5);
            put_varint(&mut v, len as u64);
            e.buf.splice(start..start + 1, v);
        }
    }
}
fn int_field_dec(wt: u8, b: &[u8], n: usize) -> R<Vec<i64>> {
    if wt != WT_INT && wt != WT_LEN {
        return Err("unexpected wire type".into());
    }
    let mut sp = P::new(b);
    let v = dec_ints(&mut sp, n)?;
    if sp.p != b.len() {
        return Err("trailing bytes".into());
    }
    Ok(v)
}

impl Field for u64 {
    fn enc(vals: &[&Self], e: &mut Enc) {
        // Kept as the same bit pattern in an i64 (always round-trips)
        let xs: Vec<i64> = vals.iter().map(|&&x| x as i64).collect();
        enc_ints(&xs, e);
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        Ok(dec_ints(p, n)?.into_iter().map(|x| x as u64).collect())
    }
    fn is_default(&self) -> bool {
        *self == 0
    }
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        int_field_enc(num, vals.iter().map(|&&x| x as i64), vals.len(), e, |e| Self::enc(vals, e))
    }
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        Ok(int_field_dec(wt, b, n)?.into_iter().map(|x| x as u64).collect())
    }
}

// ---------- booleans ----------

impl Field for bool {
    fn enc(vals: &[&Self], e: &mut Enc) {
        if !vals.is_empty() {
            bitmap(&mut e.buf, vals.iter().map(|&&b| b));
        }
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        p.bits(n)
    }
    fn is_default(&self) -> bool {
        !*self
    }
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        tag(e, num, WT_BITS);
        Self::enc(vals, e);
    }
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        if wt != WT_BITS {
            return Err("unexpected wire type".into());
        }
        let mut sp = P::new(b);
        let v = sp.bits(n)?;
        if sp.p != b.len() {
            return Err("trailing bytes".into());
        }
        Ok(v)
    }
}

// ---------- decimals ----------

impl Field for f64 {
    fn enc(vals: &[&Self], e: &mut Enc) {
        if !vals.is_empty() {
            let fs: Vec<f64> = vals.iter().map(|&&f| f).collect();
            e.floats(&fs);
        }
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        match p.column_uncounted(n)? {
            Col::F64(v) => Ok(v),
            _ => Err("expected float column".into()),
        }
    }
    fn is_default(&self) -> bool {
        self.to_bits() == 0
    }
}

// ---------- strings ----------

impl Field for String {
    fn enc(vals: &[&Self], e: &mut Enc) {
        match vals.len() {
            0 => {}
            1 => {
                put_varint(&mut e.buf, vals[0].len() as u64);
                e.buf.extend_from_slice(vals[0].as_bytes());
            }
            _ => {
                let ss: Vec<&str> = vals.iter().map(|s| s.as_str()).collect();
                e.str_column(&ss);
            }
        }
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        match n {
            0 => Ok(Vec::new()),
            1 => {
                let l = p.len()?;
                charge_bytes(l)?;
                Ok(vec![p.s(l)?.to_owned()])
            }
            _ => match p.column_uncounted(n)? {
                Col::Str(v) => Ok(v.into_iter().map(Cow::into_owned).collect()),
                _ => Err("expected string column".into()),
            },
        }
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        if vals.len() == 1 { str1_enc(num, vals[0], e) } else { enc_len_field(num, vals, e) }
    }
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        if n == 1 { Ok(vec![str1_dec(wt, b)?]) } else { dec_len_field(wt, b, n) }
    }
}

/// A single string: timestamps become integers (kind 3 / 4); otherwise the inner length is omitted
#[doc(hidden)]
pub fn str1_enc(num: u32, s: &str, e: &mut Enc) {
    if let Some((variant, x)) = parse_iso(s) {
        tag(e, num, if variant == 0 { WT_ISO_S } else { WT_ISO_MS });
        put_varint(&mut e.buf, zz(x));
    } else {
        tag(e, num, WT_LEN);
        put_varint(&mut e.buf, s.len() as u64);
        e.buf.extend_from_slice(s.as_bytes());
    }
}
#[doc(hidden)]
pub fn str1_dec(wt: u8, b: &[u8]) -> R<String> {
    match wt {
        WT_LEN => {
            charge_bytes(b.len())?;
            Ok(std::str::from_utf8(b).map_err(|_| Error::from("utf8"))?.to_owned())
        }
        WT_ISO_S | WT_ISO_MS => {
            let mut sp = P::new(b);
            let x = unzz(sp.varint()?);
            if sp.p != b.len() {
                return Err("trailing bytes".into());
            }
            let s = format_iso(wt - WT_ISO_S, x);
            charge_bytes(s.len())?;
            Ok(s)
        }
        _ => Err("unexpected wire type".into()),
    }
}

// ---------- Option (columns with null) ----------

impl<T: Field> Field for Option<T> {
    fn enc(vals: &[&Self], e: &mut Enc) {
        if vals.is_empty() {
            return;
        }
        bitmap(&mut e.buf, vals.iter().map(|v| v.is_some()));
        let inner: Vec<&T> = vals.iter().filter_map(|v| v.as_ref()).collect();
        T::enc(&inner, e);
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        let present = p.bits(n)?;
        let cnt = present.iter().filter(|&&b| b).count();
        let mut inner = T::dec(p, cnt)?.into_iter();
        Ok(present.into_iter().map(|b| if b { inner.next() } else { None }).collect())
    }
    fn is_default(&self) -> bool {
        self.is_none()
    }
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        match vals {
            // A single present value is written without bits (a missing one omits the whole field)
            [Some(v)] => T::enc_field(num, &[v], e),
            _ => enc_len_field(num, vals, e),
        }
    }
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        if n == 1 { Ok(T::dec_field(wt, b, 1)?.into_iter().map(Some).collect()) } else { dec_len_field(wt, b, n) }
    }
}

// ---------- Vec (list columns: a column of lengths + a column of all elements) ----------

impl<T: Field> Field for Vec<T> {
    fn enc(vals: &[&Self], e: &mut Enc) {
        if vals.is_empty() {
            return;
        }
        let lens: Vec<i64> = vals.iter().map(|v| v.len() as i64).collect();
        enc_ints(&lens, e);
        let flat: Vec<&T> = vals.iter().flat_map(|v| v.iter()).collect();
        T::enc(&flat, e);
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        let lens = dec_ints(p, n)?;
        let mut total: usize = 0;
        for &l in &lens {
            if l < 0 {
                return Err("negative list length".into());
            }
            total = total.checked_add(l as usize).ok_or("list length overflow")?;
        }
        charge(total)?;
        let mut flat = T::dec(p, total)?.into_iter();
        Ok(lens.into_iter().map(|l| flat.by_ref().take(l as usize).collect()).collect())
    }
    fn is_default(&self) -> bool {
        self.is_empty()
    }
}

// ---------- Box (for recursive messages) ----------

impl<T: Field> Field for Box<T> {
    fn enc(vals: &[&Self], e: &mut Enc) {
        let inner: Vec<&T> = vals.iter().map(|b| &***b).collect();
        T::enc(&inner, e);
    }
    fn dec(p: &mut P, n: usize) -> R<Vec<Self>> {
        Ok(T::dec(p, n)?.into_iter().map(Box::new).collect())
    }
    fn is_default(&self) -> bool {
        (**self).is_default()
    }
    fn enc_field(num: u32, vals: &[&Self], e: &mut Enc) {
        let inner: Vec<&T> = vals.iter().map(|b| &***b).collect();
        T::enc_field(num, &inner, e)
    }
    fn dec_field(wt: u8, b: &[u8], n: usize) -> R<Vec<Self>> {
        Ok(T::dec_field(wt, b, n)?.into_iter().map(Box::new).collect())
    }
}

// ---------- structs (building blocks for the macro and generated code) ----------

/// Reads the fields of a struct as (number, wire kind, data). Revision 1 uses kind 255
#[doc(hidden)]
pub fn read_fields<'a>(p: &mut P<'a>, n: usize) -> R<Vec<(u64, u8, &'a [u8])>> {
    charge(n)?;
    let cnt = p.len()?;
    let mut out = Vec::with_capacity(p.cap(cnt));
    for _ in 0..cnt {
        if !p.v2 {
            let num = p.varint()?;
            let len = p.len()?;
            out.push((num, 255, p.bytes(len)?));
            continue;
        }
        let t = p.varint()?;
        let (num, wt) = (t >> 3, (t & 7) as u8);
        let b = match wt {
            WT_INT | WT_ISO_S | WT_ISO_MS => {
                let start = p.p;
                p.varint()?;
                &p.b[start..p.p]
            }
            WT_BITS => p.bytes(n.div_ceil(8))?,
            WT_LEN => {
                let len = p.len()?;
                p.bytes(len)?
            }
            _ => return Err("unknown wire type".into()),
        };
        out.push((num, wt, b));
    }
    Ok(out)
}

/// Reads the field with the given number, or fills defaults if it is missing (schema evolution, omitted defaults)
#[doc(hidden)]
pub fn dec_field<T: Field>(fields: &[(u64, u8, &[u8])], hint: usize, num: u32, n: usize) -> R<Vec<T>> {
    let found = match fields.get(hint) {
        Some(f) if f.0 == num as u64 => Some(*f),
        _ => fields.iter().find(|f| f.0 == num as u64).copied(),
    };
    match found {
        Some((_, 255, b)) => {
            let mut sp = P::new(b);
            let v = T::dec(&mut sp, n)?;
            if sp.p != b.len() {
                return Err(format!("field {num}: trailing bytes").into());
            }
            Ok(v)
        }
        Some((_, wt, b)) => T::dec_field(wt, b, n).map_err(|e| format!("field {num}: {e}").into()),
        None => {
            T::fill_cost(n)?;
            Ok((0..n).map(|_| T::default()).collect())
        }
    }
}

/// Generates column encoding / decoding for a struct from its schema declaration
///
/// ```ignore
/// wirepack_struct!(Album { 1 => id: i64, 2 => name: String });
/// ```
#[macro_export]
macro_rules! wirepack_struct {
    ($t:ident { $($num:literal => $f:ident : $ft:ty),* $(,)? }) => {
        impl $crate::schema::Field for $t {
            fn enc(vals: &[&Self], e: &mut $crate::dynamic::Enc) {
                if vals.is_empty() {
                    return;
                }
                // Fields with only default values are not written
                let write: ::std::vec::Vec<bool> =
                    ::std::vec![$( !vals.iter().all(|v| <$ft as $crate::schema::Field>::is_default(&v.$f)) ),*];
                let cnt = write.iter().filter(|&&w| w).count();
                $crate::schema::put_varint(&mut e.buf, cnt as u64);
                let mut i = 0usize;
                $(
                    if write[i] {
                        let col: ::std::vec::Vec<&$ft> = vals.iter().map(|v| &v.$f).collect();
                        <$ft as $crate::schema::Field>::enc_field($num, &col, e);
                    }
                    i += 1;
                )*
                let _ = i;
            }
            #[allow(unused_assignments, unused_mut, unused_variables)]
            fn dec(p: &mut $crate::dynamic::P, n: usize) -> $crate::dynamic::R<::std::vec::Vec<Self>> {
                if n == 0 {
                    return ::std::result::Result::Ok(::std::vec::Vec::new());
                }
                let _depth = $crate::dynamic::Depth::enter()?;
                let fields = $crate::schema::read_fields(p, n)?;
                let mut hint = 0usize;
                $(
                    let mut $f = $crate::schema::dec_field::<$ft>(&fields, hint, $num, n)?.into_iter();
                    if fields.get(hint).map_or(false, |f| f.0 == $num as u64) {
                        hint += 1;
                    }
                )*
                ::std::result::Result::Ok((0..n).map(|_| $t { $( $f: $f.next().unwrap(), )* }).collect())
            }
            /// A message filled in for a missing field: n rows and a nesting level, and its own message fields
            fn fill_cost(n: usize) -> $crate::dynamic::R<()> {
                if n == 0 {
                    return ::std::result::Result::Ok(());
                }
                let _depth = $crate::dynamic::Depth::enter()?;
                $crate::dynamic::charge(n)?;
                $( <$ft as $crate::schema::Field>::fill_cost(n)?; )*
                ::std::result::Result::Ok(())
            }
        }
    };
}

/// For serde: reads null as the default value (empty list, ...). Used by generated code for Protocol Buffers
#[doc(hidden)]
pub fn null_as_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + serde::Deserialize<'de>,
{
    use serde::Deserialize;
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

// ---------- entry points ----------

/// Encodes a value of a schema type as WirePack Schema
pub fn to_vec<T: Field>(t: &T) -> Vec<u8> {
    let mut e = Enc::default();
    e.buf.reserve(1024);
    e.buf.push(VERSION_S2);
    T::enc(&[t], &mut e);
    e.buf
}

/// Same as [`to_vec`], reusing an encoder (it remembers the encoding chosen for each column and skips the comparison)
pub fn to_vec_reuse<T: Field>(enc: &mut Encoder, t: &T) -> Vec<u8> {
    let e = enc.begin();
    e.buf[0] = VERSION_S2;
    T::enc(&[t], e);
    enc.finish()
}

/// Decodes WirePack Schema bytes (format revision 1 or 2)
pub fn from_slice<T: Field>(b: &[u8]) -> R<T> {
    from_slice_with_limits(b, &DecodeLimits::DEFAULT)
}

/// Same as [`from_slice`] with custom [`DecodeLimits`]
pub fn from_slice_with_limits<T: Field>(b: &[u8], limits: &DecodeLimits) -> R<T> {
    let _s = Session::begin(limits);
    let mut p = P::new(b);
    match p.u8()? {
        VERSION_S => {}
        VERSION_S2 => p.v2 = true,
        _ => return Err("not a WirePack Schema message".into()),
    }
    let mut v = T::dec(&mut p, 1)?;
    if p.p != b.len() {
        return Err("trailing bytes".into());
    }
    v.pop().ok_or_else(|| "empty".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Clone, Default)]
    struct Inner {
        a: Option<i32>,
        t: Vec<String>,
    }
    crate::wirepack_struct!(Inner { 1 => a: Option<i32>, 2 => t: Vec<String> });

    #[derive(Debug, PartialEq, Clone, Default)]
    struct Outer {
        id: u64,
        name: String,
        when: String,
        score: f64,
        flag: bool,
        inner: Option<Inner>,
        list: Vec<Inner>,
    }
    crate::wirepack_struct!(Outer {
        1 => id: u64, 2 => name: String, 3 => when: String, 4 => score: f64,
        5 => flag: bool, 6 => inner: Option<Inner>, 7 => list: Vec<Inner>
    });

    fn sample(k: u64) -> Outer {
        Outer {
            id: u64::MAX - k,
            name: format!("名前{k}").repeat(1 + k as usize * 10),
            when: "2026-12-06T12:00:00Z".into(),
            score: 0.1 * k as f64,
            flag: k % 2 == 0,
            inner: if k % 3 == 0 {
                None
            } else {
                Some(Inner { a: Some(k as i32), t: vec!["x".into(); k as usize % 3] })
            },
            list: (0..k % 4)
                .map(|j| Inner { a: if j % 2 == 0 { None } else { Some(-(j as i32)) }, t: vec![] })
                .collect(),
        }
    }

    #[test]
    fn roundtrip() {
        for k in 0..10 {
            let o = sample(k);
            assert_eq!(from_slice::<Outer>(&to_vec(&o)).unwrap(), o);
            let v: Vec<Outer> = (0..k).map(sample).collect();
            assert_eq!(from_slice::<Vec<Outer>>(&to_vec(&v)).unwrap(), v);
        }
    }

    // ---- schema evolution ----
    #[derive(Debug, PartialEq, Clone, Default)]
    struct UserV1 {
        id: i64,
        name: String,
    }
    crate::wirepack_struct!(UserV1 { 1 => id: i64, 2 => name: String });

    #[derive(Debug, PartialEq, Clone, Default)]
    struct UserV2 {
        id: i64,
        // name(2) is removed; 3 and 4 are added
        email: String,
        tags: Vec<String>,
    }
    crate::wirepack_struct!(UserV2 { 1 => id: i64, 3 => email: String, 4 => tags: Vec<String> });

    #[test]
    fn schema_evolution() {
        let v1 = vec![UserV1 { id: 1, name: "a".into() }, UserV1 { id: 2, name: "b".into() }];
        let as_v2: Vec<UserV2> = from_slice(&to_vec(&v1)).unwrap();
        assert_eq!(as_v2, vec![UserV2 { id: 1, ..Default::default() }, UserV2 { id: 2, ..Default::default() }]);
        let v2 = vec![UserV2 { id: 9, email: "x@y".into(), tags: vec!["t".into()] }];
        let as_v1: Vec<UserV1> = from_slice(&to_vec(&v2)).unwrap();
        assert_eq!(as_v1, vec![UserV1 { id: 9, name: String::new() }]);
    }

    #[test]
    fn reuse_encoder_stays_correct() {
        let mut enc = Encoder::new();
        for k in 0..40u64 {
            let mut v: Vec<Outer> = (0..(k % 7) + 2).map(sample).collect();
            if k % 5 == 0 {
                for (i, o) in v.iter_mut().enumerate() {
                    o.when = format!("not a date {i}");
                    o.score = 1.0 / 3.0 + i as f64;
                }
            }
            let b = to_vec_reuse(&mut enc, &v);
            assert_eq!(from_slice::<Vec<Outer>>(&b).unwrap(), v);
        }
    }

    #[test]
    fn garbage_does_not_panic() {
        let good = to_vec(&(0..6).map(sample).collect::<Vec<_>>());
        for i in 1..good.len() {
            for x in [0u8, 1, 0x7f, 0x80, 0xff] {
                let mut b = good.clone();
                b[i] = x;
                let _ = from_slice::<Vec<Outer>>(&b);
                let _ = from_slice::<Vec<Outer>>(&b[..i]);
            }
        }
    }
}
