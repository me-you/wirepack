// WirePack Dynamic (no schema): WirePackValue <-> WirePack. Produces the same bytes as the Rust implementation.
import Foundation

/// A value with the same shape as JSON. Objects keep their key order
public enum WirePackValue: Equatable {
    case null
    case bool(Bool)
    case int(Int64)
    /// Unsigned integer of 2^63 or more (smaller ones use .int)
    case uint(UInt64)
    case double(Double)
    case string(String)
    case array([WirePackValue])
    case object([(key: String, value: WirePackValue)])

    public static func == (a: WirePackValue, b: WirePackValue) -> Bool {
        switch (a, b) {
        case (.null, .null): return true
        case let (.bool(x), .bool(y)): return x == y
        case let (.int(x), .int(y)): return x == y
        case let (.uint(x), .uint(y)): return x == y
        case let (.double(x), .double(y)): return x == y
        // Strings and keys are compared by their UTF-8 bytes: Swift's == treats "é" and "e\u{301}"
        // as equal, but they are different strings in WirePack (and in JSON)
        case let (.string(x), .string(y)): return x.utf8.elementsEqual(y.utf8)
        case let (.array(x), .array(y)): return x == y
        case let (.object(x), .object(y)):
            return x.count == y.count && zip(x, y).allSatisfy { $0.key.utf8.elementsEqual($1.key.utf8) && $0.value == $1.value }
        default: return false
        }
    }

    /// Value for an object key
    public subscript(key: String) -> WirePackValue? {
        if case let .object(kv) = self { return kv.first(where: { $0.key.utf8.elementsEqual(key.utf8) })?.value }
        return nil
    }

    /// Builds a value from the Any returned by JSONSerialization and similar APIs (NSNumber / NSString / NSArray / NSDictionary / NSNull).
    /// NSDictionary has no key order, so keys are sorted (the same order as the Rust implementation)
    public init(any v: Any?) throws {
        switch v {
        case nil, is NSNull: self = .null
        case let s as String: self = .string(s)
        #if canImport(Darwin)
        case let n as NSNumber:
            // JSONSerialization returns both numbers and booleans as NSNumber, so they are told apart by their contents
            if CFGetTypeID(n) == CFBooleanGetTypeID() { self = .bool(n.boolValue); return }
            if CFNumberIsFloatType(n) { self = .double(n.doubleValue); return }
            if n.int64Value < 0 || n.compare(NSNumber(value: Int64.max)) != .orderedDescending { self = .int(n.int64Value) }
            else { self = .uint(n.uint64Value) }
        #endif
        case let b as Bool: self = .bool(b)
        case let i as Int: self = .int(Int64(i))
        case let i as Int64: self = .int(i)
        case let u as UInt64: self = u > UInt64(Int64.max) ? .uint(u) : .int(Int64(u))
        case let d as Double: self = .double(d)
        case let a as [Any?]: self = .array(try a.map { try WirePackValue(any: $0) })
        case let a as [Any]: self = .array(try a.map { try WirePackValue(any: $0) })
        case let m as [String: Any?]:
            self = .object(try m.keys.sorted(by: { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }).map { (key: $0, value: try WirePackValue(any: m[$0]!)) })
        case let m as [String: Any]:
            self = .object(try m.keys.sorted(by: { Array($0.utf8).lexicographicallyPrecedes(Array($1.utf8)) }).map { (key: $0, value: try WirePackValue(any: m[$0]!)) })
        default:
            throw WirePackError("cannot encode values of type \(type(of: v!))")
        }
    }
}

