// WirePack Stream: WirePack Dynamic values sent one after another, for streaming responses such as
// AI chat completions or server-sent events. Each frame decodes as soon as it arrives. Keys and strings
// sent in earlier frames are remembered by both sides and referenced by number in later frames.
// Produces the same bytes as the Rust implementation (SPEC.md §6).
import Foundation

public enum WirePackStream {
    /// The media type for WirePack streams (Content-Type / Accept)
    public static let mediaType = "application/vnd.wirepack-stream"
    /// First byte of a stream ("W")
    public static let magic: UInt8 = 0x57
    /// Number of keys and strings carried over from one frame to the next (each table)
    public static let carryLimit = 1024
    /// Largest frame accepted by the decoder (64 MiB)
    public static let maxFrame = 64 << 20
}

private func varintBytes(_ x0: Int) -> [UInt8] {
    var x = UInt64(x0)
    var out = [UInt8]()
    while x >= 0x80 {
        out.append(UInt8(x & 0x7F) | 0x80)
        x >>= 7
    }
    out.append(UInt8(x))
    return out
}

/// Encodes values as the frames of a WirePack stream. Send the returned bytes in order.
public final class StreamEncoder {
    private let e = DynEnc()
    private var started = false
    private let keyLimit: Int

    public init(keyDict: [String]? = nil) {
        if let d = keyDict { for (i, k) in d.enumerated() { e.keys[Array(k.utf8)] = UInt64(i) } }
        keyLimit = max(WirePackStream.carryLimit, keyDict?.count ?? 0)
    }

    /// Encodes a value as the next frame (the first frame also carries the stream header)
    public func encode(_ value: WirePackValue) throws -> [UInt8] {
        e.w.buf.removeAll(keepingCapacity: true)
        try e.value(value)
        // Carry over only the first entries of each table
        let kl = UInt64(keyLimit), sl = UInt64(WirePackStream.carryLimit)
        if e.keys.count > keyLimit { e.keys = e.keys.filter { $0.value < kl } }
        if e.strs.count > WirePackStream.carryLimit { e.strs = e.strs.filter { $0.value < sl } }
        var out = started ? [UInt8]() : [WirePackStream.magic, Tag.VERSION]
        started = true
        out += varintBytes(e.w.buf.count)
        out += e.w.buf
        return out
    }

    /// The end-of-stream marker (with the header if no frame was written)
    public func end() -> [UInt8] {
        let out: [UInt8] = started ? [0] : [WirePackStream.magic, Tag.VERSION, 0]
        started = true
        return out
    }
}

/// Decodes a WirePack stream. Push bytes as they arrive, then call next() until it returns nil.
public final class StreamDecoder {
    private var buf = [UInt8]()
    private var pos = 0
    private var keys: [String]
    private var strs = [String]()
    private let keyLimit: Int
    private var header = false
    private let limits: DecodeLimits?

    /// Whether the end-of-stream marker has been read
    public private(set) var ended = false

    /// Bytes received but not decoded yet (an incomplete frame)
    public var pending: Int { buf.count - pos }

    public init(keyDict: [String]? = nil, limits: DecodeLimits? = nil) {
        self.limits = limits
        keys = keyDict ?? []
        keyLimit = max(WirePackStream.carryLimit, keys.count)
    }

    /// Adds received bytes (pieces of any size)
    public func push(_ bytes: [UInt8]) {
        compact()
        buf += bytes
    }

    private func compact() {
        if pos > 0 && pos * 2 >= buf.count {
            buf.removeFirst(pos)
            pos = 0
        }
    }

    public func push(_ data: Data) { push([UInt8](data)) }

    /// The next complete frame, or nil if more bytes are needed or the stream has ended
    /// (a frame holding null decodes to WirePackValue.null, not nil)
    public func next() throws -> WirePackValue? {
        if ended { return nil }
        if !header {
            if buf.count - pos < 2 { return nil }
            if buf[pos] != WirePackStream.magic { throw WirePackError("not a WirePack stream") }
            if buf[pos + 1] != Tag.VERSION { throw WirePackError("unsupported WirePack stream revision \(buf[pos + 1])") }
            pos += 2
            header = true
        }
        var len: UInt64 = 0
        var shift: UInt64 = 0
        var i = pos
        while true {
            if i >= buf.count { return nil }
            let c = buf[i]
            i += 1
            if shift >= 35 { throw WirePackError("frame length overflow") }
            len |= UInt64(c & 0x7F) << shift
            shift += 7
            if c < 0x80 { break }
        }
        if len == 0 {
            pos = i
            ended = true
            return nil
        }
        if len > UInt64(WirePackStream.maxFrame) { throw WirePackError("frame too large") }
        let n = Int(len)
        if buf.count - i < n { return nil }
        let d = DynDec(Reader(buf, i, i + n))
        d.keys.append(contentsOf: keys)
        d.strs.append(contentsOf: strs)
        let k0 = keys.count, s0 = strs.count
        let v = try withLimits(limits) { () throws -> WirePackValue in
            let x = try d.node()
            if d.r.p != i + n { throw WirePackError("trailing bytes in frame") }
            return x
        }
        if d.keys.count > k0 { keys.append(contentsOf: d.keys[k0..<max(k0, min(d.keys.count, keyLimit))]) }
        if d.strs.count > s0 { strs.append(contentsOf: d.strs[s0..<max(s0, min(d.strs.count, WirePackStream.carryLimit))]) }
        pos = i + n
        return v
    }
}

@available(iOS 15.0, macOS 12.0, *)
extension StreamDecoder {
    /// Reads a WirePack stream from URLSession.bytes(for:) and calls onValue as each frame arrives
    public func read(_ bytes: URLSession.AsyncBytes, onValue: (WirePackValue) throws -> Void) async throws {
        for try await b in bytes {
            compact()
            buf.append(b)
            // next() returns nil cheaply until a whole frame has arrived
            while let v = try next() { try onValue(v) }
            if ended { return }
        }
        if !ended && pending > 0 { throw WirePackError("the stream ends inside a frame") }
    }
}
