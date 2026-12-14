// Interoperability test of the Swift implementation: checks that the bytes match the Rust output prepared by tools/prepare_interop_tests.py.
//
//   python3 tools/prepare_interop_tests.py /tmp/wirepack_cases   # cases and generated code (needs the Rust build)
//   cd wirepack-swift && WIREPACK_CASES=/tmp/wirepack_cases swift test
import WirePack
import Foundation
import XCTest

/// Small JSON parser for the test (keeps the key order; integers are Int64, large positive integers UInt64, decimals Double)
struct MiniJSON {
    let s: [UInt8]
    var i = 0

    init(_ text: String) { s = Array(text.utf8) }

    mutating func parse() throws -> WirePackValue {
        let v = try value()
        ws()
        guard i == s.count else { throw WirePackError("trailing") }
        return v
    }

    mutating func ws() { while i < s.count && (s[i] == 0x20 || s[i] == 0x0A || s[i] == 0x0D || s[i] == 0x09) { i += 1 } }

    mutating func value() throws -> WirePackValue {
        ws()
        switch s[i] {
        case UInt8(ascii: "{"):
            i += 1
            var m = [(key: String, value: WirePackValue)]()
            ws()
            if s[i] == UInt8(ascii: "}") { i += 1; return .object(m) }
            while true {
                ws()
                let k = try str()
                ws()
                i += 1 // :
                m.append((k, try value()))
                ws()
                if s[i] == UInt8(ascii: ",") { i += 1; continue }
                i += 1
                return .object(m)
            }
            fatalError("unreachable")
        case UInt8(ascii: "["):
            i += 1
            var a = [WirePackValue]()
            ws()
            if s[i] == UInt8(ascii: "]") { i += 1; return .array(a) }
            while true {
                a.append(try value())
                ws()
                if s[i] == UInt8(ascii: ",") { i += 1; continue }
                i += 1
                return .array(a)
            }
            fatalError("unreachable")
        case UInt8(ascii: "\""): return .string(try str())
        case UInt8(ascii: "t"): i += 4; return .bool(true)
        case UInt8(ascii: "f"): i += 5; return .bool(false)
        case UInt8(ascii: "n"): i += 4; return .null
        default:
            let st = i
            var flt = false
            while i < s.count, let c = Optional(s[i]), (c >= 0x30 && c <= 0x39) || c == 0x2B || c == 0x2D || c == 0x2E || c == 0x45 || c == 0x65 {
                if c == 0x2E || c == 0x45 || c == 0x65 { flt = true }
                i += 1
            }
            let t = String(decoding: s[st..<i], as: UTF8.self)
            if flt { return .double(Double(t)!) }
            if let v = Int64(t) { return .int(v) }
            return .uint(UInt64(t)!)
        }
    }

    mutating func str() throws -> String {
        i += 1
        var out = [UInt8]()
        while s[i] != UInt8(ascii: "\"") {
            if s[i] != UInt8(ascii: "\\") {
                out.append(s[i])
                i += 1
                continue
            }
            i += 1
            let e = s[i]
            i += 1
            switch e {
            case UInt8(ascii: "n"): out.append(0x0A)
            case UInt8(ascii: "t"): out.append(0x09)
            case UInt8(ascii: "r"): out.append(0x0D)
            case UInt8(ascii: "b"): out.append(0x08)
            case UInt8(ascii: "f"): out.append(0x0C)
            case UInt8(ascii: "u"):
                var cu = UInt32(String(decoding: s[i..<(i + 4)], as: UTF8.self), radix: 16)!
                i += 4
                if cu >= 0xD800 && cu < 0xDC00 && s[i] == UInt8(ascii: "\\") && s[i + 1] == UInt8(ascii: "u") {
                    let lo = UInt32(String(decoding: s[(i + 2)..<(i + 6)], as: UTF8.self), radix: 16)!
                    cu = 0x10000 + ((cu - 0xD800) << 10) + (lo - 0xDC00)
                    i += 6
                }
                out.append(contentsOf: Array(String(Character(Unicode.Scalar(cu) ?? "\u{FFFD}")).utf8))
            default: out.append(e)
            }
        }
        i += 1
        return String(decoding: out, as: UTF8.self)
    }
}

