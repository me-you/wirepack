//! Parser for the schema language (.wpsc), shared by code generation and the run-time schema ([`crate::schema_dyn`]).

use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq)]
pub enum Ty {
    Bool,
    I32,
    I64,
    U32,
    U64,
    F64,
    Str,
    Msg(String),
    Opt(Box<Ty>),
    List(Box<Ty>),
}

#[derive(Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub num: u32,
}

#[derive(Debug)]
pub struct Message {
    pub name: String,
    pub fields: Vec<Field>,
}

// ---------- lexer ----------

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Num(u64),
    Sym(char),
}

fn lex(src: &str) -> Result<Vec<(Tok, usize)>, String> {
    let mut out = Vec::new();
    let b: Vec<char> = src.chars().collect();
    let mut i = 0;
    let mut line = 1;
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let s = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            out.push((Tok::Ident(b[s..i].iter().collect()), line));
        } else if c.is_ascii_digit() {
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let n: String = b[s..i].iter().collect();
            out.push((Tok::Num(n.parse().map_err(|_| format!("line {line}: number too large"))?), line));
        } else if "{}:;=?[]".contains(c) {
            out.push((Tok::Sym(c), line));
            i += 1;
        } else {
            return Err(format!("line {line}: unexpected character '{c}'"));
        }
    }
    Ok(out)
}

// ---------- parser ----------

struct Parser {
    t: Vec<(Tok, usize)>,
    i: usize,
}

impl Parser {
    fn line(&self) -> usize {
        self.t.get(self.i).or(self.t.last()).map(|x| x.1).unwrap_or(0)
    }
    fn err<T>(&self, m: &str) -> Result<T, String> {
        Err(format!("line {}: {m}", self.line()))
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).map(|x| x.0.clone());
        self.i += 1;
        t
    }
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|x| &x.0)
    }
    fn sym(&mut self, c: char) -> Result<(), String> {
        match self.next() {
            Some(Tok::Sym(x)) if x == c => Ok(()),
            _ => {
                self.i -= 1;
                self.err(&format!("expected '{c}'"))
            }
        }
    }
    fn ident(&mut self) -> Result<String, String> {
        match self.next() {
            Some(Tok::Ident(s)) => Ok(s),
            _ => {
                self.i -= 1;
                self.err("expected a name")
            }
        }
    }
    fn ty(&mut self) -> Result<Ty, String> {
        let base = if self.peek() == Some(&Tok::Sym('[')) {
            self.sym('[')?;
            let inner = self.ty()?;
            self.sym(']')?;
            Ty::List(Box::new(inner))
        } else {
            match self.ident()?.as_str() {
                "bool" => Ty::Bool,
                "i32" => Ty::I32,
                "i64" => Ty::I64,
                "u32" => Ty::U32,
                "u64" => Ty::U64,
                "f64" => Ty::F64,
                "string" => Ty::Str,
                other => Ty::Msg(other.to_string()),
            }
        };
        if self.peek() == Some(&Tok::Sym('?')) {
            self.sym('?')?;
            if matches!(base, Ty::Opt(_)) {
                return self.err("'??' is not allowed");
            }
            return Ok(Ty::Opt(Box::new(base)));
        }
        Ok(base)
    }
    fn file(&mut self) -> Result<Vec<Message>, String> {
        let mut msgs = Vec::new();
        while self.peek().is_some() {
            if self.ident()? != "message" {
                self.i -= 1;
                return self.err("expected 'message'");
            }
            let name = self.ident()?;
            self.sym('{')?;
            let mut fields = Vec::new();
            while self.peek() != Some(&Tok::Sym('}')) {
                if self.peek().is_none() {
                    return self.err("expected '}'");
                }
                let fname = self.ident()?;
                self.sym(':')?;
                let ty = self.ty()?;
                self.sym('=')?;
                let num = match self.next() {
                    Some(Tok::Num(n)) if (1..=536_870_911).contains(&n) => n as u32,
                    _ => {
                        self.i -= 1;
                        return self.err("expected a field number (an integer of 1 or more)");
                    }
                };
                self.sym(';')?;
                fields.push(Field { name: fname, ty, num });
            }
            self.sym('}')?;
            msgs.push(Message { name, fields });
        }
        Ok(msgs)
    }
}

pub fn validate(msgs: &[Message]) -> Result<(), String> {
    let names: HashSet<&str> = msgs.iter().map(|m| m.name.as_str()).collect();
    if names.len() != msgs.len() {
        return Err("two messages have the same name".into());
    }
    for m in msgs {
        let mut nums = HashSet::new();
        let mut fnames = HashSet::new();
        for f in &m.fields {
            if !nums.insert(f.num) {
                return Err(format!("{}: field number {} is used twice", m.name, f.num));
            }
            if !fnames.insert(&f.name) {
                return Err(format!("{}: field name {} is used twice", m.name, f.name));
            }
            fn check(t: &Ty, names: &HashSet<&str>) -> Result<(), String> {
                match t {
                    Ty::Msg(n) if !names.contains(n.as_str()) => Err(format!("undefined message: {n}")),
                    Ty::Opt(x) | Ty::List(x) => check(x, names),
                    _ => Ok(()),
                }
            }
            check(&f.ty, &names).map_err(|e| format!("{}.{}: {e}", m.name, f.name))?;
        }
    }
    Ok(())
}

/// A message that contains itself only through required fields can never be built, so it is an error
fn check_required_cycles(msgs: &[Message]) -> Result<(), String> {
    use std::collections::HashMap;
    let by: HashMap<&str, &Message> = msgs.iter().map(|m| (m.name.as_str(), m)).collect();
    fn required(m: &Message) -> impl Iterator<Item = &str> {
        m.fields.iter().filter_map(|f| if let Ty::Msg(n) = &f.ty { Some(n.as_str()) } else { None })
    }
    for m in msgs {
        let mut stack: Vec<&str> = required(m).collect();
        let mut seen = HashSet::new();
        while let Some(n) = stack.pop() {
            if n == m.name {
                return Err(format!("{}: contains itself through required fields only (use ? or [])", m.name));
            }
            if seen.insert(n) {
                if let Some(x) = by.get(n) {
                    stack.extend(required(x));
                }
            }
        }
    }
    Ok(())
}

/// Parses and validates schema text
pub fn parse(src: &str) -> Result<Vec<Message>, String> {
    let t = lex(src)?;
    let msgs = Parser { t, i: 0 }.file()?;
    validate(&msgs)?;
    check_required_cycles(&msgs)?;
    Ok(msgs)
}
