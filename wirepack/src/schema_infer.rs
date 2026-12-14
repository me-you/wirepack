//! Infers a schema (.wpsc) from JSON samples.
//!
//! - Objects become messages (objects of the same shape share one message)
//! - Keys missing from some rows, or with null values, become optional (`T?`)
//! - Mixed integers and decimals become `f64`; integers above the `i64` range become `u64`
//! - What a schema cannot express (maps whose keys are not names, values of mixed types) is an error with the reason
//! - If the root is an array, it is wrapped as `message Root { items: [T] = 1; }` (`wrapped` is true)

use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Clone, Debug)]
enum S {
    Unknown, // only null, or the elements of an empty array
    Bool,
    Int { min: i128, max: i128 },
    Float,
    Str,
    List(Box<T>),
    Obj { fields: Vec<(String, T, usize)>, n: usize },
}

#[derive(Clone, Debug)]
struct T {
    s: S,
    nullable: bool,
}

fn is_ident(k: &str) -> bool {
    let mut c = k.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn shape(v: &Value, path: &str) -> Result<T, String> {
    let s = match v {
        Value::Null => {
            return Ok(T { s: S::Unknown, nullable: true });
        }
        Value::Bool(_) => S::Bool,
        Value::Number(n) => {
            if n.is_f64() {
                S::Float
            } else if let Some(i) = n.as_i64() {
                S::Int { min: i as i128, max: i as i128 }
            } else {
                let u = n.as_u64().unwrap() as i128;
                S::Int { min: u, max: u }
            }
        }
        Value::String(_) => S::Str,
        Value::Array(a) => {
            let mut t = T { s: S::Unknown, nullable: false };
            for (i, x) in a.iter().enumerate() {
                let xt = shape(x, &format!("{path}[{i}]"))?;
                t = merge(t, xt, &format!("{path}[]"))?;
            }
            S::List(Box::new(t))
        }
        Value::Object(m) => {
            let mut fields = Vec::with_capacity(m.len());
            for (k, x) in m {
                if !is_ident(k) {
                    return Err(format!(
                        "{path}: key \"{k}\" is not a valid name (maps with dynamic keys cannot be expressed in a schema)"
                    ));
                }
                fields.push((k.clone(), shape(x, &format!("{path}.{k}"))?, 1));
            }
            S::Obj { fields, n: 1 }
        }
    };
    Ok(T { s, nullable: false })
}

fn merge(a: T, b: T, path: &str) -> Result<T, String> {
    let nullable = a.nullable || b.nullable;
    let s = match (a.s, b.s) {
        (S::Unknown, x) | (x, S::Unknown) => x,
        (S::Bool, S::Bool) => S::Bool,
        (S::Str, S::Str) => S::Str,
        (S::Int { min: a1, max: a2 }, S::Int { min: b1, max: b2 }) => S::Int { min: a1.min(b1), max: a2.max(b2) },
        (S::Int { .. } | S::Float, S::Int { .. } | S::Float) => S::Float,
        (S::List(x), S::List(y)) => S::List(Box::new(merge(*x, *y, &format!("{path}[]"))?)),
        (S::Obj { fields: mut fa, n: na }, S::Obj { fields: fb, n: nb }) => {
            for (k, t, c) in fb {
                if let Some(e) = fa.iter_mut().find(|e| e.0 == k) {
                    let old = std::mem::replace(&mut e.1, T { s: S::Unknown, nullable: false });
                    e.1 = merge(old, t, &format!("{path}.{k}"))?;
                    e.2 += c;
                } else {
                    fa.push((k, t, c));
                }
            }
            S::Obj { fields: fa, n: na + nb }
        }
        (x, y) => {
            return Err(format!("{path}: mixed types ({} and {})", kind(&x), kind(&y)));
        }
    };
    Ok(T { s, nullable })
}

fn kind(s: &S) -> &'static str {
    match s {
        S::Unknown => "null",
        S::Bool => "boolean",
        S::Int { .. } => "integer",
        S::Float => "decimal",
        S::Str => "string",
        S::List(_) => "array",
        S::Obj { .. } => "object",
    }
}