/// For comparison: sorted keys, integers and decimals compared by value (columns mixing integers and decimals come back as decimals)
func same(_ a: WirePackValue, _ b: WirePackValue) -> Bool {
    switch (a, b) {
    case let (.object(x), .object(y)):
        // Keys by UTF-8 bytes: String's < and == treat "é" and "e\u{301}" as the same key
        let byBytes = { (p: (key: String, value: WirePackValue), q: (key: String, value: WirePackValue)) in
            p.key.utf8.lexicographicallyPrecedes(q.key.utf8)
        }
        let xs = x.sorted(by: byBytes), ys = y.sorted(by: byBytes)
        return xs.count == ys.count && zip(xs, ys).allSatisfy { $0.key.utf8.elementsEqual($1.key.utf8) && same($0.value, $1.value) }
    case let (.array(x), .array(y)): return x.count == y.count && zip(x, y).allSatisfy { same($0, $1) }
    case let (.int(i), .double(d)), let (.double(d), .int(i)): return Double(i) == d
    default: return a == b
    }
}

/// The same value with the keys of every object in reverse order
func reversedKeys(_ v: WirePackValue) -> WirePackValue {
    switch v {
    case let .object(m): return .object(m.reversed().map { (key: $0.key, value: reversedKeys($0.value)) })
    case let .array(a): return .array(a.map(reversedKeys))
    default: return v
    }
}

final class InteropTests: XCTestCase {
    func testMatchesRust() throws {
        guard let dir = ProcessInfo.processInfo.environment["WIREPACK_CASES"] else {
            throw XCTSkip("WIREPACK_CASES is not set (run tools/prepare_interop_tests.py)")
        }
        let fm = FileManager.default
        let names = try fm.contentsOfDirectory(atPath: dir).filter { $0.hasSuffix(".json") }.map { String($0.dropLast(5)) }.sorted()
        XCTAssertFalse(names.isEmpty)
        func read(_ n: String) -> [UInt8] { [UInt8](fm.contents(atPath: "\(dir)/\(n)")!) }
        var typedCount = 0
        for name in names {
            var p = MiniJSON(String(decoding: read("\(name).json"), as: UTF8.self))
            let json = try p.parse()
            // Dynamic
            let rustDyn = read("\(name).dyn")
            let mine: [UInt8] = try WirePackDynamic.encode(json)
            XCTAssertEqual(mine, rustDyn, "dynamic encode: \(name)")
            let back = try WirePackDynamic.decode(rustDyn)
            XCTAssertTrue(same(back, json), "dynamic decode: \(name)")
            // Canonical form: the same bytes as Rust whatever the key order of the input
            if fm.fileExists(atPath: "\(dir)/\(name).canon") {
                let rustC = read("\(name).canon")
                XCTAssertEqual(try WirePackDynamic.encodeCanonical(json), rustC, "canonical: \(name)")
                XCTAssertEqual(try WirePackDynamic.encodeCanonical(reversedKeys(json)), rustC, "canonical, other key order: \(name)")
            }
            // Schema (run-time schema and generated structs)
            if fm.fileExists(atPath: "\(dir)/\(name).schema") {
                let lines = String(decoding: read("\(name).schema"), as: UTF8.self).split(separator: "\n").map(String.init)
                let schema = try WirePackSchema(String(decoding: [UInt8](fm.contents(atPath: lines[0])!), as: UTF8.self))
                let rustS = read("\(name).s")
                XCTAssertEqual(try schema.encode(lines[1], json), rustS, "schema encode: \(name)")
                XCTAssertEqual(try schema.encode(lines[1], try schema.decode(lines[1], rustS)), rustS, "schema roundtrip: \(name)")
                let key = URL(fileURLWithPath: lines[0]).deletingPathExtension().lastPathComponent
                let ns = URL(fileURLWithPath: lines[0]).deletingLastPathComponent().lastPathComponent
                if let rt = typedRoundTrips["\(ns)_\(key)"] {
                    XCTAssertEqual(try rt(rustS), rustS, "typed roundtrip: \(name)")
                    typedCount += 1
                }
            }
        }
        XCTAssertGreaterThan(typedCount, 0)
    }

    func testCorruptDataThrows() throws {
        guard let dir = ProcessInfo.processInfo.environment["WIREPACK_CASES"] else { throw XCTSkip("WIREPACK_CASES is not set") }
        let fm = FileManager.default
        var rng = SystemRandomNumberGenerator()
        for f in try fm.contentsOfDirectory(atPath: dir).filter({ $0.hasSuffix(".dyn") }).prefix(10) {
            let b = [UInt8](fm.contents(atPath: "\(dir)/\(f)")!)
            for _ in 0..<200 {
                var c = b
                if c.count > 1 { c[Int.random(in: 1..<c.count, using: &rng)] = UInt8.random(in: 0...255, using: &rng) }
                if Bool.random(using: &rng) { c = Array(c.prefix(Int.random(in: 1...c.count, using: &rng))) }
                // Never crashes: the result is either a value or a WirePackError
                _ = try? WirePackDynamic.decode(c)
            }
        }
    }