extension WirePackValue: ExpressibleByNilLiteral, ExpressibleByBooleanLiteral, ExpressibleByIntegerLiteral,
    ExpressibleByFloatLiteral, ExpressibleByStringLiteral, ExpressibleByArrayLiteral, ExpressibleByDictionaryLiteral {
    public init(nilLiteral: ()) { self = .null }
    public init(booleanLiteral v: Bool) { self = .bool(v) }
    public init(integerLiteral v: Int64) { self = .int(v) }
    public init(floatLiteral v: Double) { self = .double(v) }
    public init(stringLiteral v: String) { self = .string(v) }
    public init(arrayLiteral v: WirePackValue...) { self = .array(v) }
    public init(dictionaryLiteral v: (String, WirePackValue)...) { self = .object(v.map { (key: $0.0, value: $0.1) }) }
}

/// Encoding and decoding of WirePack Dynamic (named WirePackDynamic to avoid a type with the same name as the module)
public enum WirePackDynamic {
    /// Encodes a value as WirePack. keyDict is an optional key dictionary shared by both sides
    public static func encode(_ value: WirePackValue, keyDict: [String]? = nil) throws -> [UInt8] {
        let e = DynEnc()
        if let d = keyDict { for (i, k) in d.enumerated() { e.keys[Array(k.utf8)] = UInt64(i) } }
        e.w.u8(Tag.VERSION)
        try e.value(value)
        return e.w.buf
    }

    /// Encodes in **canonical form**: every implementation (Rust, JavaScript, WebAssembly, Kotlin,
    /// Swift, Dart) writes the same bytes for the same JSON value, and so does every call.
    /// Object keys are written in UTF-8 byte order (whatever their order in the value), and a .double
    /// with an integral value of at most 2^53 - 1 in magnitude is written as an integer (-0.0 is 0).
    /// Decoding is the same as for encode.
    public static func encodeCanonical(_ value: WirePackValue, keyDict: [String]? = nil) throws -> [UInt8] {
        try encode(canonical(value), keyDict: keyDict)
    }

    public static func encodeCanonicalData(_ value: WirePackValue, keyDict: [String]? = nil) throws -> Data {
        Data(try encodeCanonical(value, keyDict: keyDict))
    }

    /// The canonical form of a value: keys in UTF-8 byte order, integral decimals (up to 2^53 - 1) as integers
    static func canonical(_ v: WirePackValue) -> WirePackValue {
        switch v {
        case let .double(d):
            if d.isFinite && d.rounded(.towardZero) == d && abs(d) <= 9_007_199_254_740_991 { return .int(Int64(d)) }
            return v
        case let .array(a):
            return .array(a.map(canonical))
        case let .object(m):
            // UTF-8 byte order (String's < follows Unicode collation rules instead)
            let sorted = m.map { (key: $0.key, value: canonical($0.value)) }
                .sorted { $0.key.utf8.lexicographicallyPrecedes($1.key.utf8) }
            return .object(sorted)
        default:
            return v
        }
    }

    /// Decodes WirePack. limits protect against hostile input (default DecodeLimits.default)
    public static func decode(_ bytes: [UInt8], keyDict: [String]? = nil, limits: DecodeLimits? = nil) throws -> WirePackValue {
        try withLimits(limits) { () throws -> WirePackValue in
            let d = DynDec(Reader(bytes))
            if let k = keyDict { d.keys.append(contentsOf: k) }
            let ver = try d.r.u8()
            if ver != Tag.VERSION && ver != Tag.VERSION_1 { throw WirePackError("unknown version") }
            let v = try d.node()
            if d.r.p != bytes.count { throw WirePackError("trailing bytes") }
            return v
        }
    }

    public static func encodeData(_ value: WirePackValue, keyDict: [String]? = nil) throws -> Data {
        Data(try encode(value, keyDict: keyDict))
    }

    public static func decode(_ data: Data, keyDict: [String]? = nil, limits: DecodeLimits? = nil) throws -> WirePackValue {
        try decode([UInt8](data), keyDict: keyDict, limits: limits)
    }
}

// ---------- value kinds ----------

private enum K { case null, bool, int, u64, f64, str, arr, obj }

