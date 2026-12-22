//! WirePack Schema with a schema loaded at run time.
//!
//! Loads schema text (.wpsc) at run time and converts between JSON values and WirePack Schema.
//! Uses the same algorithm as generated code (`wirepack generate` + [`wirepack_struct!`](crate::wirepack_struct))
//! and produces the same bytes. Useful for the CLI, WebAssembly, or swapping schemas without rebuilding.

use crate::dynamic::{Col, DecodeLimits, Depth, Enc, Encoder, Error, P, R, Session, bitmap, charge, charge_bytes};
use crate::schema::{VERSION_S, VERSION_S2, WT_BITS, WT_INT, WT_LEN, put_varint, read_fields, sub_v2};
use crate::schema_lang::{Message, Ty, parse};
use serde_json::{Map, Number, Value};
use std::collections::HashMap;

pub struct Schema {
    msgs: Vec<Message>,
    by: HashMap<String, usize>,
}

static NULL: Value = Value::Null;

#[inline]
fn zz(x: i64) -> u64 {
    ((x << 1) ^ (x >> 63)) as u64
}
#[inline]
fn unzz(x: u64) -> i64 {
    ((x >> 1) as i64) ^ -((x & 1) as i64)
}

fn type_err(want: &str, v: &Value) -> Error {
    let got = match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    Error::from(format!("expected {want}, got {got}"))
}

/// Whether a value is the default (fields with only default values are not written; same as `is_default` in generated code)
fn is_default(ty: &Ty, v: &Value) -> bool {
    match (ty, v) {
        (_, Value::Null) => !matches!(ty, Ty::Msg(_)),
        (Ty::Bool, Value::Bool(b)) => !b,
        (Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64, Value::Number(n)) => n.as_i64() == Some(0) || n.as_u64() == Some(0),
        (Ty::F64, Value::Number(n)) => n.as_f64().is_some_and(|f| f.to_bits() == 0),
        (Ty::Str, Value::String(s)) => s.is_empty(),
        (Ty::List(_), Value::Array(a)) => a.is_empty(),
        _ => false,
    }
}

impl Schema {
    pub fn parse(src: &str) -> Result<Schema, String> {
        let msgs = parse(src)?;
        let by = msgs.iter().enumerate().map(|(i, m)| (m.name.clone(), i)).collect();
        Ok(Schema { msgs, by })
    }
    pub fn message_names(&self) -> Vec<&str> {
        self.msgs.iter().map(|m| m.name.as_str()).collect()
    }
    fn msg(&self, name: &str) -> R<&Message> {
        self.by.get(name).map(|&i| &self.msgs[i]).ok_or_else(|| format!("unknown message: {name}").into())
    }

    /// JSON value -> WirePack Schema
    pub fn encode(&self, name: &str, v: &Value) -> R<Vec<u8>> {
        let ty = Ty::Msg(self.msg(name)?.name.clone());
        let mut e = Enc::default();
        e.buf.push(VERSION_S2);
        self.enc_col(&ty, &[v], &mut e)?;
        Ok(e.buf)
    }
    /// Same as [`Schema::encode`], reusing an encoder (it remembers the encoding chosen for each column and skips the comparison)
    pub fn encode_reuse(&self, enc: &mut Encoder, name: &str, v: &Value) -> R<Vec<u8>> {
        let ty = Ty::Msg(self.msg(name)?.name.clone());
        let e = enc.begin();
        e.buf[0] = VERSION_S2;
        self.enc_col(&ty, &[v], e)?;
        Ok(enc.finish())
    }
    /// WirePack Schema -> JSON value
    pub fn decode(&self, name: &str, b: &[u8]) -> R<Value> {
        self.decode_with_limits(name, b, &DecodeLimits::DEFAULT)
    }
    /// Same as [`Schema::decode`] with custom [`DecodeLimits`]
    pub fn decode_with_limits(&self, name: &str, b: &[u8], limits: &DecodeLimits) -> R<Value> {
        let _s = Session::begin(limits);
        let ty = Ty::Msg(self.msg(name)?.name.clone());
        let mut p = P::new(b);
        match p.u8()? {
            VERSION_S => {}
            VERSION_S2 => p.v2 = true,
            _ => return Err("not a WirePack Schema message".into()),
        }
        let mut v = self.dec_col(&ty, &mut p, 1)?;
        if p.p != b.len() {
            return Err("trailing bytes".into());
        }
        Ok(v.pop().unwrap_or(Value::Null))
    }

    // ---------- encoding ----------