    func testStreamMatchesRust() throws {
        guard let dir = ProcessInfo.processInfo.environment["WIREPACK_CASES"] else { throw XCTSkip("WIREPACK_CASES is not set") }
        let fm = FileManager.default
        guard let text = fm.contents(atPath: "\(dir)/stream_chat.jsonl") else { throw XCTSkip("no stream case") }
        let frames = try String(decoding: text, as: UTF8.self).split(separator: "\n").map { line -> WirePackValue in
            var p = MiniJSON(String(line))
            return try p.parse()
        }
        let enc = StreamEncoder()
        var mine = [UInt8]()
        for f in frames { mine += try enc.encode(f) }
        mine += enc.end()
        let rust = [UInt8](fm.contents(atPath: "\(dir)/stream_chat.wpk")!)
        XCTAssertEqual(mine, rust, "stream encode")
        for step in [1, 7, 4096] {
            let dec = StreamDecoder()
            var got = [WirePackValue]()
            var i = 0
            while i < rust.count {
                dec.push(Array(rust[i..<min(i + step, rust.count)]))
                i += step
                while let v = try dec.next() { got.append(v) }
            }
            XCTAssertTrue(dec.ended)
            XCTAssertEqual(got.count, frames.count)
            for (a, b) in zip(got, frames) { XCTAssertTrue(same(a, b)) }
        }
    }

    /// Decoder test vectors shared by every implementation (wirepack/tests/data/vectors.json)
    func testDecoderVectors() throws {
        guard let dir = ProcessInfo.processInfo.environment["WIREPACK_CASES"] else { throw XCTSkip("WIREPACK_CASES is not set") }
        guard let text = FileManager.default.contents(atPath: "\(dir)/vectors/vectors.json") else { throw XCTSkip("no vectors") }
        var p = MiniJSON(String(decoding: text, as: UTF8.self))
        guard case let .object(top) = try p.parse() else { return XCTFail("vectors.json") }
        func field(_ o: [(key: String, value: WirePackValue)], _ k: String) -> WirePackValue? { o.first { $0.key == k }?.value }
        func str(_ v: WirePackValue?) -> String? { if case let .string(s)? = v { return s } else { return nil } }
        func hex(_ h: String) -> [UInt8] {
            let c = Array(h.utf8)
            return stride(from: 0, to: c.count, by: 2).map { UInt8(String(decoding: c[$0..<$0 + 2], as: UTF8.self), radix: 16)! }
        }
        func input(_ v: [(key: String, value: WirePackValue)]) -> [UInt8] {
            var b = hex(str(field(v, "hex"))!)
            if case let .object(r)? = field(v, "repeat"), case let .int(n)? = field(r, "count") {
                let unit = hex(str(field(r, "hex"))!)
                for _ in 0..<n { b += unit }
            }
            if let s = str(field(v, "suffix")) { b += hex(s) }
            return b
        }
        guard case let .array(accept)? = field(top, "accept"), case let .array(reject)? = field(top, "reject") else {
            return XCTFail("vectors.json")
        }
        for case let .object(v) in accept {
            let name = str(field(v, "name")) ?? "?"
            do {
                let got = try WirePackDynamic.decode(input(v))
                if let want = field(v, "json") { XCTAssertTrue(same(got, want), "vector \(name)") }
                if let want = str(field(v, "int")) {
                    switch got {
                    case let .int(i): XCTAssertEqual(String(i), want, "vector \(name)")
                    case let .uint(u): XCTAssertEqual(String(u), want, "vector \(name)")
                    default: XCTFail("vector \(name): not an integer")
                    }
                }
            } catch {
                XCTFail("vector \(name): \(error)")
            }
        }
        for case let .object(v) in reject {
            let name = str(field(v, "name")) ?? "?"
            XCTAssertThrowsError(try WirePackDynamic.decode(input(v)), "vector \(name)") { e in
                XCTAssertTrue(e is WirePackError, "vector \(name): \(e)")
            }
        }
    }