private func kindOf(_ v: WirePackValue) throws -> K {
    switch v {
    case .null: return .null
    case .bool: return .bool
    case .int: return .int
    case let .uint(u): return u > UInt64(Int64.max) ? .u64 : .int
    case let .double(d):
        if d.isNaN || d.isInfinite { throw WirePackError("NaN and infinity cannot be encoded") }
        return .f64
    case .string: return .str
    case .array: return .arr
    case .object: return .obj
    }
}

private func i64(_ v: WirePackValue) -> Int64 {
    switch v {
    case let .int(i): return i
    case let .uint(u): return Int64(bitPattern: u)
    default: return 0
    }
}

private func f64(_ v: WirePackValue) -> Double { if case let .double(d) = v { return d }; return 0 }
private func arr(_ v: WirePackValue) -> [WirePackValue] { if case let .array(a) = v { return a }; return [] }
private func obj(_ v: WirePackValue) -> [(key: String, value: WirePackValue)] { if case let .object(o) = v { return o }; return [] }

/// Broad kind of a value (number / string / boolean / array)
private func group(_ k: K) -> Int {
    switch k {
    case .int, .f64: return 1
    case .str: return 2
    case .bool: return 3
    case .arr: return 4
    default: return 0
    }
}

private func uniformGroup(_ a: [WirePackValue]) throws -> Bool {
    let g = group(try kindOf(a[0]))
    if g == 0 { return false }
    for x in a where group(try kindOf(x)) != g { return false }
    return true
}

private func tableKeys(_ rows: [WirePackValue]) throws -> [String]? {
    guard let first = rows.first, try kindOf(first) == .obj else { return nil }
    let keys = obj(first).map { $0.key }
    for r in rows.dropFirst() {
        guard try kindOf(r) == .obj else { return nil }
        let m = obj(r)
        if m.count != keys.count { return nil }
        for (j, kv) in m.enumerated() where !kv.key.utf8.elementsEqual(keys[j].utf8) { return nil }
    }
    return keys
}

/// Keys of all rows (in order of first appearance) for a table of objects whose keys differ by row
private func unionKeys(_ rows: [WirePackValue]) throws -> [String]? {
    var seen = Set<[UInt8]>()
    var keys = [String]()
    var total = 0
    for r in rows {
        guard try kindOf(r) == .obj else { return nil }
        let m = obj(r)
        total += m.count
        for kv in m where seen.insert(Array(kv.key.utf8)).inserted { keys.append(kv.key) }
    }
    if keys.isEmpty || total * 2 < rows.count * keys.count { return nil }
    return keys
}

private func isIdent(_ k: String) -> Bool {
    let b = Array(k.utf8)
    guard let c0 = b.first else { return false }
    func alpha(_ c: UInt8) -> Bool { (c >= 0x41 && c <= 0x5A) || (c >= 0x61 && c <= 0x7A) }
    if !(alpha(c0) || c0 == 0x5F) { return false }
    return b.allSatisfy { alpha($0) || ($0 >= 0x30 && $0 <= 0x39) || $0 == 0x5F }
}

/// Whether an object is a map keyed by IDs or names (stored as a column of keys + a column of values)
private func mapLike(_ m: [(key: String, value: WirePackValue)]) throws -> Bool {
    let n = m.count
    if n < 8 { return false }
    if n < 64 && m.allSatisfy({ isIdent($0.key) }) { return false }
    let vals = m.map { $0.value }
    if try kindOf(vals[0]) == .obj { return try tableKeys(vals) != nil || unionKeys(vals) != nil }
    return try uniformGroup(vals)
}

private let EXACT: Int64 = 1 << 53

// ---------- encoding ----------

final class DynEnc {
    let w = Writer()
    // Keyed by UTF-8 bytes, not String: Swift's String equality would merge "é" and "e\u{301}"
    var keys = [[UInt8]: UInt64]()
    var strs = [[UInt8]: UInt64]()

