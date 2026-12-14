// Shared building blocks of WirePack: reading and writing bytes, varints, column encodings.
// Same algorithm as the Rust reference implementation: the same input gives the same bytes.
package wirepack

import java.math.BigInteger
import java.nio.ByteBuffer
import java.nio.CharBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction

class WirePackException(message: String) : RuntimeException(message)

internal object Tag {
    // Format revision of WirePack Dynamic (revision 2 added maps, tables whose rows have different keys, and tuple columns; the decoder reads 1 and 2)
    const val VERSION = 2
    const val VERSION_1 = 1
    const val VERSION_S = 0x53
    const val VERSION_S2 = 0x54

    // value tags
    const val T_NULL = 0x00
    const val T_FALSE = 0x01
    const val T_TRUE = 0x02
    const val T_INT = 0x03
    const val T_F32 = 0x04
    const val T_F64 = 0x05
    const val T_STR = 0x06
    const val T_STR_REF = 0x07
    const val T_ARR = 0x08
    const val T_OBJ = 0x09
    const val T_TABLE = 0x0A
    const val T_U64 = 0x0B
    const val T_COLARR = 0x0C
    const val T_MAP = 0x0D
    const val FIXSTR = 0x20
    const val FIXOBJ = 0x60
    const val FIXARR = 0x70
    const val SMALL_BASE = 0x80
    const val SMALL_MIN = -16L
    const val SMALL_MAX = 111L

    // column tags
    const val C_GENERIC = 0
    const val C_NULLABLE = 1
    const val C_ALLNULL = 2
    const val C_BOOL = 3
    const val C_INT = 4
    const val C_F32 = 5
    const val C_F64 = 6
    const val C_DEC = 7
    const val C_STR_RAW = 8
    const val C_STR_DICT = 9
    const val C_STR_AFFIX = 10
    const val C_STR_ISO = 11
    const val C_TABLE = 12
    const val C_LIST = 13
    const val C_SPARSE = 14
    const val C_TUPLE = 15

    const val I_RAW = 0
    const val I_DELTA = 1
}

// ---------- integer utilities ----------

internal fun zz(x: Long): Long = (x shl 1) xor (x shr 63)
internal fun unzz(x: Long): Long = (x ushr 1) xor -(x and 1L)

/** Byte size of a varint, read as unsigned 64-bit */
internal fun varintLen(x: Long): Int {
    var v = x
    var n = 1
    while (v and 0x7FL.inv() != 0L) {
        v = v ushr 7
        n++
    }
    return n
}

/** Encoding of an integer column (plain / delta) and its byte size (same as ints_plan in Rust) */
internal fun intsPlan(xs: LongArray): Pair<Int, Int> {
    var raw = 0
    var delta = 0
    var prev = 0L
    for (x in xs) {
        raw += varintLen(zz(x))
        delta += varintLen(zz(x - prev))
        prev = x
    }
    return if (delta < raw) Pair(Tag.I_DELTA, delta + 1) else Pair(Tag.I_RAW, raw + 1)
}

/** Same as f64::round in Rust (0.5 rounds away from zero) */
internal fun roundHalfAway(x: Double): Double {
    if (x.isNaN() || x.isInfinite()) return x
    val t = if (x < 0) Math.ceil(x) else Math.floor(x)
    return if (Math.abs(x - t) >= 0.5) t + Math.signum(x) else t
}

private val POW10 = DoubleArray(19).also { p ->
    var v = 1.0
    for (i in 0..18) {
        p[i] = v
        v *= 10.0
    }
}

// ---------- UTF-8 ----------

