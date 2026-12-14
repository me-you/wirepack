// Shared building blocks of WirePack: reading and writing bytes, varints, column encodings.
// Same algorithm as the Rust reference implementation: the same input gives the same bytes.
import Foundation

public struct WirePackError: Error, CustomStringConvertible {
    public let message: String
    public init(_ message: String) { self.message = message }
    public var description: String { message }
}

enum Tag {
    // Format revision of WirePack Dynamic (revision 2 added maps, tables whose rows have different keys, and tuple columns; the decoder reads 1 and 2)
    static let VERSION: UInt8 = 2
    static let VERSION_1: UInt8 = 1
    static let VERSION_S: UInt8 = 0x53
    static let VERSION_S2: UInt8 = 0x54

    // value tags
    static let T_NULL: UInt8 = 0x00
    static let T_FALSE: UInt8 = 0x01
    static let T_TRUE: UInt8 = 0x02
    static let T_INT: UInt8 = 0x03
    static let T_F32: UInt8 = 0x04
    static let T_F64: UInt8 = 0x05
    static let T_STR: UInt8 = 0x06
    static let T_STR_REF: UInt8 = 0x07
    static let T_ARR: UInt8 = 0x08
    static let T_OBJ: UInt8 = 0x09
    static let T_TABLE: UInt8 = 0x0A
    static let T_U64: UInt8 = 0x0B
    static let T_COLARR: UInt8 = 0x0C
    static let T_MAP: UInt8 = 0x0D
    static let FIXSTR: UInt8 = 0x20
    static let FIXOBJ: UInt8 = 0x60
    static let FIXARR: UInt8 = 0x70
    static let SMALL_BASE: UInt8 = 0x80
    static let SMALL_MIN: Int64 = -16
    static let SMALL_MAX: Int64 = 111

    // column tags
    static let C_GENERIC: UInt8 = 0
    static let C_NULLABLE: UInt8 = 1
    static let C_ALLNULL: UInt8 = 2
    static let C_BOOL: UInt8 = 3
    static let C_INT: UInt8 = 4
    static let C_F32: UInt8 = 5
    static let C_F64: UInt8 = 6
    static let C_DEC: UInt8 = 7
    static let C_STR_RAW: UInt8 = 8
    static let C_STR_DICT: UInt8 = 9
    static let C_STR_AFFIX: UInt8 = 10
    static let C_STR_ISO: UInt8 = 11
    static let C_TABLE: UInt8 = 12
    static let C_LIST: UInt8 = 13
    static let C_SPARSE: UInt8 = 14
    static let C_TUPLE: UInt8 = 15

    static let I_RAW: UInt8 = 0
    static let I_DELTA: UInt8 = 1
}

// ---------- integer utilities ----------

@inline(__always) func zz(_ x: Int64) -> UInt64 { UInt64(bitPattern: (x &<< 1) ^ (x >> 63)) }
@inline(__always) func unzz(_ x: UInt64) -> Int64 { Int64(bitPattern: x >> 1) ^ -Int64(bitPattern: x & 1) }

@inline(__always) func varintLen(_ x: UInt64) -> Int {
    var v = x
    var n = 1
    while v >= 0x80 {
        v >>= 7
        n += 1
    }
    return n
}

/// Encoding of an integer column (plain / delta) and its byte size (same as ints_plan in Rust)
func intsPlan(_ xs: [Int64]) -> (mode: UInt8, cost: Int) {
    var raw = 0
    var delta = 0
    var prev: Int64 = 0
    for x in xs {
        raw += varintLen(zz(x))
        delta += varintLen(zz(x &- prev))
        prev = x
    }
    return delta < raw ? (Tag.I_DELTA, delta + 1) : (Tag.I_RAW, raw + 1)
}

private let POW10: [Double] = {
    var p = [Double]()
    var v = 1.0
    for _ in 0...18 {
        p.append(v)
        v *= 10
    }
    return p
}()

// ---------- ISO 8601 timestamps ----------

private func daysFromCivil(_ y0: Int64, _ m: Int64, _ d: Int64) -> Int64 {
    let y = m <= 2 ? y0 - 1 : y0
    let era = (y >= 0 ? y : y - 399) / 400
    let yoe = y - era * 400
    let mp = (m + 9) % 12
    let doy = (153 * mp + 2) / 5 + d - 1
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
    return era * 146097 + doe - 719468
}