    private func key(_ k: String) {
        let b = Array(k.utf8)
        if let i = keys[b] {
            w.varint(i << 1)
        } else {
            w.varint((UInt64(b.count) << 1) | 1)
            w.bytes(b)
            keys[b] = UInt64(keys.count)
        }
    }

    private func string(_ s: String) {
        let b = Array(s.utf8)
        if let i = strs[b] {
            w.u8(Tag.T_STR_REF)
            w.varint(i)
            return
        }
        if b.count < 32 {
            w.u8(Tag.FIXSTR + UInt8(b.count))
        } else {
            w.u8(Tag.T_STR)
            w.varint(UInt64(b.count))
        }
        w.bytes(b)
        strs[b] = UInt64(strs.count)
    }

    func value(_ v: WirePackValue) throws {
        switch try kindOf(v) {
        case .null: w.u8(Tag.T_NULL)
        case .bool:
            if case let .bool(b) = v { w.u8(b ? Tag.T_TRUE : Tag.T_FALSE) }
        case .int:
            let i = i64(v)
            if i >= Tag.SMALL_MIN && i <= Tag.SMALL_MAX {
                w.u8(Tag.SMALL_BASE + UInt8(i - Tag.SMALL_MIN))
            } else {
                w.u8(Tag.T_INT)
                w.zint(i)
            }
        case .u64:
            w.u8(Tag.T_U64)
            w.varint(UInt64(bitPattern: i64(v)))
        case .f64:
            let f = f64(v)
            if Double(Float(f)) == f {
                w.u8(Tag.T_F32)
                w.f32(Float(f))
            } else {
                w.u8(Tag.T_F64)
                w.f64(f)
            }
        case .str:
            if case let .string(s) = v { string(s) }
        case .arr:
            let a = arr(v)
            if a.count >= 2 {
                if let tk = try tableKeys(a) {
                    w.u8(Tag.T_TABLE)
                    w.varint(UInt64(a.count))
                    try table(a, tk)
                    return
                }
                if let uk = try unionKeys(a) {
                    w.u8(Tag.T_TABLE)
                    w.varint(UInt64(a.count))
                    try sparseTable(a, uk)
                    return
                }
                // Arrays of only numbers, only strings, only booleans or only arrays are stored as one column
                if try uniformGroup(a) {
                    w.u8(Tag.T_COLARR)
                    w.varint(UInt64(a.count))
                    try column(a)
                    return
                }
            }
            if a.count < 16 {
                w.u8(Tag.FIXARR + UInt8(a.count))
            } else {
                w.u8(Tag.T_ARR)
                w.varint(UInt64(a.count))
            }
            for x in a { try value(x) }
        case .obj:
            let m = obj(v)
            if try mapLike(m) {
                w.u8(Tag.T_MAP)
                w.varint(UInt64(m.count))
                w.strColumn(m.map { Array($0.key.utf8) })
                try column(m.map { $0.value })
                return
            }
            if m.count < 16 {
                w.u8(Tag.FIXOBJ + UInt8(m.count))
            } else {
                w.u8(Tag.T_OBJ)
                w.varint(UInt64(m.count))
            }
            for kv in m {
                key(kv.key)
                try value(kv.value)
            }
        }
    }

    private func table(_ rows: [WirePackValue], _ keys: [String]) throws {
        w.varint(UInt64(keys.count))
        var cols = [[WirePackValue]](repeating: [], count: keys.count)
        for r in rows {
            for (j, kv) in obj(r).enumerated() { cols[j].append(kv.value) }
        }
        for (j, k) in keys.enumerated() {
            key(k)
            try column(cols[j])
        }
    }