/** String to UTF-8 (lone surrogates become U+FFFD, as in the JS implementation) */
fun utf8(s: String): ByteArray {
    var n = 0
    var i = 0
    val len = s.length
    while (i < len) {
        val c = s[i].code
        if (c < 0x80) n += 1
        else if (c < 0x800) n += 2
        else if (c in 0xD800..0xDBFF && i + 1 < len && s[i + 1].code and 0xFC00 == 0xDC00) {
            n += 4
            i++
        } else n += 3
        i++
    }
    if (n == len) {
        // ASCII only
        val b = ByteArray(n)
        for (j in 0 until len) b[j] = s[j].code.toByte()
        return b
    }
    val b = ByteArray(n)
    var p = 0
    i = 0
    while (i < len) {
        var c = s[i].code
        if (c < 0x80) {
            b[p++] = c.toByte()
        } else if (c < 0x800) {
            b[p++] = (0xC0 or (c shr 6)).toByte()
            b[p++] = (0x80 or (c and 0x3F)).toByte()
        } else if (c in 0xD800..0xDBFF && i + 1 < len && s[i + 1].code and 0xFC00 == 0xDC00) {
            c = 0x10000 + ((c - 0xD800) shl 10) + (s[++i].code - 0xDC00)
            b[p++] = (0xF0 or (c shr 18)).toByte()
            b[p++] = (0x80 or ((c shr 12) and 0x3F)).toByte()
            b[p++] = (0x80 or ((c shr 6) and 0x3F)).toByte()
            b[p++] = (0x80 or (c and 0x3F)).toByte()
        } else {
            if (c in 0xD800..0xDFFF) c = 0xFFFD
            b[p++] = (0xE0 or (c shr 12)).toByte()
            b[p++] = (0x80 or ((c shr 6) and 0x3F)).toByte()
            b[p++] = (0x80 or (c and 0x3F)).toByte()
        }
        i++
    }
    return b
}

/** UTF-8 to string (invalid UTF-8 is an error) */
internal fun decodeUtf8(b: ByteArray, off: Int, end: Int): String {
    var ascii = true
    for (i in off until end) if (b[i] < 0) {
        ascii = false
        break
    }
    if (ascii) return String(b, off, end - off, Charsets.ISO_8859_1)
    val dec = Charsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
    return try {
        dec.decode(ByteBuffer.wrap(b, off, end - off)).toString()
    } catch (e: CharacterCodingException) {
        throw WirePackException("utf8")
    }
}

// ---------- ISO 8601 timestamps ----------

private fun daysFromCivil(y0: Long, m: Long, d: Long): Long {
    val y = if (m <= 2) y0 - 1 else y0
    val era = (if (y >= 0) y else y - 399) / 400
    val yoe = y - era * 400
    val mp = (m + 9) % 12
    val doy = (153 * mp + 2) / 5 + d - 1
    val doe = yoe * 365 + yoe / 4 - yoe / 100 + doy
    return era * 146097 + doe - 719468
}

private fun civilFromDays(z0: Long): LongArray {
    val z = z0 + 719468
    val era = (if (z >= 0) z else z - 146096) / 146097
    val doe = z - era * 146097
    val yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365
    val y = yoe + era * 400
    val doy = doe - (365 * yoe + yoe / 4 - yoe / 100)
    val mp = (5 * doy + 2) / 153
    val d = doy - (153 * mp + 2) / 5 + 1
    val m = if (mp < 10) mp + 3 else mp - 9
    return longArrayOf(if (m <= 2) y + 1 else y, m, d)
}

private fun num(b: ByteArray, a: Int, e: Int): Long {
    var v = 0L
    for (i in a until e) {
        val c = b[i] - 48
        if (c < 0 || c > 9) return -1
        v = v * 10 + c
    }
    return v
}

/** "YYYY-MM-DDTHH:MM:SSZ" (0, seconds) / "YYYY-MM-DDTHH:MM:SS.mmmZ" (1, milliseconds), or null */
internal fun parseIso(b: ByteArray): LongArray? {
    val len = b.size
    val variant = when (len) {
        20 -> 0L
        24 -> 1L
        else -> return null
    }
    if (b[4] != '-'.code.toByte() || b[7] != '-'.code.toByte() || b[10] != 'T'.code.toByte() ||
        b[13] != ':'.code.toByte() || b[16] != ':'.code.toByte() || b[len - 1] != 'Z'.code.toByte()
    ) return null
    val y = num(b, 0, 4)
    val mo = num(b, 5, 7)
    val d = num(b, 8, 10)
    val h = num(b, 11, 13)
    val mi = num(b, 14, 16)
    val se = num(b, 17, 19)
    if (y < 0 || mo < 1 || mo > 12 || d < 1 || d > 31 || h < 0 || h > 23 || mi < 0 || mi > 59 || se < 0 || se > 59) return null
    val leap = (y % 4 == 0L && y % 100 != 0L) || y % 400 == 0L
    val mdays = intArrayOf(31, if (leap) 29 else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31)[(mo - 1).toInt()]
    if (d > mdays) return null
    val secs = daysFromCivil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se
    if (variant == 1L) {
        if (b[19] != '.'.code.toByte()) return null
        val ms = num(b, 20, 23)
        if (ms < 0) return null
        return longArrayOf(1, secs * 1000 + ms)
    }
    return longArrayOf(0, secs)
}