    func testDecodeLimits() throws {
        let b: [UInt8] = [0x02, 0x0A, 0xE8, 0x07, 0x00] // 1000 empty objects
        XCTAssertThrowsError(try WirePackDynamic.decode(b, limits: DecodeLimits(maxElements: 999)))
        XCTAssertNoThrow(try WirePackDynamic.decode(b, limits: DecodeLimits(maxElements: 1000)))
        let deep: [UInt8] = [0x02, 0x71, 0x71, 0x71, 0x91] // [[[1]]]
        XCTAssertThrowsError(try WirePackDynamic.decode(deep, limits: DecodeLimits(maxDepth: 2)))
        XCTAssertNoThrow(try WirePackDynamic.decode(deep, limits: DecodeLimits(maxDepth: 3)))
        // WirePack Schema: a single string, a single timestamp and filled-in defaults count against the limits
        let one = try WirePackSchema("message One { name: string = 1; }")
        let sb = try one.encode("One", ["name": "abc"])
        XCTAssertThrowsError(try one.decode("One", sb, limits: DecodeLimits(maxBytes: 2)))
        XCTAssertNoThrow(try one.decode("One", sb, limits: DecodeLimits(maxBytes: 3)))
        let ts = "2026-12-13T12:00:00.123Z"
        let tb = try one.encode("One", ["name": .string(ts)])
        XCTAssertThrowsError(try one.decode("One", tb, limits: DecodeLimits(maxBytes: 23)))
        XCTAssertNoThrow(try one.decode("One", tb, limits: DecodeLimits(maxBytes: 24)))
        let oldB = try WirePackSchema("message Outer { }").encode("Outer", .object([]))
        let outer = try WirePackSchema("message Inner { name: string = 1; } message Outer { inner: Inner = 1; }")
        XCTAssertThrowsError(try outer.decode("Outer", oldB, limits: DecodeLimits(maxDepth: 1)))
        XCTAssertThrowsError(try outer.decode("Outer", oldB, limits: DecodeLimits(maxElements: 1)))
        XCTAssertTrue(same(try outer.decode("Outer", oldB, limits: DecodeLimits(maxDepth: 2, maxElements: 2, maxBytes: 0)),
                           ["inner": ["name": ""]]))
        // A missing message field is filled in with the message's own default (zero), not with zero values
        struct Inner: Equatable { var n: Int64 }
        struct Outer: Equatable { var inner: Inner }
        struct Empty: Equatable {}
        let innerCodec = MessageCodec<Inner>("Inner", fields: { [field(1, "n", CP.i64) { (m: Inner) in m.n }] },
                                             make: { a in Inner(n: a[0] as! Int64) }, zero: { Inner(n: 42) })
        let outerCodec = MessageCodec<Outer>("Outer", fields: { [field(1, "inner", innerCodec) { (m: Outer) in m.inner }] },
                                             make: { a in Outer(inner: a[0] as! Inner) }, zero: { Outer(inner: Inner(n: 42)) })
        let emptyB = try MessageCodec<Empty>("Outer", fields: { [] }, make: { _ in Empty() }, zero: { Empty() }).encode(Empty())
        XCTAssertEqual(try outerCodec.decode(emptyB).inner.n, 42)
        // Omitted (0) and written values count the same: a row is one value, its scalars are not counted
        XCTAssertNoThrow(try innerCodec.decode(try innerCodec.encode(Inner(n: 0)), limits: DecodeLimits(maxElements: 1)))
        XCTAssertNoThrow(try innerCodec.decode(try innerCodec.encode(Inner(n: 1)), limits: DecodeLimits(maxElements: 1)))
        // "é" (U+00E9) and "e" + U+0301 are different keys: both survive a round trip
        let nfc: WirePackValue = .object([(key: "\u{E9}", value: .int(1)), (key: "e\u{301}", value: .int(2))])
        guard case let .object(back) = try WirePackDynamic.decode(try WirePackDynamic.encode(nfc) as [UInt8]) else { return XCTFail("object") }
        XCTAssertEqual(back.count, 2)
        XCTAssertEqual(back.map { Array($0.key.utf8) }, [[0xC3, 0xA9], [0x65, 0xCC, 0x81]])
        // A leading U+FEFF is part of a string
        let bom: WirePackValue = ["\u{FEFF}k": "\u{FEFF}v", "list": ["\u{FEFF}a", "\u{FEFF}b"], "two": "\u{FEFF}\u{FEFF}x"]
        XCTAssertTrue(same(try WirePackDynamic.decode(try WirePackDynamic.encode(bom) as [UInt8]), bom))
    }

    func testSmallValues() throws {
        let v: WirePackValue = ["id": 1, "name": "title", "tags": ["a", "b"], "score": 1.5, "ok": true, "none": nil]
        XCTAssertTrue(same(try WirePackDynamic.decode(try WirePackDynamic.encode(v) as [UInt8]), v))
        let s = try WirePackSchema("message T { id: i64 = 1; name: string = 2; at: string = 3; }")
        let t: WirePackValue = ["id": 5, "name": "x", "at": "2026-01-02T03:04:05Z"]
        XCTAssertTrue(same(try s.decode("T", try s.encode("T", t)), t))
    }
}