private func civilFromDays(_ z0: Int64) -> (Int64, Int64, Int64) {
    let z = z0 + 719468
    let era = (z >= 0 ? z : z - 146096) / 146097
    let doe = z - era * 146097
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365
    let y = yoe + era * 400
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
    let mp = (5 * doy + 2) / 153
    let d = doy - (153 * mp + 2) / 5 + 1
    let m = mp < 10 ? mp + 3 : mp - 9
    return (m <= 2 ? y + 1 : y, m, d)
}

private func num(_ b: [UInt8], _ a: Int, _ e: Int) -> Int64 {
    var v: Int64 = 0
    for i in a..<e {
        let c = Int64(b[i]) - 48
        if c < 0 || c > 9 { return -1 }
        v = v * 10 + c
    }
    return v
}

/// "YYYY-MM-DDTHH:MM:SSZ" (0, seconds) / "YYYY-MM-DDTHH:MM:SS.mmmZ" (1, milliseconds), or nil
func parseIso(_ b: [UInt8]) -> (variant: UInt8, value: Int64)? {
    let len = b.count
    let variant: UInt8
    switch len {
    case 20: variant = 0
    case 24: variant = 1
    default: return nil
    }
    if b[4] != 0x2D || b[7] != 0x2D || b[10] != 0x54 || b[13] != 0x3A || b[16] != 0x3A || b[len - 1] != 0x5A { return nil }
    let y = num(b, 0, 4), mo = num(b, 5, 7), d = num(b, 8, 10)
    let h = num(b, 11, 13), mi = num(b, 14, 16), se = num(b, 17, 19)
    if y < 0 || mo < 1 || mo > 12 || d < 1 || d > 31 || h < 0 || h > 23 || mi < 0 || mi > 59 || se < 0 || se > 59 { return nil }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
    let mdays: [Int64] = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
    if d > mdays[Int(mo - 1)] { return nil }
    let secs = daysFromCivil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se
    if variant == 1 {
        if b[19] != 0x2E { return nil }
        let ms = num(b, 20, 23)
        if ms < 0 { return nil }
        return (1, secs * 1000 + ms)
    }
    return (0, secs)
}

private func floorDiv(_ a: Int64, _ b: Int64) -> Int64 {
    let q = a / b
    return (a % b != 0 && ((a < 0) != (b < 0))) ? q - 1 : q
}

func formatIso(_ variant: UInt8, _ v: Int64) -> String {
    let secs = variant == 1 ? floorDiv(v, 1000) : v
    let ms = variant == 1 ? v - secs * 1000 : 0
    let days = floorDiv(secs, 86400)
    let rem = secs - days * 86400
    let (y, m, d) = civilFromDays(days)
    func pad(_ x: Int64, _ w: Int) -> String {
        let s = String(x)
        return s.count >= w ? s : String(repeating: "0", count: w - s.count) + s
    }
    var s = "\(pad(y, 4))-\(pad(m, 2))-\(pad(d, 2))T\(pad(rem / 3600, 2)):\(pad(rem % 3600 / 60, 2)):\(pad(rem % 60, 2))"
    if variant == 1 { s += ".\(pad(ms, 3))" }
    return s + "Z"
}

/// Returns the value of a decimal integer without leading zeros ("0" is allowed)
private func canonicalInt(_ b: [UInt8], _ a: Int, _ e: Int) -> Int64? {
    let len = e - a
    if len <= 0 || len > 18 || (len > 1 && b[a] == 0x30) { return nil }
    let v = num(b, a, e)
    return v < 0 ? nil : v
}

@inline(__always) private func isDigit(_ x: UInt8) -> Bool { x >= 0x30 && x <= 0x39 }

/// UTF-8 to string (invalid UTF-8 is an error; a leading U+FEFF is kept as part of the string)
func decodeUtf8(_ b: [UInt8], _ off: Int, _ end: Int) throws -> String {
    // String(bytes:encoding:) drops a leading byte order mark, so decode without Foundation and check the bytes:
    // invalid UTF-8 is replaced with U+FFFD, which changes the bytes
    let bytes = b[off..<end]
    let s = String(decoding: bytes, as: UTF8.self)
    guard s.utf8.elementsEqual(bytes) else { throw WirePackError("utf8") }
    return s
}

// ---------- writing ----------

public final class Writer {
    var buf: [UInt8] = []

    public init() { buf.reserveCapacity(256) }

    var count: Int { buf.count }

    @inline(__always) func u8(_ x: UInt8) { buf.append(x) }