fn pascal(k: &str) -> String {
    let mut out = String::new();
    let mut up = true;
    for c in k.chars() {
        if c == '_' {
            up = true;
        } else if up {
            out.extend(c.to_uppercase());
            up = false;
        } else {
            out.push(c);
        }
    }
    if out.is_empty() || !out.chars().next().unwrap().is_ascii_alphabetic() {
        out.insert(0, 'M');
    }
    out
}

struct Emit {
    msgs: Vec<(String, String)>, // (name, body)
    by_sig: HashMap<String, String>,
    used: HashMap<String, usize>,
}

impl Emit {
    fn ty(&mut self, t: &T, hint: &str) -> String {
        match &t.s {
            S::Unknown => "string".into(),
            S::Bool => "bool".into(),
            S::Int { min, max } => {
                if *max > i64::MAX as i128 || *min < i64::MIN as i128 {
                    "u64".into()
                } else {
                    "i64".into()
                }
            }
            S::Float => "f64".into(),
            S::Str => "string".into(),
            S::List(e) => {
                let inner = self.ty(e, hint);
                if e.nullable { format!("[{inner}?]") } else { format!("[{inner}]") }
            }
            S::Obj { fields, n } => {
                let mut body = String::new();
                for (i, (k, ft, c)) in fields.iter().enumerate() {
                    let mut ty = self.ty(ft, k);
                    if ft.nullable || c < n || matches!(ft.s, S::Unknown) {
                        ty.push('?');
                    }
                    let _ = writeln!(body, "  {k}: {ty} = {};", i + 1);
                }
                if let Some(name) = self.by_sig.get(&body) {
                    return name.clone();
                }
                let base = pascal(hint);
                let cnt = self.used.entry(base.clone()).or_insert(0);
                *cnt += 1;
                let name = if *cnt == 1 { base } else { format!("{base}{cnt}") };
                self.by_sig.insert(body.clone(), name.clone());
                self.msgs.push((name.clone(), body));
                name
            }
        }
    }
}

pub struct Inferred {
    /// The schema text (.wpsc)
    pub wpsc: String,
    /// Name of the root message
    pub root: String,
    /// Whether the root was an array and was wrapped as `{ items: [...] }`
    pub wrapped: bool,
}

/// Infers a schema from a sample value. `root_name` is the name of the root message
pub fn infer(v: &Value, root_name: &str) -> Result<Inferred, String> {
    let wrapped = !v.is_object();
    let t = if wrapped {
        let items = shape(v, "$")?;
        if !matches!(items.s, S::List(_)) {
            return Err("the root is neither an object nor an array".into());
        }
        T { s: S::Obj { fields: vec![("items".into(), items, 1)], n: 1 }, nullable: false }
    } else {
        shape(v, "$")?
    };
    let mut e = Emit { msgs: vec![], by_sig: HashMap::new(), used: HashMap::new() };
    // Reserve the root name
    e.used.insert(pascal(root_name), 0);
    let root = e.ty(&t, root_name);
    let mut wpsc = String::from("// Schema inferred by `wirepack generate --infer`\n");
    for (name, body) in &e.msgs {
        let _ = write!(wpsc, "message {name} {{\n{body}}}\n");
    }
    // Check that the result parses
    crate::schema_lang::parse(&wpsc).map_err(|err| format!("the inferred schema is invalid: {err}"))?;
    Ok(Inferred { wpsc, root, wrapped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn infer_basic() {
        let v = json!({"items": [{"id": 1, "name": "a", "price": 1.5, "tags": ["x"], "opt": null},
                                 {"id": 2, "name": "b", "price": 2, "tags": [], "extra": {"k": true}}]});
        let r = infer(&v, "Root").unwrap();
        assert!(r.wpsc.contains("price: f64"));
        assert!(r.wpsc.contains("extra: Extra?"));
        assert!(r.wpsc.contains("opt: string?"));
        let s = crate::schema_dyn::Schema::parse(&r.wpsc).unwrap();
        let b = s.encode(&r.root, &v).unwrap();
        let back = s.decode(&r.root, &b).unwrap();
        assert_eq!(back["items"][1]["extra"]["k"], json!(true));
        assert!(infer(&json!({"m": {"123": 1}}), "R").is_err());
        assert!(infer(&json!({"x": [1, "a"]}), "R").is_err());
        let w = infer(&json!([{"a": 1}]), "Root").unwrap();
        assert!(w.wrapped);
    }
}