    fn enc_col(&self, ty: &Ty, vals: &[&Value], e: &mut Enc) -> R<()> {
        if vals.is_empty() {
            return Ok(());
        }
        match ty {
            Ty::Bool => {
                let mut bs = Vec::with_capacity(vals.len());
                for v in vals {
                    bs.push(match v {
                        Value::Bool(b) => *b,
                        Value::Null => false,
                        _ => return Err(type_err("bool", v)),
                    });
                }
                bitmap(&mut e.buf, bs.into_iter());
            }
            Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64 => {
                let mut xs = Vec::with_capacity(vals.len());
                for v in vals {
                    let x = match v {
                        Value::Null => 0,
                        Value::Number(n) if !n.is_f64() => match (ty, n.as_i64(), n.as_u64()) {
                            (Ty::U64, _, Some(u)) => u as i64,
                            (Ty::U32, Some(i), _) if (0..=u32::MAX as i64).contains(&i) => i,
                            (Ty::I32, Some(i), _) if (i32::MIN as i64..=i32::MAX as i64).contains(&i) => i,
                            (Ty::I64, Some(i), _) => i,
                            _ => return Err(format!("integer out of range: {n}").into()),
                        },
                        _ => return Err(type_err("an integer", v)),
                    };
                    xs.push(x);
                }
                if xs.len() == 1 {
                    put_varint(&mut e.buf, zz(xs[0]));
                } else {
                    e.int_col(&xs);
                }
            }
            Ty::F64 => {
                let mut fs = Vec::with_capacity(vals.len());
                for v in vals {
                    fs.push(match v {
                        Value::Null => 0.0,
                        Value::Number(n) => n.as_f64().unwrap(),
                        _ => return Err(type_err("a number", v)),
                    });
                }
                e.floats(&fs);
            }
            Ty::Str => {
                let mut ss = Vec::with_capacity(vals.len());
                for v in vals {
                    ss.push(match v {
                        Value::String(s) => s.as_str(),
                        Value::Null => "",
                        _ => return Err(type_err("a string", v)),
                    });
                }
                if ss.len() == 1 {
                    put_varint(&mut e.buf, ss[0].len() as u64);
                    e.buf.extend_from_slice(ss[0].as_bytes());
                } else {
                    e.str_column(&ss);
                }
            }
            Ty::Opt(inner) => {
                bitmap(&mut e.buf, vals.iter().map(|v| !v.is_null()));
                let nn: Vec<&Value> = vals.iter().copied().filter(|v| !v.is_null()).collect();
                self.enc_col(inner, &nn, e)?;
            }
            Ty::List(inner) => {
                let mut lens = Vec::with_capacity(vals.len());
                let mut flat = Vec::new();
                for v in vals {
                    match v {
                        Value::Array(a) => {
                            lens.push(a.len() as i64);
                            flat.extend(a.iter());
                        }
                        Value::Null => lens.push(0),
                        _ => return Err(type_err("an array", v)),
                    }
                }
                if lens.len() == 1 {
                    put_varint(&mut e.buf, zz(lens[0]));
                } else {
                    e.int_col(&lens);
                }
                self.enc_col(inner, &flat, e)?;
            }
            Ty::Msg(name) => {
                let m = self.msg(name)?;
                for v in vals {
                    if !matches!(v, Value::Object(_) | Value::Null) {
                        return Err(type_err(&format!("{name} (an object)"), v));
                    }
                }
                let cols: Vec<Vec<&Value>> =
                    m.fields.iter().map(|f| vals.iter().map(|v| v.get(&f.name).unwrap_or(&NULL)).collect()).collect();
                // Fields with only default values are not written
                let write: Vec<bool> =
                    m.fields.iter().zip(&cols).map(|(f, c)| !c.iter().all(|v| is_default(&f.ty, v))).collect();
                put_varint(&mut e.buf, write.iter().filter(|&&w| w).count() as u64);
                for ((f, col), w) in m.fields.iter().zip(&cols).zip(&write) {
                    if *w {
                        self.enc_field(f.num, &f.ty, col, e)
                            .map_err(|err| Error::from(format!("{name}.{}: {err}", f.name)))?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Revision 2: writes a field (header + data), with the same rules as `Field::enc_field` in generated code
    fn enc_field(&self, num: u32, ty: &Ty, vals: &[&Value], e: &mut Enc) -> R<()> {
        let tag = |e: &mut Enc, wt: u8| put_varint(&mut e.buf, ((num as u64) << 3) | wt as u64);
        if vals.len() == 1 {
            match ty {
                Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64 => {
                    tag(e, WT_INT);
                    return self.enc_col(ty, vals, e);
                }
                Ty::Str => {
                    let s = match vals[0] {
                        Value::String(s) => s.as_str(),
                        Value::Null => "",
                        v => return Err(type_err("a string", v)),
                    };
                    crate::schema::str1_enc(num, s, e);
                    return Ok(());
                }
                Ty::Opt(inner) if !vals[0].is_null() => return self.enc_field(num, inner, vals, e),
                _ => {}
            }
        }
        if matches!(ty, Ty::Bool) {
            tag(e, WT_BITS);
            return self.enc_col(ty, vals, e);
        }
        tag(e, WT_LEN);
        let start = e.buf.len();
        e.buf.push(0);
        self.enc_col(ty, vals, e)?;
        let len = e.buf.len() - start - 1;
        if len < 0x80 {
            e.buf[start] = len as u8;
        } else {
            let mut lv = Vec::with_capacity(5);
            put_varint(&mut lv, len as u64);
            e.buf.splice(start..start + 1, lv);
        }
        Ok(())
    }

    /// Revision 2: reads the data of a field
    fn dec_field(&self, ty: &Ty, wt: u8, b: &[u8], n: usize) -> R<Vec<Value>> {
        let whole = |r: R<Vec<Value>>, sp: &P| -> R<Vec<Value>> {
            let v = r?;
            if sp.p != b.len() {
                return Err("trailing bytes".into());
            }
            Ok(v)
        };
        if n == 1 {
            match ty {
                Ty::Str => return Ok(vec![Value::String(crate::schema::str1_dec(wt, b)?)]),
                Ty::Opt(inner) => return self.dec_field(inner, wt, b, 1),
                _ => {}
            }
        }
        match (ty, wt) {
            (Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64, WT_INT) if n == 1 => {
                let mut sp = P::new(b);
                let r = self.dec_col(ty, &mut sp, 1);
                whole(r, &sp)
            }
            (Ty::Bool, WT_BITS) => {
                let mut sp = P::new(b);
                let r = self.dec_col(ty, &mut sp, n);
                whole(r, &sp)
            }
            (Ty::Bool, _) => Err("unexpected wire type".into()),
            (_, WT_LEN) => {
                let mut sp = sub_v2(b);
                let r = self.dec_col(ty, &mut sp, n);
                whole(r, &sp)
            }
            _ => Err("unexpected wire type".into()),
        }
    }

    // ---------- decoding ----------

    /// Values filled in for a field missing from the data (schema evolution, omitted defaults)
    fn default_value(&self, ty: &Ty) -> Value {
        match ty {
            Ty::Bool => Value::Bool(false),
            Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64 => Value::from(0),
            Ty::F64 => Value::from(0.0),
            Ty::Str => Value::String(String::new()),
            Ty::Opt(_) => Value::Null,
            Ty::List(_) => Value::Array(Vec::new()),
            Ty::Msg(n) => {
                let m = &self.msgs[self.by[n]];
                Value::Object(m.fields.iter().map(|f| (f.name.clone(), self.default_value(&f.ty))).collect())
            }
        }
    }

    /// Counts what n filled-in values would count if they were decoded: nothing for scalars, n rows
    /// and a nesting level for a message (and its own message fields). Field names are not counted
    fn fill_cost(&self, ty: &Ty, n: usize) -> R<()> {
        if let (Ty::Msg(name), true) = (ty, n > 0) {
            let m = &self.msgs[self.by[name]];
            let _depth = Depth::enter()?;
            charge(n)?;
            for f in &m.fields {
                self.fill_cost(&f.ty, n)?;
            }
        }
        Ok(())
    }

    fn dec_ints(p: &mut P, n: usize) -> R<Vec<i64>> {
        match n {
            0 => Ok(Vec::new()),
            1 => Ok(vec![unzz(p.varint()?)]),
            _ => p.ints(n),
        }
    }

    fn dec_col(&self, ty: &Ty, p: &mut P, n: usize) -> R<Vec<Value>> {
        if n == 0 {
            return Ok(Vec::new());
        }
        Ok(match ty {
            Ty::Bool => p.bits(n)?.into_iter().map(Value::Bool).collect(),
            Ty::I32 | Ty::I64 | Ty::U32 | Ty::U64 => {
                let xs = Self::dec_ints(p, n)?;
                let mut out = Vec::with_capacity(xs.len());
                for x in xs {
                    out.push(match ty {
                        Ty::U64 => Value::from(x as u64),
                        Ty::U32 if (0..=u32::MAX as i64).contains(&x) => Value::from(x),
                        Ty::I32 if (i32::MIN as i64..=i32::MAX as i64).contains(&x) => Value::from(x),
                        Ty::I64 => Value::from(x),
                        _ => return Err("integer out of range".into()),
                    });
                }
                out
            }
            Ty::F64 => match p.column_uncounted(n)? {
                Col::F64(v) => v
                    .into_iter()
                    .map(|f| Number::from_f64(f).map(Value::Number).ok_or_else(|| Error::from("non-finite float")))
                    .collect::<R<_>>()?,
                _ => return Err("expected float column".into()),
            },
            Ty::Str => {
                if n == 1 {
                    let l = p.len()?;
                    charge_bytes(l)?;
                    vec![Value::String(p.s(l)?.to_owned())]
                } else {
                    match p.column_uncounted(n)? {
                        Col::Str(v) => v.into_iter().map(|s| Value::String(s.into_owned())).collect(),
                        _ => return Err("expected string column".into()),
                    }
                }
            }
            Ty::Opt(inner) => {
                let present = p.bits(n)?;
                let cnt = present.iter().filter(|&&b| b).count();
                let mut it = self.dec_col(inner, p, cnt)?.into_iter();
                present.into_iter().map(|b| if b { it.next().unwrap() } else { Value::Null }).collect()
            }
            Ty::List(inner) => {
                let lens = Self::dec_ints(p, n)?;
                let mut total = 0usize;
                for &l in &lens {
                    if l < 0 {
                        return Err("negative list length".into());
                    }
                    total = total.checked_add(l as usize).ok_or("list length overflow")?;
                }
                charge(total)?;
                let mut flat = self.dec_col(inner, p, total)?.into_iter();
                lens.into_iter().map(|l| Value::Array(flat.by_ref().take(l as usize).collect())).collect()
            }
            Ty::Msg(name) => {
                let m = self.msg(name)?;
                let _depth = Depth::enter()?;
                let fields = read_fields(p, n)?;
                let mut cols: Vec<std::vec::IntoIter<Value>> = Vec::with_capacity(m.fields.len());
                let mut hint = 0usize;
                for f in &m.fields {
                    let found = match fields.get(hint) {
                        Some(x) if x.0 == f.num as u64 => {
                            hint += 1;
                            Some(*x)
                        }
                        _ => fields.iter().find(|x| x.0 == f.num as u64).copied(),
                    };
                    let col = match found {
                        Some((_, 255, b)) => {
                            let mut sp = P::new(b);
                            let v = self.dec_col(&f.ty, &mut sp, n)?;
                            if sp.p != b.len() {
                                return Err(format!("{name}.{}: trailing bytes", f.name).into());
                            }
                            v
                        }
                        Some((_, wt, b)) => self
                            .dec_field(&f.ty, wt, b, n)
                            .map_err(|e| Error::from(format!("{name}.{}: {e}", f.name)))?,
                        None => {
                            self.fill_cost(&f.ty, n)?;
                            vec![self.default_value(&f.ty); n]
                        }
                    };
                    cols.push(col.into_iter());
                }
                (0..n)
                    .map(|_| {
                        let mut obj = Map::new();
                        for (f, c) in m.fields.iter().zip(cols.iter_mut()) {
                            obj.insert(f.name.clone(), c.next().unwrap());
                        }
                        Value::Object(obj)
                    })
                    .collect()
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_data as bench_data;

    const SRC: &str = include_str!("../tests/data/music.wpsc");

    #[test]
    fn same_bytes_as_compiled_and_roundtrip() {
        let s = Schema::parse(SRC).unwrap();
        for n in [0usize, 1, 2, 20, 300] {
            let m = bench_data::track_list(n, 9);
            let v = serde_json::to_value(&m).unwrap();
            let a = crate::schema::to_vec(&m);
            let b = s.encode("TrackList", &v).unwrap();
            assert_eq!(a, b, "compiled vs runtime bytes differ (n={n})");
            assert_eq!(s.decode("TrackList", &a).unwrap(), v);
        }
        let p = bench_data::profile();
        let v = serde_json::to_value(&p).unwrap();
        assert_eq!(crate::schema::to_vec(&p), s.encode("UserProfile", &v).unwrap());
    }

    #[test]
    fn missing_and_unknown_fields() {
        let s = Schema::parse("message A { x: i64 = 1; y: string = 2; z: [A] = 3; }").unwrap();
        let b = s.encode("A", &serde_json::json!({"x": 5, "extra": true})).unwrap();
        assert_eq!(s.decode("A", &b).unwrap(), serde_json::json!({"x": 5, "y": "", "z": []}));
        assert!(s.encode("A", &serde_json::json!({"x": "no"})).is_err());
        assert!(Schema::parse("message A { a: A = 1; }").is_err());
    }
}

/// Generated code compiles and produces the same bytes as the run-time schema
#[cfg(test)]
mod generated_code {
    #[allow(dead_code)]
    mod music {
        include!("../tests/data/music.rs");
    }
    use super::Schema;

    #[test]
    fn deep_recursion_is_an_error() {
        // With the raised limit below, an unoptimized build needs a little more than the 2 MiB stack
        // of a test thread to decode 200 levels with a run-time schema. The default limit fits in 2 MiB
        std::thread::Builder::new().stack_size(16 << 20).spawn(deep_recursion).unwrap().join().unwrap();
    }

    /// The default maximum depth protects the 2 MiB stack of a thread, in unoptimized builds too
    #[test]
    fn default_depth_fits_in_a_thread_stack() {
        use music::Comment;
        let chain = |n: i64| {
            let mut c = Comment { id: 0, ..Default::default() };
            for i in 1..n {
                c = Comment { id: i, replies: vec![c], ..Default::default() };
            }
            crate::schema::to_vec(&c)
        };
        let s = Schema::parse(include_str!("../tests/data/music.wpsc")).unwrap();
        let depth = i64::from(crate::DecodeLimits::DEFAULT.max_depth);
        let (deepest, too_deep) = (chain(depth), chain(depth + 1));
        let run = move || {
            assert!(crate::schema::from_slice::<Comment>(&deepest).is_ok());
            assert!(s.decode("Comment", &deepest).is_ok());
            assert!(crate::schema::from_slice::<Comment>(&too_deep).is_err());
            assert!(s.decode("Comment", &too_deep).is_err());
        };
        std::thread::Builder::new().stack_size(2 << 20).spawn(run).unwrap().join().unwrap();
    }

    fn deep_recursion() {
        use music::Comment;
        // A chain of 200 replies: deeper than the default maximum depth (each message is a level)
        let mut c = Comment { id: 0, ..Default::default() };
        for i in 1..200 {
            c = Comment { id: i, replies: vec![c], ..Default::default() };
        }
        let b = crate::schema::to_vec(&c);
        assert!(crate::schema::from_slice::<Comment>(&b).is_err());
        let s = Schema::parse(include_str!("../tests/data/music.wpsc")).unwrap();
        assert!(s.decode("Comment", &b).is_err());
        // Allowed with a larger limit: nested fields are read by their own parsers and share the depth
        let deep = crate::DecodeLimits { max_depth: 1000, ..Default::default() };
        assert_eq!(crate::schema::from_slice_with_limits::<Comment>(&b, &deep).unwrap(), c);
        assert!(s.decode_with_limits("Comment", &b, &deep).is_ok());
        // The value budget is shared with the parsers of nested fields too
        let tiny = crate::DecodeLimits { max_elements: 50, ..deep };
        assert!(crate::schema::from_slice_with_limits::<Comment>(&b, &tiny).is_err());
    }

    #[test]
    fn recursive_message() {
        use music::Comment;
        let tree = Comment {
            id: 1,
            body: "parent".into(),
            parent: Some(Box::new(Comment { id: 0, body: "ancestor".into(), ..Default::default() })),
            replies: vec![
                Comment { id: 2, body: "child 1".into(), ..Default::default() },
                Comment {
                    id: 3,
                    body: "child 2".into(),
                    replies: vec![Comment { id: 4, ..Default::default() }],
                    ..Default::default()
                },
            ],
        };
        let b = crate::schema::to_vec(&tree);
        assert_eq!(crate::schema::from_slice::<Comment>(&b).unwrap(), tree);
        let s = Schema::parse(include_str!("../tests/data/music.wpsc")).unwrap();
        let v = serde_json::to_value(&tree).unwrap();
        assert_eq!(s.encode("Comment", &v).unwrap(), b);
        // Functions that take a message name (for the CLI and WASM)
        let mut enc = crate::Encoder::new();
        let b2 = music::encode_json("Comment", &serde_json::to_vec(&v).unwrap(), &mut enc).unwrap();
        assert_eq!(b2, b);
        let back: serde_json::Value = serde_json::from_slice(&music::decode_json("Comment", &b2).unwrap()).unwrap();
        assert_eq!(back, v);
    }
}