    /// A table whose rows have different keys. A column for a key present in only some rows is presence bits + the values in those rows
    private func sparseTable(_ rows: [WirePackValue], _ keys: [String]) throws {
        w.varint(UInt64(keys.count))
        var pos = [[UInt8]: Int]()
        for (i, k) in keys.enumerated() { pos[Array(k.utf8)] = i }
        var cols = [[WirePackValue]](repeating: [], count: keys.count)
        var present = [[Bool]](repeating: [Bool](repeating: false, count: rows.count), count: keys.count)
        for (i, r) in rows.enumerated() {
            for kv in obj(r) {
                let j = pos[Array(kv.key.utf8)]!
                cols[j].append(kv.value)
                present[j][i] = true
            }
        }
        for (j, k) in keys.enumerated() {
            key(k)
            if cols[j].count < rows.count {
                w.u8(Tag.C_SPARSE)
                let pr = present[j]
                w.bitmap(rows.count) { pr[$0] }
            }
            try column(cols[j])
        }
    }

    func column(_ vals: [WirePackValue]) throws {
        let n = vals.count
        let kinds = try vals.map { try kindOf($0) }
        let nulls = kinds.filter { $0 == .null }.count
        if nulls == n {
            w.u8(Tag.C_ALLNULL)
            return
        }
        if nulls > 0 {
            w.u8(Tag.C_NULLABLE)
            w.bitmap(n) { kinds[$0] != .null }
            try column(zip(vals, kinds).filter { $0.1 != .null }.map { $0.0 })
            return
        }
        let k0 = kinds[0]
        let same = kinds.allSatisfy { $0 == k0 }
        if same {
            switch k0 {
            case .bool:
                w.u8(Tag.C_BOOL)
                w.bitmap(n) { if case let .bool(b) = vals[$0] { return b }; return false }
                return
            case .int:
                w.u8(Tag.C_INT)
                w.ints(vals.map(i64))
                return
            case .f64:
                w.floats(vals.map(f64))
                return
            case .str:
                w.strColumn(vals.map { if case let .string(s) = $0 { return Array(s.utf8) }; return [] })
                return
            case .obj:
                if let tk = try tableKeys(vals) {
                    w.u8(Tag.C_TABLE)
                    try table(vals, tk)
                    return
                }
                if let uk = try unionKeys(vals) {
                    w.u8(Tag.C_TABLE)
                    try sparseTable(vals, uk)
                    return
                }
            case .arr:
                let arrs = vals.map(arr)
                // Same-length arrays with different types by position (tuples) are stored as one column per position
                let l = arrs[0].count
                if l >= 2 && l <= 64 && arrs.allSatisfy({ $0.count == l }) {
                    let flat = arrs.flatMap { $0 }
                    if try !uniformGroup(flat), try flat.allSatisfy({ try kindOf($0) != .obj }) {
                        w.u8(Tag.C_TUPLE)
                        w.varint(UInt64(l))
                        for j in 0..<l { try column(arrs.map { $0[j] }) }
                        return
                    }
                }
                w.u8(Tag.C_LIST)
                w.ints(arrs.map { Int64($0.count) })
                try column(arrs.flatMap { $0 })
                return
            default:
                break
            }
        }
        // A column of mixed integers and decimals is treated as decimals (same rule as Rust and JS)
        if !same && zip(vals, kinds).allSatisfy({ v, k in
            k == .f64 || (k == .int && i64(v) >= -EXACT && i64(v) <= EXACT)
        }) {
            w.floats(zip(vals, kinds).map { v, k in k == .int ? Double(i64(v)) : f64(v) })
            return
        }
        w.u8(Tag.C_GENERIC)
        for v in vals { try value(v) }
    }
}

// ---------- decoding ----------

final class DynDec {
    let r: Reader
    var keys = [String]()
    var strs = [String]()

    init(_ r: Reader) { self.r = r }

    private func key() throws -> String {
        let k = try r.varint()
        if k & 1 == 1 {
            let n = k >> 1
            if n > UInt64(r.end - r.p) { throw WirePackError("eof") }
            // The bytes are counted by the caller: once in an object, once per row in a table
            let s = try r.str(Int(n))
            keys.append(s)
            return s
        }
        let i = k >> 1
        guard i < UInt64(keys.count) else { throw WirePackError("bad key ref") }
        return keys[Int(i)]
    }

