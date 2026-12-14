//! Prints the size of an AI chat stream as JSON (server-sent events) and as a WirePack stream.
use serde_json::json;
use wirepack::stream::StreamEncoder;

fn main() {
    let text =
        "WirePack streams remember the keys and strings of earlier chunks, so each later chunk is mostly its text. ";
    let mut chunks = vec![
        json!({"type": "message_start", "message": {"id": "msg_01XFDUDYJgAACzvnptvVoYEL", "type": "message", "role": "assistant", "model": "example-model"}}),
    ];
    chunks.push(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
    for word in text.split_inclusive(' ') {
        chunks.push(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": word}}));
    }
    chunks.push(json!({"type": "content_block_stop", "index": 0}));
    chunks.push(json!({"type": "message_stop"}));

    let sse: usize = chunks.iter().map(|c| format!("data: {}\n\n", c).len()).sum();
    let mut enc = StreamEncoder::new();
    let mut wp: usize = chunks.iter().map(|c| enc.encode(c).len()).sum();
    wp += enc.end().len();
    let delta_json = serde_json::to_vec(&chunks[5]).unwrap().len();
    let mut enc2 = StreamEncoder::new();
    for c in &chunks[..5] {
        enc2.encode(c);
    }
    let delta_wp = enc2.encode(&chunks[5]).len();
    println!("chunks: {}", chunks.len());
    println!("JSON (SSE): {sse} B");
    println!("WirePack stream: {wp} B ({:.1}%)", wp as f64 / sse as f64 * 100.0);
    println!("one text delta: JSON {delta_json} B, WirePack {delta_wp} B ({:?})", chunks[5]["delta"]["text"]);
}