internal fun formatIso(variant: Int, v: Long): String {
    val secs = if (variant == 1) Math.floorDiv(v, 1000L) else v
    val ms = if (variant == 1) Math.floorMod(v, 1000L) else 0L
    val days = Math.floorDiv(secs, 86400L)
    val rem = Math.floorMod(secs, 86400L)
    val (y, m, d) = civilFromDays(days).let { Triple(it[0], it[1], it[2]) }
    val sb = StringBuilder(24)
    fun pad(x: Long, w: Int) {
        val s = x.toString()
        for (i in s.length until w) sb.append('0')
        sb.append(s)
    }
    pad(y, 4); sb.append('-'); pad(m, 2); sb.append('-'); pad(d, 2); sb.append('T')
    pad(rem / 3600, 2); sb.append(':'); pad(rem % 3600 / 60, 2); sb.append(':'); pad(rem % 60, 2)
    if (variant == 1) {
        sb.append('.'); pad(ms, 3)
    }
    sb.append('Z')
    return sb.toString()
}

/** Returns the value of a decimal integer without leading zeros ("0" is allowed) */
private fun canonicalInt(b: ByteArray, a: Int, e: Int): Long? {
    val len = e - a
    if (len <= 0 || len > 18 || (len > 1 && b[a] == '0'.code.toByte())) return null
    val v = num(b, a, e)
    return if (v < 0) null else v
}

private fun isDigit(x: Byte) = x >= '0'.code.toByte() && x <= '9'.code.toByte()

// ---------- writing ----------

class Writer(cap: Int = 256) {
    @JvmField internal var buf = ByteArray(cap)
    @JvmField internal var len = 0

    val size: Int get() = len

    internal fun ensure(n: Int) {
        if (len + n > buf.size) {
            var c = buf.size * 2
            while (c < len + n) c *= 2
            buf = buf.copyOf(c)
        }
    }

    internal fun u8(x: Int) {
        ensure(1)
        buf[len++] = x.toByte()
    }

    /** Unsigned 64-bit varint */
    internal fun varint(x: Long) {
        ensure(10)
        var v = x
        while (v and 0x7FL.inv() != 0L) {
            buf[len++] = ((v and 0x7F) or 0x80).toByte()
            v = v ushr 7
        }
        buf[len++] = v.toByte()
    }

    internal fun zint(x: Long) = varint(zz(x))

    internal fun bytes(b: ByteArray, off: Int = 0, n: Int = b.size - off) {
        ensure(n)
        System.arraycopy(b, off, buf, len, n)
        len += n
    }

    internal fun f32(f: Float) {
        ensure(4)
        val x = java.lang.Float.floatToRawIntBits(f)
        for (i in 0 until 4) buf[len++] = (x ushr (8 * i)).toByte()
    }

    internal fun f64(f: Double) {
        ensure(8)
        val x = java.lang.Double.doubleToRawLongBits(f)
        for (i in 0 until 8) buf[len++] = (x ushr (8 * i)).toByte()
    }

    internal fun bitmap(n: Int, bit: (Int) -> Boolean) {
        ensure((n + 7) / 8)
        var cur = 0
        for (i in 0 until n) {
            if (bit(i)) cur = cur or (1 shl (i and 7))
            if (i and 7 == 7) {
                buf[len++] = cur.toByte()
                cur = 0
            }
        }
        if (n and 7 != 0) buf[len++] = cur.toByte()
    }

    /** Length (varint) + what block writes. Most are under 128 bytes, so one byte is reserved and the data is shifted if more is needed */
    internal inline fun withLength(block: () -> Unit) {
        val start = len
        u8(0)
        block()
        val n = len - start - 1
        if (n < 0x80) {
            buf[start] = n.toByte()
            return
        }
        val k = varintLen(n.toLong())
        ensure(k - 1)
        System.arraycopy(buf, start + 1, buf, start + k, n)
        var v = n.toLong()
        var p = start
        while (v and 0x7FL.inv() != 0L) {
            buf[p++] = ((v and 0x7F) or 0x80).toByte()
            v = v ushr 7
        }
        buf[p] = v.toByte()
        len += k - 1
    }