    private func newStr(_ n: Int) throws -> WirePackValue {
        try r.ctx.chargeBytes(n)
        let s = try r.str(n)
        strs.append(s)
        return .string(s)
    }

    private func arr(_ n: Int) throws -> WirePackValue {
        var a = [WirePackValue]()
        a.reserveCapacity(r.cap(n))
        for _ in 0..<n { a.append(try node()) }
        return .array(a)
    }

    private func obj(_ n: Int) throws -> WirePackValue {
        var m = [(key: String, value: WirePackValue)]()
        m.reserveCapacity(r.cap(n))
        var at = [[UInt8]: Int]()
        for _ in 0..<n {
            let k = try key()
            try r.ctx.chargeBytes(k.utf8.count)
            let v = try node()
            // If a key appears twice, the later value wins (as when reading JSON). Same key = same UTF-8 bytes
            let kb = Array(k.utf8)
            if let i = at[kb] { m[i].value = v } else {
                at[kb] = m.count
                m.append((key: k, value: v))
            }
        }
        return .object(m)
    }

    func node() throws -> WirePackValue {
        let t = try r.u8()
        // Only containers nest (scalars cost no depth check)
        let container = (t >= Tag.FIXOBJ && t <= 0x7F) || t == Tag.T_ARR || t == Tag.T_OBJ || t == Tag.T_TABLE || t == Tag.T_COLARR || t == Tag.T_MAP
        if !container { return try nodeBody(t) }
        try r.ctx.enter()
        defer { r.ctx.leave() }
        return try nodeBody(t)
    }

    private func nodeBody(_ t: UInt8) throws -> WirePackValue {
        switch t {
        case Tag.T_NULL: return .null
        case Tag.T_FALSE: return .bool(false)
        case Tag.T_TRUE: return .bool(true)
        case Tag.T_INT: return .int(unzz(try r.varint()))
        case Tag.T_U64:
            let u = try r.varint()
            return u > UInt64(Int64.max) ? .uint(u) : .int(Int64(u))
        case Tag.T_F32: return .double(try r.f32())
        case Tag.T_F64: return .double(try r.f64())
        case Tag.T_STR: return try newStr(try r.len())
        case Tag.T_STR_REF:
            let i = try r.varint()
            guard i < UInt64(strs.count) else { throw WirePackError("bad str ref") }
            try r.ctx.chargeBytes(strs[Int(i)].utf8.count)
            return .string(strs[Int(i)])
        case Tag.T_ARR: return try arr(try r.count())
        case Tag.T_OBJ: return try obj(try r.count())
        case Tag.T_TABLE: return .array(try table(try r.count()))
        case Tag.T_COLARR: return .array(try column(try r.count()))
        case Tag.T_MAP:
            let n = try r.count()
            guard let ks = try r.strings(tag: try r.u8(), n) else { throw WirePackError("map keys must be strings") }
            let vs = try column(n)
            var m = [(key: String, value: WirePackValue)]()
            var at = [[UInt8]: Int]()
            for i in 0..<n {
                let kb = Array(ks[i].utf8)
                if let j = at[kb] { m[j].value = vs[i] } else {
                    at[kb] = m.count
                    m.append((key: ks[i], value: vs[i]))
                }
            }
            return .object(m)
        case Tag.FIXSTR...0x3F: return try newStr(Int(t - Tag.FIXSTR))
        case Tag.FIXOBJ...0x6F:
            try r.ctx.charge(Int(t - Tag.FIXOBJ))
            return try obj(Int(t - Tag.FIXOBJ))
        case Tag.FIXARR...0x7F:
            try r.ctx.charge(Int(t - Tag.FIXARR))
            return try arr(Int(t - Tag.FIXARR))
        case Tag.SMALL_BASE...0xFF: return .int(Int64(t - Tag.SMALL_BASE) + Tag.SMALL_MIN)
        default: throw WirePackError("bad tag \(t)")
        }
    }