    /// Unsigned 64-bit varint
    @inline(__always) func varint(_ x: UInt64) {
        var v = x
        while v >= 0x80 {
            buf.append(UInt8(truncatingIfNeeded: v) | 0x80)
            v >>= 7
        }
        buf.append(UInt8(v))
    }

    @inline(__always) func zint(_ x: Int64) { varint(zz(x)) }

    func bytes(_ b: [UInt8]) { buf.append(contentsOf: b) }
    func bytes(_ b: [UInt8], _ off: Int, _ n: Int) { buf.append(contentsOf: b[off..<(off + n)]) }

    func f32(_ f: Float) {
        let x = f.bitPattern
        for i in 0..<4 { buf.append(UInt8(truncatingIfNeeded: x >> (8 * UInt32(i)))) }
    }

    func f64(_ f: Double) {
        let x = f.bitPattern
        for i in 0..<8 { buf.append(UInt8(truncatingIfNeeded: x >> (8 * UInt64(i)))) }
    }

    func bitmap(_ n: Int, _ bit: (Int) -> Bool) {
        var cur: UInt8 = 0
        for i in 0..<n {
            if bit(i) { cur |= 1 << UInt8(i & 7) }
            if i & 7 == 7 {
                buf.append(cur)
                cur = 0
            }
        }
        if n & 7 != 0 { buf.append(cur) }
    }

    /// Length (varint) + what body writes. Most are under 128 bytes, so one byte is reserved and replaced if more is needed
    func withLength(_ body: () throws -> Void) rethrows {
        let start = buf.count
        buf.append(0)
        try body()
        let n = buf.count - start - 1
        if n < 0x80 {
            buf[start] = UInt8(n)
            return
        }
        var lv: [UInt8] = []
        var v = UInt64(n)
        while v >= 0x80 {
            lv.append(UInt8(truncatingIfNeeded: v) | 0x80)
            v >>= 7
        }
        lv.append(UInt8(v))
        buf.replaceSubrange(start..<(start + 1), with: lv)
    }

    public func toBytes() -> [UInt8] { buf }

    // ---------- column encodings (same as Enc in Rust) ----------

    /// Integer column: encoding (plain / delta) + values
    func ints(_ xs: [Int64]) {
        let mode = intsPlan(xs).mode
        u8(mode)
        var prev: Int64 = 0
        for x in xs {
            zint(mode == Tag.I_DELTA ? x &- prev : x)
            prev = x
        }
    }

    /// Decimal column: an integer column if 10^k times the values are integers, f32 if exact, otherwise f64
    func floats(_ fs: [Double]) {
        func exact(_ f: Double, _ k: Int) -> Bool {
            let s = POW10[k]
            let m = (f * s).rounded(.toNearestOrAwayFromZero)
            return abs(m) <= 9.0e15 && (Double(Int64(m)) / s).bitPattern == f.bitPattern
        }
        var kmax = 0
        for f in fs {
            while kmax <= 6 && !exact(f, kmax) { kmax += 1 }
            if kmax > 6 { break }
        }
        if kmax <= 6 {
            for k in kmax...6 where fs.allSatisfy({ exact($0, k) }) {
                let s = POW10[k]
                u8(Tag.C_DEC)
                u8(UInt8(k))
                ints(fs.map { Int64(($0 * s).rounded(.toNearestOrAwayFromZero)) })
                return
            }
        }
        if fs.allSatisfy({ Double(Float($0)) == $0 }) {
            u8(Tag.C_F32)
            for f in fs { f32(Float(f)) }
        } else {
            u8(Tag.C_F64)
            for f in fs { f64(f) }
        }
    }