    fun toByteArray(): ByteArray = buf.copyOf(len)

    // ---------- column encodings (same as Enc in Rust) ----------

    /** Integer column: encoding (plain / delta) + values */
    internal fun ints(xs: LongArray) {
        val mode = intsPlan(xs).first
        u8(mode)
        var prev = 0L
        for (x in xs) {
            zint(if (mode == Tag.I_DELTA) x - prev else x)
            prev = x
        }
    }

    /** Decimal column: an integer column if 10^k times the values are integers, f32 if exact, otherwise f64 */
    internal fun floats(fs: DoubleArray) {
        fun exact(f: Double, k: Int): Boolean {
            val s = POW10[k]
            val m = roundHalfAway(f * s)
            return Math.abs(m) <= 9.0e15 && java.lang.Double.doubleToRawLongBits(m.toLong().toDouble() / s) ==
                java.lang.Double.doubleToRawLongBits(f)
        }
        var kmax = 0
        for (f in fs) {
            while (kmax <= 6 && !exact(f, kmax)) kmax++
            if (kmax > 6) break
        }
        // From kmax, find the smallest number of digits that makes every value an integer (same as Rust)
        for (k in kmax..6) {
            if (fs.all { exact(it, k) }) {
                val s = POW10[k]
                val ms = LongArray(fs.size) { roundHalfAway(fs[it] * s).toLong() }
                u8(Tag.C_DEC)
                u8(k)
                ints(ms)
                return
            }
        }
        if (fs.all { it.toFloat().toDouble() == it }) {
            u8(Tag.C_F32)
            for (f in fs) f32(f.toFloat())
        } else {
            u8(Tag.C_F64)
            for (f in fs) f64(f)
        }
    }

    private fun strRaw(bs: List<ByteArray>) {
        u8(Tag.C_STR_RAW)
        for (b in bs) {
            varint(b.size.toLong())
            bytes(b)
        }
    }

    /** String column (as UTF-8 bytes). Picks the smallest of: timestamps as integers, prefix/suffix removal, dictionary, plain */
    internal fun strColumn(bs: List<ByteArray>) {
        val n = bs.size
        // 1) ISO 8601 timestamps
        val iso0 = parseIso(bs[0])
        if (iso0 != null) {
            val xs = LongArray(n)
            var ok = true
            for (i in 0 until n) {
                val r = parseIso(bs[i])
                if (r == null || r[0] != iso0[0]) {
                    ok = false
                    break
                }
                xs[i] = r[1]
            }
            if (ok) {
                u8(Tag.C_STR_ISO)
                u8(iso0[0].toInt())
                ints(xs)
                return
            }
        }
        // 2) plain
        var raw = 0L
        for (b in bs) raw += varintLen(b.size.toLong()) + b.size
        // 3) dictionary
        val dict = HashMap<BytesKey, Int>(n * 2)
        val order = ArrayList<ByteArray>()
        val idx = IntArray(n)
        for (i in 0 until n) {
            val k = BytesKey(bs[i])
            var id = dict[k]
            if (id == null) {
                id = order.size
                dict[k] = id
                order.add(bs[i])
            }
            idx[i] = id
        }
        var dictCost = varintLen(order.size.toLong()).toLong()
        for (b in order) dictCost += varintLen(b.size.toLong()) + b.size
        for (i in idx) dictCost += varintLen(i.toLong())
        // 4) shared prefix and suffix (also tries a version that does not cut inside a number)
        var best: Affix? = null
        if (n >= 2) {
            val first = bs[0]
            var lcp = first.size
            var minlen = first.size
            for (j in 1 until n) {
                val b = bs[j]
                var c = 0
                val lim = Math.min(lcp, b.size)
                while (c < lim && b[c] == first[c]) c++
                lcp = c
                if (b.size < minlen) minlen = b.size
            }
            var lcs = minlen - lcp
            for (j in 1 until n) {
                val b = bs[j]
                var c = 0
                val lim = Math.min(lcs, b.size)
                while (c < lim && b[b.size - 1 - c] == first[first.size - 1 - c]) c++
                lcs = c
            }
            var tp = lcp
            while (tp > 0 && isDigit(first[tp - 1])) tp--
            var ts = lcs
            while (ts > 0 && isDigit(first[first.size - ts])) ts--
            val cands = if (tp != lcp || ts != lcs) listOf(lcp to lcs, tp to ts) else listOf(lcp to lcs)
            for ((p, q) in cands) {
                if (p + q == 0) continue
                var ints: LongArray? = LongArray(n)
                for (i in 0 until n) {
                    val b = bs[i]
                    val v = canonicalInt(b, p, b.size - q)
                    if (v == null) {
                        ints = null
                        break
                    }
                    ints!![i] = v
                }
                val head = varintLen(p.toLong()) + p + varintLen(q.toLong()) + q + 1
                var cost = head.toLong()
                if (ints != null) cost += intsPlan(ints).second
                else for (b in bs) {
                    val m = b.size - p - q
                    cost += varintLen(m.toLong()) + m
                }
                if (best == null || cost < best.cost) best = Affix(p, q, ints, cost)
            }
        }
        val affixCost = best?.cost ?: Long.MAX_VALUE
        if (best != null && affixCost < raw && affixCost < dictCost) {
            val first = bs[0]
            val p = best.lcp
            val q = best.lcs
            u8(Tag.C_STR_AFFIX)
            varint(p.toLong())
            bytes(first, 0, p)
            varint(q.toLong())
            bytes(first, first.size - q, q)
            val ints = best.ints
            if (ints != null) {
                u8(1)
                ints(ints)
            } else {
                u8(0)
                for (b in bs) {
                    val m = b.size - p - q
                    varint(m.toLong())
                    bytes(b, p, m)
                }
            }
        } else if (dictCost < raw) {
            u8(Tag.C_STR_DICT)
            varint(order.size.toLong())
            for (b in order) {
                varint(b.size.toLong())
                bytes(b)
            }
            for (i in idx) varint(i.toLong())
        } else strRaw(bs)
    }