    private func table(_ n: Int) throws -> [WirePackValue] {
        let ncols = try r.len()
        var ks = [String]()
        var cols = [[WirePackValue?]]()  // nil = this row does not have the key
        for _ in 0..<ncols {
            let k0 = try key()
            ks.append(k0)
            // The key is repeated on every row that has it
            func chargeKey(_ rows: Int) throws {
                let (total, over) = k0.utf8.count.multipliedReportingOverflow(by: rows)
                try r.ctx.chargeBytes(over ? Int.max : total)
            }
            if r.peek() == Int(Tag.C_SPARSE) {
                r.p += 1
                let present = try r.bits(n)
                let cnt = present.filter { $0 }.count
                try chargeKey(cnt)
                let inner = try column(cnt)
                var k = 0
                cols.append(present.map { (p: Bool) -> WirePackValue? in
                    if !p { return nil }
                    k += 1
                    return inner[k - 1]
                })
            } else {
                try chargeKey(n)
                cols.append(try column(n).map { $0 })
            }
        }
        return (0..<n).map { (i: Int) -> WirePackValue in
            var m = [(key: String, value: WirePackValue)]()
            m.reserveCapacity(ncols)
            for j in 0..<ncols {
                if let v = cols[j][i] { m.append((key: ks[j], value: v)) }
            }
            return .object(m)
        }
    }

    func column(_ n: Int) throws -> [WirePackValue] {
        try r.ctx.charge(n)
        let t = try r.u8()
        // Only columns that contain other columns or values nest
        let container = t == Tag.C_GENERIC || t == Tag.C_NULLABLE || t == Tag.C_TABLE || t == Tag.C_LIST || t == Tag.C_TUPLE
        if !container { return try columnBody(t, n) }
        try r.ctx.enter()
        defer { r.ctx.leave() }
        return try columnBody(t, n)
    }

    private func columnBody(_ t: UInt8, _ n: Int) throws -> [WirePackValue] {
        switch t {
        case Tag.C_ALLNULL: return [WirePackValue](repeating: .null, count: n)
        case Tag.C_NULLABLE:
            let present = try r.bits(n)
            let inner = try column(present.filter { $0 }.count)
            var k = 0
            return present.map { (p: Bool) -> WirePackValue in
                if !p { return .null }
                k += 1
                return inner[k - 1]
            }
        case Tag.C_BOOL: return try r.bits(n).map { .bool($0) }
        case Tag.C_INT: return try r.ints(n).map { .int($0) }
        case Tag.C_DEC, Tag.C_F32, Tag.C_F64: return try r.floats(tag: t, n).map { .double($0) }
        case Tag.C_TUPLE:
            let l = try r.len()
            if l > 64 { throw WirePackError("tuple too long") }
            let cols = try (0..<l).map { _ in try column(n) }
            return (0..<n).map { i in .array((0..<l).map { cols[$0][i] }) }
        case Tag.C_TABLE: return try table(n)
        case Tag.C_LIST:
            let lens = try r.ints(n)
            var total = 0
            for l in lens {
                if l < 0 { throw WirePackError("negative list length") }
                let (sum, over) = total.addingReportingOverflow(Int(l))
                if over { throw WirePackError("too many elements") }
                total = sum
            }
            let inner = try column(total)
            var off = 0
            return lens.map { (l: Int64) -> WirePackValue in
                let s = Array(inner[off..<(off + Int(l))])
                off += Int(l)
                return .array(s)
            }
        case Tag.C_GENERIC:
            var v = [WirePackValue]()
            v.reserveCapacity(r.cap(n))
            for _ in 0..<n { v.append(try node()) }
            return v
        default:
            guard let ss = try r.strings(tag: t, n) else { throw WirePackError("bad column tag \(t)") }
            return ss.map { .string($0) }
        }
    }
}