    /// String column (as UTF-8 bytes). Picks the smallest of: timestamps as integers, prefix/suffix removal, dictionary, plain
    func strColumn(_ bs: [[UInt8]]) {
        let n = bs.count
        // 1) ISO 8601 timestamps
        if let iso0 = parseIso(bs[0]) {
            var xs = [Int64]()
            xs.reserveCapacity(n)
            var ok = true
            for b in bs {
                guard let r = parseIso(b), r.variant == iso0.variant else {
                    ok = false
                    break
                }
                xs.append(r.value)
            }
            if ok {
                u8(Tag.C_STR_ISO)
                u8(iso0.variant)
                ints(xs)
                return
            }
        }
        // 2) plain
        var raw = 0
        for b in bs { raw += varintLen(UInt64(b.count)) + b.count }
        // 3) dictionary
        var dict = [[UInt8]: Int]()
        var order = [[UInt8]]()
        var idx = [Int]()
        idx.reserveCapacity(n)
        for b in bs {
            if let id = dict[b] {
                idx.append(id)
            } else {
                dict[b] = order.count
                idx.append(order.count)
                order.append(b)
            }
        }
        var dictCost = varintLen(UInt64(order.count))
        for b in order { dictCost += varintLen(UInt64(b.count)) + b.count }
        for i in idx { dictCost += varintLen(UInt64(i)) }
        // 4) shared prefix and suffix (also tries a version that does not cut inside a number)
        var best: (lcp: Int, lcs: Int, ints: [Int64]?, cost: Int)? = nil
        if n >= 2 {
            let first = bs[0]
            var lcp = first.count
            var minlen = first.count
            for b in bs.dropFirst() {
                var c = 0
                let lim = min(lcp, b.count)
                while c < lim && b[c] == first[c] { c += 1 }
                lcp = c
                minlen = min(minlen, b.count)
            }
            var lcs = minlen - lcp
            for b in bs.dropFirst() {
                var c = 0
                let lim = min(lcs, b.count)
                while c < lim && b[b.count - 1 - c] == first[first.count - 1 - c] { c += 1 }
                lcs = c
            }
            var tp = lcp
            while tp > 0 && isDigit(first[tp - 1]) { tp -= 1 }
            var ts = lcs
            while ts > 0 && isDigit(first[first.count - ts]) { ts -= 1 }
            var cands = [(lcp, lcs)]
            if tp != lcp || ts != lcs { cands.append((tp, ts)) }
            for (p, q) in cands {
                if p + q == 0 { continue }
                var ints: [Int64]? = []
                for b in bs {
                    guard let v = canonicalInt(b, p, b.count - q) else {
                        ints = nil
                        break
                    }
                    ints!.append(v)
                }
                var cost = varintLen(UInt64(p)) + p + varintLen(UInt64(q)) + q + 1
                if let xs = ints {
                    cost += intsPlan(xs).cost
                } else {
                    for b in bs {
                        let m = b.count - p - q
                        cost += varintLen(UInt64(m)) + m
                    }
                }
                if best == nil || cost < best!.cost { best = (p, q, ints, cost) }
            }
        }
        if let a = best, a.cost < raw, a.cost < dictCost {
            let first = bs[0]
            u8(Tag.C_STR_AFFIX)
            varint(UInt64(a.lcp))
            bytes(first, 0, a.lcp)
            varint(UInt64(a.lcs))
            bytes(first, first.count - a.lcs, a.lcs)
            if let xs = a.ints {
                u8(1)
                ints(xs)
            } else {
                u8(0)
                for b in bs {
                    let m = b.count - a.lcp - a.lcs
                    varint(UInt64(m))
                    bytes(b, a.lcp, m)
                }
            }
        } else if dictCost < raw {
            u8(Tag.C_STR_DICT)
            varint(UInt64(order.count))
            for b in order {
                varint(UInt64(b.count))
                bytes(b)
            }
            for i in idx { varint(UInt64(i)) }
        } else {
            u8(Tag.C_STR_RAW)
            for b in bs {
                varint(UInt64(b.count))
                bytes(b)
            }
        }
    }
}

// ---------- reading ----------

// ---------- decode limits ----------

/// Limits that protect a decoder from hostile input. WirePack can describe many values in very few
/// bytes, so the input size alone cannot bound the work: each decode call has a budget of values it
/// may produce and a maximum nesting depth. Going over either throws a WirePackError.
public struct DecodeLimits: Equatable {
    /// Maximum nesting of arrays, objects, columns and schema messages
    public var maxDepth: Int
    /// Maximum number of values one decode call may produce
    public var maxElements: Int
    /// Maximum total UTF-8 bytes of the strings and keys one decode call may decode from the input. A string
    /// referenced from a dictionary, rebuilt from a prefix and suffix, or a key repeated on every row of a
    /// table counts each time it appears in the result. Strings supplied by defaults for missing schema
    /// fields (including custom `zero` values) and schema field names are not counted: they come from the
    /// application, not from the input
    public var maxBytes: Int
    public init(maxDepth: Int = 128, maxElements: Int = 10_000_000, maxBytes: Int = 64 << 20) {
        self.maxDepth = maxDepth
        self.maxElements = maxElements
        self.maxBytes = maxBytes
    }
    public static let `default` = DecodeLimits()
}