    private class Affix(val lcp: Int, val lcs: Int, val ints: LongArray?, val cost: Long)
}

/** Key for comparing byte arrays by content */
internal class BytesKey(val b: ByteArray) {
    private val h = b.contentHashCode()
    override fun hashCode() = h
    override fun equals(other: Any?) = other is BytesKey && other.b.contentEquals(b)
}

// ---------- decode limits ----------

/**
 * Limits that protect a decoder from hostile input. WirePack can describe many values in very few
 * bytes, so the input size alone cannot bound the work: each decode call has a budget of values it
 * may produce and a maximum nesting depth. Going over either throws a WirePackException.
 */
data class DecodeLimits @JvmOverloads constructor(
    /** Maximum nesting of arrays, objects, columns and schema messages */
    val maxDepth: Int = 128,
    /** Maximum number of values one decode call may produce */
    val maxElements: Long = 10_000_000L,
    /**
     * Maximum total UTF-8 bytes of the strings and keys one decode call may decode from the input. A string
     * referenced from a dictionary, rebuilt from a prefix and suffix, or a key repeated on every row of a
     * table counts each time it appears in the result. Strings supplied by defaults for missing schema
     * fields (including custom `zero` values) and schema field names are not counted: they come from the
     * application, not from the input
     */
    val maxBytes: Long = 64L shl 20,
) {
    companion object {
        @JvmField val DEFAULT = DecodeLimits()
    }
}

internal class DecodeCtx {
    @JvmField var active = false
    @JvmField var depth = 0
    @JvmField var maxDepth = DecodeLimits.DEFAULT.maxDepth
    @JvmField var budget = DecodeLimits.DEFAULT.maxElements
    @JvmField var maxElements = DecodeLimits.DEFAULT.maxElements
    @JvmField var bytes = DecodeLimits.DEFAULT.maxBytes
    @JvmField var maxBytes = DecodeLimits.DEFAULT.maxBytes
}

// One decode call = one session per thread; readers created for nested schema fields share it
internal val DECODE_CTX: ThreadLocal<DecodeCtx> = ThreadLocal.withInitial { DecodeCtx() }

