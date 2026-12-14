//! WebAssembly build of WirePack (used by the npm package `wirepack` through `wirepack/wasm`).
//!
//! Data is exchanged with JavaScript as "bytes in WASM memory + length" (a minimal setup without wasm-bindgen).
//! Results go to an internal buffer, read with `wp_out_ptr` / `wp_out_len`. A return value of 0 means success, 1 failure (the result is the error message).

use std::cell::RefCell;
use wirepack::Encoder;
use wirepack::schema_dyn::Schema;

thread_local! {
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    // WirePack Schema uses one encoder per message type (so the remembered column encodings do not mix)
    static S_ENC: RefCell<std::collections::HashMap<(i32, String), Encoder>> = RefCell::new(Default::default());
    static SCHEMAS: RefCell<Vec<Schema>> = const { RefCell::new(Vec::new()) };
}

fn set_out(r: Result<Vec<u8>, String>) -> i32 {
    let (v, code) = match r {
        Ok(v) => (v, 0),
        Err(e) => (e.into_bytes(), 1),
    };
    OUT.with(|o| *o.borrow_mut() = v);
    code
}

unsafe fn input<'a>(p: *const u8, len: usize) -> &'a [u8] {
    if len == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, len) } }
}

#[unsafe(no_mangle)]
pub extern "C" fn wp_alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// Pass the pointer returned by `wp_alloc(len)` with the same `len`
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_free(p: *mut u8, len: usize) {
    drop(unsafe { Vec::from_raw_parts(p, 0, len) });
}

#[unsafe(no_mangle)]
pub extern "C" fn wp_out_ptr() -> *const u8 {
    OUT.with(|o| o.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn wp_out_len() -> usize {
    OUT.with(|o| o.borrow().len())
}

/// JSON text -> WirePack Dynamic
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_encode_json(p: *const u8, len: usize) -> i32 {
    let json = unsafe { input(p, len) };
    set_out(
        serde_json::from_slice::<serde_json::Value>(json)
            .map_err(|e| format!("invalid JSON: {e}"))
            // Dynamic messages vary in shape, so remembered encodings are not used
            .map(|v| wirepack::encode(&v)),
    )
}

/// JSON text -> WirePack Dynamic in canonical form (the same bytes in every implementation)
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_encode_json_canonical(p: *const u8, len: usize) -> i32 {
    let json = unsafe { input(p, len) };
    set_out(
        serde_json::from_slice::<serde_json::Value>(json)
            .map_err(|e| format!("invalid JSON: {e}"))
            .map(|v| wirepack::encode_canonical(&v)),
    )
}

/// WirePack Dynamic -> JSON text
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_decode_json(p: *const u8, len: usize) -> i32 {
    let b = unsafe { input(p, len) };
    set_out(
        wirepack::decode(b).map_err(|e| e.to_string()).and_then(|v| serde_json::to_vec(&v).map_err(|e| e.to_string())),
    )
}

/// Loads a schema (.wpsc text) and returns a handle (0 or more), or -1 on failure (the error is in the output buffer)
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_schema_load(p: *const u8, len: usize) -> i32 {
    let src = match std::str::from_utf8(unsafe { input(p, len) }) {
        Ok(s) => s,
        Err(_) => {
            set_out(Err("the schema is not valid UTF-8".into()));
            return -1;
        }
    };
    match Schema::parse(src) {
        Ok(s) => SCHEMAS.with(|v| {
            let mut v = v.borrow_mut();
            v.push(s);
            (v.len() - 1) as i32
        }),
        Err(e) => {
            set_out(Err(e));
            -1
        }
    }
}

fn with_schema(h: i32, f: impl FnOnce(&Schema) -> Result<Vec<u8>, String>) -> i32 {
    set_out(SCHEMAS.with(|v| match v.borrow().get(h as usize) {
        Some(s) => f(s),
        None => Err("unknown schema handle".into()),
    }))
}

/// JSON text -> WirePack Schema. The input is "message name (`name_len` bytes) + JSON"
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_s_encode_json(h: i32, name_len: usize, p: *const u8, len: usize) -> i32 {
    let all = unsafe { input(p, len) };
    if name_len > all.len() {
        return set_out(Err("bad name length".into()));
    }
    let (name, json) = all.split_at(name_len);
    let name = String::from_utf8_lossy(name).into_owned();
    with_schema(h, |s| {
        let v: serde_json::Value = serde_json::from_slice(json).map_err(|e| format!("invalid JSON: {e}"))?;
        S_ENC
            .with(|m| {
                let mut m = m.borrow_mut();
                let e = m.entry((h, name.clone())).or_default();
                s.encode_reuse(e, &name, &v)
            })
            .map_err(|e| e.to_string())
    })
}

/// WirePack Schema -> JSON text. The input is "message name (`name_len` bytes) + data"
///
/// # Safety
/// `p..p+len` must be valid memory
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wp_s_decode_json(h: i32, name_len: usize, p: *const u8, len: usize) -> i32 {
    let all = unsafe { input(p, len) };
    if name_len > all.len() {
        return set_out(Err("bad name length".into()));
    }
    let (name, b) = all.split_at(name_len);
    let name = String::from_utf8_lossy(name).into_owned();
    with_schema(h, |s| {
        let v = s.decode(&name, b).map_err(|e| e.to_string())?;
        serde_json::to_vec(&v).map_err(|e| e.to_string())
    })
}