/// State of the decode call running on this thread (readers created for nested schema fields share it)
final class DecodeCtx {
    var active = false
    var depth = 0
    var maxDepth = DecodeLimits.default.maxDepth
    var budget = DecodeLimits.default.maxElements
    var maxElements = DecodeLimits.default.maxElements
    var bytes = DecodeLimits.default.maxBytes
    var maxBytes = DecodeLimits.default.maxBytes

    /// Counts n values against the budget of the running decode call
    @inline(__always) func charge(_ n: Int) throws {
        if !active {
            if n > maxElements { throw WirePackError("too many elements") }
            return
        }
        if n < 0 || n > budget { throw WirePackError("too many elements") }
        budget -= n
    }
    /// Counts n bytes of strings or keys against the byte budget of the running decode call
    @inline(__always) func chargeBytes(_ n: Int) throws {
        if !active {
            if n > maxBytes { throw WirePackError("too many string bytes") }
            return
        }
        if n < 0 || n > bytes { throw WirePackError("too many string bytes") }
        bytes -= n
    }
    /// Starts one level of nesting (end it with leave())
    @inline(__always) func enter() throws {
        if depth >= maxDepth { throw WirePackError("nesting too deep") }
        depth += 1
    }
    @inline(__always) func leave() { depth -= 1 }
}

private let decodeCtxKey = "io.github.me-you.wirepack.decode"

/// The decode state of the current thread (one object per thread, created on first use)
func currentDecodeCtx() -> DecodeCtx {
    let d = Thread.current.threadDictionary
    if let c = d[decodeCtxKey] as? DecodeCtx { return c }
    let c = DecodeCtx()
    d[decodeCtxKey] = c
    return c
}

/// Runs f as one decode call with the given limits (a call already running is joined instead)
func withLimits<T>(_ limits: DecodeLimits?, _ f: () throws -> T) rethrows -> T {
    let c = currentDecodeCtx()
    if c.active { return try f() }
    let l = limits ?? .default
    c.active = true
    c.depth = 0
    c.maxDepth = l.maxDepth
    c.budget = l.maxElements
    c.maxElements = l.maxElements
    c.bytes = l.maxBytes
    c.maxBytes = l.maxBytes
    defer {
        c.active = false
        c.depth = 0
        c.maxDepth = DecodeLimits.default.maxDepth
        c.budget = DecodeLimits.default.maxElements
        c.maxElements = DecodeLimits.default.maxElements
        c.bytes = DecodeLimits.default.maxBytes
        c.maxBytes = DecodeLimits.default.maxBytes
    }
    return try f()
}

public final class Reader {
    let b: [UInt8]
    var p: Int
    let end: Int
    /// Decode limits of the running call (shared by every reader of the thread)
    let ctx: DecodeCtx
    /// Whether a WirePack Schema message of format revision 2 is being read
    var v2 = false

    init(_ b: [UInt8], _ p: Int = 0, _ end: Int? = nil) {
        self.b = b
        self.p = p
        self.end = end ?? b.count
        ctx = currentDecodeCtx()
    }

    @inline(__always) func u8() throws -> UInt8 {
        guard p < end else { throw WirePackError("eof") }
        let x = b[p]
        p += 1
        return x
    }

    func peek() -> Int { p < end ? Int(b[p]) : -1 }

    func varint() throws -> UInt64 {
        var x: UInt64 = 0
        var shift: UInt64 = 0
        while true {
            let c = try u8()
            // The 10th byte holds only bit 63: anything else does not fit in 64 bits
            if shift == 63 && c > 1 { throw WirePackError("varint overflow") }
            x |= UInt64(c & 0x7F) << shift
            if c < 0x80 { return x }
            shift += 7
        }
    }

    /// Reads a length of something that takes at least one byte per unit (a byte string, dictionary entries): it cannot exceed the rest of the input
    func len() throws -> Int {
        let n = try varint()
        if n > UInt64(end - p) { throw WirePackError("length too large") }
        return Int(n)
    }

    /// Reads a number of values (rows, elements). Values can take less than a byte each, so this is checked against the decode budget
    func count() throws -> Int {
        let n = try varint()
        if n > UInt64(Int.max) { throw WirePackError("too many elements") }
        try ctx.charge(Int(n))
        return Int(n)
    }