/** Runs f as one decode call with the given limits (a call already running is joined instead) */
internal inline fun <T> withLimits(limits: DecodeLimits?, f: () -> T): T {
    val c = DECODE_CTX.get()
    if (c.active) return f()
    val l = limits ?: DecodeLimits.DEFAULT
    c.active = true
    c.depth = 0
    c.maxDepth = l.maxDepth
    c.budget = l.maxElements
    c.maxElements = l.maxElements
    c.bytes = l.maxBytes
    c.maxBytes = l.maxBytes
    try {
        return f()
    } finally {
        c.active = false
        c.depth = 0
        c.maxDepth = DecodeLimits.DEFAULT.maxDepth
        c.budget = DecodeLimits.DEFAULT.maxElements
        c.maxElements = DecodeLimits.DEFAULT.maxElements
        c.bytes = DecodeLimits.DEFAULT.maxBytes
        c.maxBytes = DecodeLimits.DEFAULT.maxBytes
    }
}

/** Counts n values against the budget of the running decode call */
internal fun charge(n: Long) {
    val c = DECODE_CTX.get()
    if (!c.active) {
        if (n > c.maxElements) throw WirePackException("too many elements")
        return
    }
    if (n < 0 || n > c.budget) throw WirePackException("too many elements")
    c.budget -= n
}

/** Counts n bytes of strings or keys against the byte budget of the running decode call */
internal fun chargeBytes(n: Long) {
    val c = DECODE_CTX.get()
    if (!c.active) {
        if (n > c.maxBytes) throw WirePackException("too many string bytes")
        return
    }
    if (n < 0 || n > c.bytes) throw WirePackException("too many string bytes")
    c.bytes -= n
}

/** UTF-8 byte length of a string (without encoding it) */
internal fun utf8Len(s: String): Long {
    var n = 0L
    var i = 0
    while (i < s.length) {
        val c = s[i].code
        n += when {
            c < 0x80 -> 1
            c < 0x800 -> 2
            Character.isHighSurrogate(s[i]) && i + 1 < s.length && Character.isLowSurrogate(s[i + 1]) -> { i++; 4 }
            else -> 3
        }
        i++
    }
    return n
}

/** Runs f one nesting level deeper */
internal inline fun <T> nested(f: () -> T): T {
    val c = DECODE_CTX.get()
    if (c.depth >= c.maxDepth) throw WirePackException("nesting too deep")
    c.depth++
    try {
        return f()
    } finally {
        c.depth--
    }
}

// ---------- reading ----------

class Reader internal constructor(@JvmField internal val b: ByteArray, @JvmField internal var p: Int, @JvmField internal val end: Int) {
    constructor(b: ByteArray) : this(b, 0, b.size)

    /** Whether a WirePack Schema message of format revision 2 is being read */
    @JvmField internal var v2 = false

    internal fun u8(): Int {
        if (p >= end) throw WirePackException("eof")
        return b[p++].toInt() and 0xFF
    }

    internal fun peek(): Int = if (p < end) b[p].toInt() and 0xFF else -1

    internal fun varint(): Long {
        var x = 0L
        var shift = 0
        while (true) {
            val c = u8()
            // The 10th byte holds only bit 63: anything else does not fit in 64 bits
            if (shift == 63 && c > 1) throw WirePackException("varint overflow")
            x = x or ((c and 0x7F).toLong() shl shift)
            if (c < 0x80) return x
            shift += 7
        }
    }

    /** Reads a length of something that takes at least one byte per unit (a byte string, dictionary entries): it cannot exceed the rest of the input */
    internal fun len(): Int {
        val n = varint()
        if (n < 0 || n > (end - p).toLong()) throw WirePackException("length too large")
        return n.toInt()
    }

    /** Reads a number of values (rows, elements). Values can take less than a byte each, so this is checked against the decode budget */
    internal fun count(): Int {
        val n = varint()
        if (n < 0 || n > Int.MAX_VALUE) throw WirePackException("too many elements")
        charge(n)
        return n.toInt()
    }

    /** Each element takes at least one byte, so never allocate more than the remaining bytes */
    internal fun cap(n: Int) = Math.min(n, end - p + 1)


    internal fun skip(n: Int): Int {
        if (n < 0 || n > end - p) throw WirePackException("eof")
        val s = p
        p += n
        return s
    }

    internal fun str(n: Int): String {
        val s = skip(n)
        return decodeUtf8(b, s, s + n)
    }

    internal fun f32(): Double {
        val s = skip(4)
        var x = 0
        for (i in 0 until 4) x = x or ((b[s + i].toInt() and 0xFF) shl (8 * i))
        return java.lang.Float.intBitsToFloat(x).toDouble()
    }

    internal fun f64(): Double {
        val s = skip(8)
        var x = 0L
        for (i in 0 until 8) x = x or ((b[s + i].toLong() and 0xFF) shl (8 * i))
        return java.lang.Double.longBitsToDouble(x)
    }

    internal fun bits(n: Int): BooleanArray {
        val s = skip((n + 7) / 8)
        return BooleanArray(n) { i -> (b[s + (i shr 3)].toInt() shr (i and 7)) and 1 == 1 }
    }

    internal fun ints(n: Int): LongArray {
        val mode = u8()
        if (n > end - p) throw WirePackException("eof")
        val out = LongArray(n)
        var prev = 0L
        for (i in 0 until n) {
            val v = unzz(varint())
            val x = if (mode == Tag.I_DELTA) prev + v else v
            out[i] = x
            prev = x
        }
        return out
    }

    /** Decimal column (C_DEC / C_F32 / C_F64). The tag has been read */
    internal fun floatsAfterTag(t: Int, n: Int): DoubleArray = when (t) {
        Tag.C_DEC -> {
            val k = u8()
            if (k > 18) throw WirePackException("bad decimal scale")
            val s = POW10[k]
            val ms = ints(n)
            DoubleArray(n) { ms[it].toDouble() / s }
        }
        Tag.C_F32 -> {
            if (cap(n) < n) throw WirePackException("eof")
            DoubleArray(n) { f32() }
        }
        Tag.C_F64 -> {
            if (cap(n) < n) throw WirePackException("eof")
            DoubleArray(n) { f64() }
        }
        else -> throw WirePackException("expected float column")
    }

    /** String column (C_STR_*). The tag has been read. Returns null if the tag does not match */
    internal fun stringsAfterTag(t: Int, n: Int): Array<String>? = when (t) {
        Tag.C_STR_RAW -> {
            if (cap(n) < n) throw WirePackException("eof")
            Array(n) {
                val l = len()
                chargeBytes(l.toLong())
                str(l)
            }
        }
        Tag.C_STR_DICT -> {
            val u = len()
            if (cap(u) < u) throw WirePackException("eof")
            val dictBytes = IntArray(u)
            val dict = Array(u) {
                val l = len()
                dictBytes[it] = l
                str(l)
            }
            if (cap(n) < n) throw WirePackException("eof")
            Array(n) {
                val i = varint()
                if (i < 0 || i >= u) throw WirePackException("bad dict idx")
                // Every reference becomes its own string in the result
                chargeBytes(dictBytes[i.toInt()].toLong())
                dict[i.toInt()]
            }
        }
        Tag.C_STR_AFFIX -> {
            val lp = len()
            val ps = skip(lp)
            val ls = len()
            val ss = skip(ls)
            val mode = u8()
            fun build(mid: ByteArray, mo: Int, ml: Int): String {
                // Counted before the string is built
                chargeBytes((lp + ml + ls).toLong())
                val all = ByteArray(lp + ml + ls)
                System.arraycopy(b, ps, all, 0, lp)
                System.arraycopy(mid, mo, all, lp, ml)
                System.arraycopy(b, ss, all, lp + ml, ls)
                return decodeUtf8(all, 0, all.size)
            }
            if (mode == 1) {
                val xs = ints(n)
                Array(n) { val m = xs[it].toString().toByteArray(Charsets.US_ASCII); build(m, 0, m.size) }
            } else {
                if (cap(n) < n) throw WirePackException("eof")
                Array(n) {
                    val l = len()
                    val s = skip(l)
                    build(b, s, l)
                }
            }
        }
        Tag.C_STR_ISO -> {
            val variant = u8()
            val xs = ints(n)
            Array(n) { formatIso(variant, xs[it]).also { s -> chargeBytes(s.length.toLong()) } }
        }
        else -> null
    }
}

internal fun bigU64(x: Long): BigInteger = BigInteger.valueOf(x ushr 1).shiftLeft(1).or(BigInteger.valueOf(x and 1))