    /// Each element takes at least one byte, so never allocate more than the remaining bytes
    func cap(_ n: Int) -> Int { min(n, end - p + 1) }


    func skip(_ n: Int) throws -> Int {
        guard n >= 0, n <= end - p else { throw WirePackError("eof") }
        let s = p
        p += n
        return s
    }

    func str(_ n: Int) throws -> String {
        let s = try skip(n)
        return try decodeUtf8(b, s, s + n)
    }

    func f32() throws -> Double {
        let s = try skip(4)
        var x: UInt32 = 0
        for i in 0..<4 { x |= UInt32(b[s + i]) << (8 * UInt32(i)) }
        return Double(Float(bitPattern: x))
    }

    func f64() throws -> Double {
        let s = try skip(8)
        var x: UInt64 = 0
        for i in 0..<8 { x |= UInt64(b[s + i]) << (8 * UInt64(i)) }
        return Double(bitPattern: x)
    }

    func bits(_ n: Int) throws -> [Bool] {
        let s = try skip((n + 7) / 8)
        return (0..<n).map { i in (b[s + (i >> 3)] >> UInt8(i & 7)) & 1 == 1 }
    }

    func ints(_ n: Int) throws -> [Int64] {
        let mode = try u8()
        if n > end - p { throw WirePackError("eof") }
        var out = [Int64]()
        out.reserveCapacity(n)
        var prev: Int64 = 0
        for _ in 0..<n {
            let v = unzz(try varint())
            let x = mode == Tag.I_DELTA ? prev &+ v : v
            out.append(x)
            prev = x
        }
        return out
    }

    /// Decimal column (C_DEC / C_F32 / C_F64). The tag has been read
    func floats(tag t: UInt8, _ n: Int) throws -> [Double] {
        switch t {
        case Tag.C_DEC:
            let k = try u8()
            if k > 18 { throw WirePackError("bad decimal scale") }
            let s = POW10[Int(k)]
            return try ints(n).map { Double($0) / s }
        case Tag.C_F32:
            if cap(n) < n { throw WirePackError("eof") }
            return try (0..<n).map { _ in try f32() }
        case Tag.C_F64:
            if cap(n) < n { throw WirePackError("eof") }
            return try (0..<n).map { _ in try f64() }
        default:
            throw WirePackError("expected float column")
        }
    }

    /// String column (C_STR_*). The tag has been read. Returns nil if the tag does not match
    func strings(tag t: UInt8, _ n: Int) throws -> [String]? {
        switch t {
        case Tag.C_STR_RAW:
            if cap(n) < n { throw WirePackError("eof") }
            return try (0..<n).map { _ in
                let l = try len()
                try ctx.chargeBytes(l)
                return try str(l)
            }
        case Tag.C_STR_DICT:
            let u = try len()
            if cap(u) < u { throw WirePackError("eof") }
            var dictBytes = [Int]()
            let dict = try (0..<u).map { _ -> String in
                let l = try len()
                dictBytes.append(l)
                return try str(l)
            }
            if cap(n) < n { throw WirePackError("eof") }
            return try (0..<n).map { _ in
                let i = try varint()
                guard i < UInt64(u) else { throw WirePackError("bad dict idx") }
                // Every reference becomes its own string in the result
                try ctx.chargeBytes(dictBytes[Int(i)])
                return dict[Int(i)]
            }
        case Tag.C_STR_AFFIX:
            let lp = try len()
            let ps = try skip(lp)
            let ls = try len()
            let ss = try skip(ls)
            let mode = try u8()
            let pre = Array(b[ps..<(ps + lp)])
            let suf = Array(b[ss..<(ss + ls)])
            if mode == 1 {
                return try ints(n).map {
                    let mid = Array(String($0).utf8)
                    // Counted before the string is built
                    try ctx.chargeBytes(lp + mid.count + ls)
                    let all = pre + mid + suf
                    return try decodeUtf8(all, 0, all.count)
                }
            }
            if cap(n) < n { throw WirePackError("eof") }
            return try (0..<n).map { _ in
                let l = try len()
                let s = try skip(l)
                try ctx.chargeBytes(lp + l + ls)
                let all = pre + b[s..<(s + l)] + suf
                return try decodeUtf8(all, 0, all.count)
            }
        case Tag.C_STR_ISO:
            let variant = try u8()
            return try ints(n).map {
                let s = formatIso(variant, $0)
                try ctx.chargeBytes(s.utf8.count)
                return s
            }
        default:
            return nil
        }
    }
}
