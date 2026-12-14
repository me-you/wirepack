// WirePack Dynamic (no schema): Kotlin values <-> WirePack. Produces the same bytes as the Rust implementation.
//
// Encodable values: null, Boolean, Byte/Short/Int/Long, UByte/UShort/UInt/ULong, BigInteger (up to 64 bits),
//   Float/Double (not NaN or infinite), String, List/Array/Iterable, Map<String, *>
// Decoded values: null, Boolean, Long, BigInteger (unsigned integers of 2^63 or more), Double, String,
//   List<Any?>, Map<String, Any?> (a LinkedHashMap that keeps the key order)
package wirepack

import java.math.BigInteger

object WirePack {
    /** Encodes a Kotlin value as WirePack. keyDict is an optional key dictionary shared by both sides */
    @JvmStatic
    @JvmOverloads
    fun encode(value: Any?, keyDict: List<String>? = null): ByteArray {
        val e = DynEnc()
        keyDict?.forEachIndexed { i, k -> e.keys[k] = i.toLong() }
        e.w.u8(Tag.VERSION)
        e.value(value)
        return e.w.toByteArray()
    }

    /**
     * Encodes in **canonical form**: every implementation (Rust, JavaScript, WebAssembly, Kotlin,
     * Swift, Dart) writes the same bytes for the same JSON value, and so does every call.
     * Object keys are written in UTF-8 byte order (whatever the map's order), and a Double or Float
     * with an integral value of at most 2^53 - 1 in magnitude is written as an integer (-0.0 is 0).
     * Decoding is the same as for [encode].
     */
    @JvmStatic
    @JvmOverloads
    fun encodeCanonical(value: Any?, keyDict: List<String>? = null): ByteArray = encode(canonical(value), keyDict)

    /** Decodes WirePack. limits protect against hostile input (default DecodeLimits.DEFAULT) */
    @JvmStatic
    @JvmOverloads
    fun decode(bytes: ByteArray, keyDict: List<String>? = null, limits: DecodeLimits? = null): Any? = withLimits(limits) {
        val d = DynDec(Reader(bytes))
        keyDict?.let { d.keys.addAll(it) }
        val ver = d.r.u8()
        if (ver != Tag.VERSION && ver != Tag.VERSION_1) throw WirePackException("unknown version")
        val v = d.node()
        if (d.r.p != bytes.size) throw WirePackException("trailing bytes")
        v
    }
}

// ---------- value kinds ----------

private const val K_NULL = 0
private const val K_BOOL = 1
private const val K_INT = 2
private const val K_U64 = 3
private const val K_F64 = 4
private const val K_STR = 5
private const val K_ARR = 6
private const val K_OBJ = 7

private val LONG_MIN_BI: BigInteger = BigInteger.valueOf(Long.MIN_VALUE)
private val LONG_MAX_BI: BigInteger = BigInteger.valueOf(Long.MAX_VALUE)
private val U64_MAX_BI: BigInteger = BigInteger.ONE.shiftLeft(64).subtract(BigInteger.ONE)

private fun kindOf(v: Any?): Int = when (v) {
    null -> K_NULL
    is Boolean -> K_BOOL
    is Long, is Int, is Short, is Byte -> K_INT
    is UInt, is UShort, is UByte -> K_INT
    is ULong -> if (v.toLong() >= 0) K_INT else K_U64
    is BigInteger -> when {
        v >= LONG_MIN_BI && v <= LONG_MAX_BI -> K_INT
        v.signum() >= 0 && v <= U64_MAX_BI -> K_U64
        else -> throw WirePackException("integers beyond 64 bits cannot be encoded: $v")
    }
    is Double, is Float -> {
        val d = (v as Number).toDouble()
        if (d.isNaN() || d.isInfinite()) throw WirePackException("NaN and infinity cannot be encoded")
        K_F64
    }
    is CharSequence -> K_STR
    is List<*>, is Array<*>, is Iterable<*> -> K_ARR
    is Map<*, *> -> K_OBJ
    else -> throw WirePackException("cannot encode values of type ${v::class.java.name}")
}

/** UTF-8 byte order (the same as code point order; String.compareTo compares UTF-16 units) */
internal val UTF8_ORDER = Comparator<String> { a, b ->
    var i = 0
    var j = 0
    while (i < a.length && j < b.length) {
        val x = a.codePointAt(i)
        val y = b.codePointAt(j)
        if (x != y) return@Comparator x.compareTo(y)
        i += Character.charCount(x)
        j += Character.charCount(y)
    }
    (a.length - i).compareTo(b.length - j)
}

private const val MAX_SAFE_INTEGER = 9007199254740991.0

/** The canonical form of a value: keys in UTF-8 byte order, integral decimals (up to 2^53 - 1) as integers */
internal fun canonical(v: Any?): Any? = when (v) {
    is Double, is Float -> {
        val d = (v as Number).toDouble()
        if (!d.isNaN() && !d.isInfinite() && d == Math.floor(d) && Math.abs(d) <= MAX_SAFE_INTEGER) d.toLong() else v
    }
    is CharSequence -> v
    is Map<*, *> -> {
        val m = asMap(v)
        val out = LinkedHashMap<String, Any?>(m.size * 2)
        for (k in m.keys.sortedWith(UTF8_ORDER)) out[k] = canonical(m[k])
        out
    }
    is List<*>, is Array<*>, is Iterable<*> -> asList(v).map { canonical(it) }
    else -> v
}

private fun asLong(v: Any?): Long = when (v) {
    is Long -> v
    is Int -> v.toLong()
    is Short -> v.toLong()
    is Byte -> v.toLong()
    is UInt -> v.toLong()
    is UShort -> v.toLong()
    is UByte -> v.toLong()
    is ULong -> v.toLong()
    is BigInteger -> v.toLong()
    else -> throw WirePackException("expected an integer")
}

private fun asDouble(v: Any?): Double = (v as Number).toDouble()

private fun asList(v: Any?): List<Any?> = when (v) {
    is List<*> -> v
    is Array<*> -> v.asList()
    is Iterable<*> -> v.toList()
    else -> throw WirePackException("expected an array")
}

@Suppress("UNCHECKED_CAST")
private fun asMap(v: Any?): Map<String, Any?> {
    val m = v as Map<*, *>
    for (k in m.keys) if (k !is String) throw WirePackException("object keys must be strings")
    return m as Map<String, Any?>
}

/** Whether all values have the same broad kind (number / string / boolean / array) */
private fun group(k: Int) = when (k) {
    K_INT, K_F64 -> 1
    K_STR -> 2
    K_BOOL -> 3
    K_ARR -> 4
    else -> 0
}

private fun uniformGroup(a: List<Any?>): Boolean {
    val g = group(kindOf(a[0]))
    return g != 0 && a.all { group(kindOf(it)) == g }
}

private fun tableKeys(rows: List<Any?>): List<String>? {
    val first = rows.firstOrNull() ?: return null
    if (kindOf(first) != K_OBJ) return null
    val keys = asMap(first).keys.toList()
    for (i in 1 until rows.size) {
        val r = rows[i]
        if (kindOf(r) != K_OBJ) return null
        val m = asMap(r)
        if (m.size != keys.size) return null
        var j = 0
        for (k in m.keys) if (keys[j++] != k) return null
    }
    return keys
}

/** Keys of all rows (in order of first appearance) for a table of objects whose keys differ by row.
 *  Used only when each row has at least half of all keys */
private fun unionKeys(rows: List<Any?>): List<String>? {
    val seen = HashSet<String>()
    val keys = ArrayList<String>()
    var total = 0L
    for (r in rows) {
        if (kindOf(r) != K_OBJ) return null
        val m = asMap(r)
        total += m.size
        for (k in m.keys) if (seen.add(k)) keys.add(k)
    }
    if (keys.isEmpty() || total * 2 < rows.size.toLong() * keys.size) return null
    return keys
}

private fun isIdent(k: String): Boolean {
    if (k.isEmpty()) return false
    val c0 = k[0]
    if (!((c0 in 'a'..'z') || (c0 in 'A'..'Z') || c0 == '_')) return false
    return k.all { (it in 'a'..'z') || (it in 'A'..'Z') || (it in '0'..'9') || it == '_' }
}

/** Whether an object is a map keyed by IDs or names (stored as a column of keys + a column of values) */
private fun mapLike(m: Map<String, Any?>): Boolean {
    val n = m.size
    if (n < 8) return false
    if (n < 64 && m.keys.all { isIdent(it) }) return false
    val vals = m.values.toList()
    if (kindOf(vals[0]) == K_OBJ) return tableKeys(vals) != null || unionKeys(vals) != null
    return uniformGroup(vals)
}

private const val EXACT = 1L shl 53

// ---------- encoding ----------

internal class DynEnc {
    val w = Writer(1024)
    val keys = HashMap<String, Long>()
    val strs = HashMap<String, Long>()

    private fun key(k: String) {
        val i = keys[k]
        if (i != null) {
            w.varint(i shl 1)
        } else {
            val b = utf8(k)
            w.varint((b.size.toLong() shl 1) or 1)
            w.bytes(b)
            keys[k] = keys.size.toLong()
        }
    }

    private fun string(s: String) {
        val i = strs[s]
        if (i != null) {
            w.u8(Tag.T_STR_REF)
            w.varint(i)
            return
        }
        val b = utf8(s)
        if (b.size < 32) w.u8(Tag.FIXSTR + b.size)
        else {
            w.u8(Tag.T_STR)
            w.varint(b.size.toLong())
        }
        w.bytes(b)
        strs[s] = strs.size.toLong()
    }

    fun value(v: Any?) {
        when (kindOf(v)) {
            K_NULL -> w.u8(Tag.T_NULL)
            K_BOOL -> w.u8(if (v as Boolean) Tag.T_TRUE else Tag.T_FALSE)
            K_INT -> {
                val i = asLong(v)
                if (i in Tag.SMALL_MIN..Tag.SMALL_MAX) w.u8(Tag.SMALL_BASE + (i - Tag.SMALL_MIN).toInt())
                else {
                    w.u8(Tag.T_INT)
                    w.zint(i)
                }
            }
            K_U64 -> {
                w.u8(Tag.T_U64)
                w.varint(asLong(v))
            }
            K_F64 -> {
                val f = asDouble(v)
                if (f.toFloat().toDouble() == f) {
                    w.u8(Tag.T_F32)
                    w.f32(f.toFloat())
                } else {
                    w.u8(Tag.T_F64)
                    w.f64(f)
                }
            }
            K_STR -> string(v.toString())
            K_ARR -> {
                val a = asList(v)
                if (a.size >= 2) {
                    val tk = tableKeys(a)
                    if (tk != null) {
                        w.u8(Tag.T_TABLE)
                        w.varint(a.size.toLong())
                        table(a, tk)
                        return
                    }
                    val uk = unionKeys(a)
                    if (uk != null) {
                        w.u8(Tag.T_TABLE)
                        w.varint(a.size.toLong())
                        sparseTable(a, uk)
                        return
                    }
                    // Arrays of only numbers, only strings, only booleans or only arrays are stored as one column
                    if (uniformGroup(a)) {
                        w.u8(Tag.T_COLARR)
                        w.varint(a.size.toLong())
                        column(a)
                        return
                    }
                }
                if (a.size < 16) w.u8(Tag.FIXARR + a.size)
                else {
                    w.u8(Tag.T_ARR)
                    w.varint(a.size.toLong())
                }
                for (x in a) value(x)
            }
            K_OBJ -> {
                val m = asMap(v)
                val n = m.size
                if (mapLike(m)) {
                    w.u8(Tag.T_MAP)
                    w.varint(n.toLong())
                    w.strColumn(m.keys.map { utf8(it) })
                    column(m.values.toList())
                    return
                }
                if (n < 16) w.u8(Tag.FIXOBJ + n)
                else {
                    w.u8(Tag.T_OBJ)
                    w.varint(n.toLong())
                }
                for ((k, x) in m) {
                    key(k)
                    value(x)
                }
            }
        }
    }

    private fun table(rows: List<Any?>, keys: List<String>) {
        w.varint(keys.size.toLong())
        val cols = Array(keys.size) { ArrayList<Any?>(rows.size) }
        for (r in rows) {
            var j = 0
            for (x in asMap(r).values) cols[j++].add(x)
        }
        for (j in keys.indices) {
            key(keys[j])
            column(cols[j])
        }
    }

    /** A table whose rows have different keys. A column for a key present in only some rows is presence bits + the values in those rows */
    private fun sparseTable(rows: List<Any?>, keys: List<String>) {
        w.varint(keys.size.toLong())
        val pos = HashMap<String, Int>(keys.size * 2)
        keys.forEachIndexed { i, k -> pos[k] = i }
        val cols = Array(keys.size) { ArrayList<Any?>() }
        val present = Array(keys.size) { BooleanArray(rows.size) }
        rows.forEachIndexed { i, r ->
            for ((k, x) in asMap(r)) {
                val j = pos[k]!!
                cols[j].add(x)
                present[j][i] = true
            }
        }
        for (j in keys.indices) {
            key(keys[j])
            if (cols[j].size < rows.size) {
                w.u8(Tag.C_SPARSE)
                val pr = present[j]
                w.bitmap(rows.size) { pr[it] }
            }
            column(cols[j])
        }
    }

    fun column(vals: List<Any?>) {
        val n = vals.size
        val kinds = IntArray(n) { kindOf(vals[it]) }
        val nulls = kinds.count { it == K_NULL }
        if (nulls == n) {
            w.u8(Tag.C_ALLNULL)
            return
        }
        if (nulls > 0) {
            w.u8(Tag.C_NULLABLE)
            w.bitmap(n) { kinds[it] != K_NULL }
            column(vals.filterIndexed { i, _ -> kinds[i] != K_NULL })
            return
        }
        val k0 = kinds[0]
        val same = kinds.all { it == k0 }
        if (same) {
            when (k0) {
                K_BOOL -> {
                    w.u8(Tag.C_BOOL)
                    w.bitmap(n) { vals[it] as Boolean }
                    return
                }
                K_INT -> {
                    w.u8(Tag.C_INT)
                    w.ints(LongArray(n) { asLong(vals[it]) })
                    return
                }
                K_F64 -> {
                    w.floats(DoubleArray(n) { asDouble(vals[it]) })
                    return
                }
                K_STR -> {
                    w.strColumn(vals.map { utf8(it.toString()) })
                    return
                }
                K_OBJ -> {
                    val tk = tableKeys(vals)
                    if (tk != null) {
                        w.u8(Tag.C_TABLE)
                        table(vals, tk)
                        return
                    }
                    val uk = unionKeys(vals)
                    if (uk != null) {
                        w.u8(Tag.C_TABLE)
                        sparseTable(vals, uk)
                        return
                    }
                }
                K_ARR -> {
                    val arrs = vals.map { asList(it) }
                    // Same-length arrays with different types by position (tuples) are stored as one column per position
                    val l = arrs[0].size
                    if (l in 2..64 && arrs.all { it.size == l }) {
                        val flat = arrs.flatten()
                        if (!uniformGroup(flat) && flat.all { kindOf(it) != K_OBJ }) {
                            w.u8(Tag.C_TUPLE)
                            w.varint(l.toLong())
                            for (j in 0 until l) column(arrs.map { it[j] })
                            return
                        }
                    }
                    w.u8(Tag.C_LIST)
                    w.ints(LongArray(n) { arrs[it].size.toLong() })
                    column(arrs.flatten())
                    return
                }
            }
        }
        // A column of mixed integers and decimals is treated as decimals (same rule as Rust and JS)
        if (!same && (0 until n).all { i ->
                when (kinds[i]) {
                    K_F64 -> true
                    K_INT -> asLong(vals[i]).let { it >= -EXACT && it <= EXACT }
                    else -> false
                }
            }
        ) {
            w.floats(DoubleArray(n) { if (kinds[it] == K_INT) asLong(vals[it]).toDouble() else asDouble(vals[it]) })
            return
        }
        w.u8(Tag.C_GENERIC)
        for (v in vals) value(v)
    }
}

// ---------- decoding ----------

private val MISSING = Any()

internal class DynDec(val r: Reader) {
    val keys = ArrayList<String>()
    val strs = ArrayList<String>()

    private fun key(): String {
        val k = r.varint()
        if (k and 1L == 1L) {
            val n = k ushr 1
            if (n > r.end - r.p) throw WirePackException("eof")
            // The bytes are counted by the caller: once in an object, once per row in a table
            val s = r.str(n.toInt())
            keys.add(s)
            return s
        }
        val i = k ushr 1
        if (i >= keys.size) throw WirePackException("bad key ref")
        return keys[i.toInt()]
    }

    private fun newStr(n: Int): String {
        chargeBytes(n.toLong())
        val s = r.str(n)
        strs.add(s)
        return s
    }

    private fun arr(n: Int): List<Any?> {
        val a = ArrayList<Any?>(r.cap(n))
        for (i in 0 until n) a.add(node())
        return a
    }

    private fun obj(n: Int): Map<String, Any?> {
        val m = LinkedHashMap<String, Any?>(r.cap(n) * 2)
        for (i in 0 until n) {
            val k = key()
            chargeBytes(utf8Len(k))
            m[k] = node()
        }
        return m
    }

    fun node(): Any? {
        val t = r.u8()
        // Only containers nest (scalars cost no depth check)
        val container = t in Tag.FIXOBJ..0x7F || t == Tag.T_ARR || t == Tag.T_OBJ || t == Tag.T_TABLE || t == Tag.T_COLARR || t == Tag.T_MAP
        return if (container) nested { nodeBody(t) } else nodeBody(t)
    }

    private fun nodeBody(t: Int): Any? {
        return when {
            t == Tag.T_NULL -> null
            t == Tag.T_FALSE -> false
            t == Tag.T_TRUE -> true
            t == Tag.T_INT -> unzz(r.varint())
            t == Tag.T_U64 -> {
                val u = r.varint()
                if (u >= 0) u else bigU64(u)
            }
            t == Tag.T_F32 -> r.f32()
            t == Tag.T_F64 -> r.f64()
            t == Tag.T_STR -> newStr(r.len())
            t == Tag.T_STR_REF -> {
                val i = r.varint()
                if (i < 0 || i >= strs.size) throw WirePackException("bad str ref")
                strs[i.toInt()].also { chargeBytes(utf8Len(it)) }
            }
            t == Tag.T_ARR -> arr(r.count())
            t == Tag.T_OBJ -> obj(r.count())
            t == Tag.T_TABLE -> {
                val n = r.count()
                table(n)
            }
            t == Tag.T_COLARR -> {
                val n = r.count()
                column(n)
            }
            t == Tag.T_MAP -> {
                val n = r.count()
                val kt = r.u8()
                val ks = r.stringsAfterTag(kt, n) ?: throw WirePackException("map keys must be strings")
                val vs = column(n)
                val m = LinkedHashMap<String, Any?>(n * 2)
                for (i in 0 until n) m[ks[i]] = vs[i]
                m
            }
            t in Tag.FIXSTR..0x3F -> newStr(t - Tag.FIXSTR)
            t in Tag.FIXOBJ..0x6F -> {
                charge((t - Tag.FIXOBJ).toLong())
                obj(t - Tag.FIXOBJ)
            }
            t in Tag.FIXARR..0x7F -> {
                charge((t - Tag.FIXARR).toLong())
                arr(t - Tag.FIXARR)
            }
            t >= Tag.SMALL_BASE -> (t - Tag.SMALL_BASE).toLong() + Tag.SMALL_MIN
            else -> throw WirePackException("bad tag $t")
        }
    }

    private fun table(n: Int): List<Any?> {
        val ncols = r.len()
        val ks = ArrayList<String>(r.cap(ncols))
        val cols = ArrayList<List<Any?>>(r.cap(ncols))
        for (j in 0 until ncols) {
            val key = key()
            ks.add(key)
            if (r.peek() == Tag.C_SPARSE) {
                r.p++
                val present = r.bits(n)
                val cnt = present.count { it }
                // The key is repeated on every row that has it
                chargeBytes(utf8Len(key) * cnt)
                val inner = column(cnt)
                var k = 0
                cols.add(List(n) { if (present[it]) inner[k++] else MISSING })
            } else {
                chargeBytes(utf8Len(key) * n)
                cols.add(column(n))
            }
        }
        return List(n) { i ->
            val m = LinkedHashMap<String, Any?>(ncols * 2)
            for (j in 0 until ncols) {
                val v = cols[j][i]
                if (v !== MISSING) m[ks[j]] = v
            }
            m
        }
    }

    fun column(n: Int): List<Any?> {
        charge(n.toLong())
        val t = r.u8()
        // Only columns that contain other columns or values nest
        val container = t == Tag.C_GENERIC || t == Tag.C_NULLABLE || t == Tag.C_TABLE || t == Tag.C_LIST || t == Tag.C_TUPLE
        return if (container) nested { columnBody(t, n) } else columnBody(t, n)
    }

    private fun columnBody(t: Int, n: Int): List<Any?> {
        when (t) {
            Tag.C_ALLNULL -> return arrayOfNulls<Any?>(n).asList()
            Tag.C_NULLABLE -> {
                val present = r.bits(n)
                val cnt = present.count { it }
                val inner = column(cnt)
                var k = 0
                return List(n) { if (present[it]) inner[k++] else null }
            }
            Tag.C_BOOL -> return r.bits(n).asList()
            Tag.C_INT -> return r.ints(n).asList()
            Tag.C_DEC, Tag.C_F32, Tag.C_F64 -> return r.floatsAfterTag(t, n).asList()
            Tag.C_TUPLE -> {
                val l = r.len()
                if (l > 64) throw WirePackException("tuple too long")
                val cols = List(l) { column(n) }
                return List(n) { i -> List(l) { j -> cols[j][i] } }
            }
            Tag.C_TABLE -> return table(n)
            Tag.C_LIST -> {
                val lens = r.ints(n)
                var total = 0L
                for (l in lens) {
                    if (l < 0) throw WirePackException("negative list length")
                    total += l
                    if (total > Int.MAX_VALUE) throw WirePackException("too many elements")
                }
                val inner = column(total.toInt())
                var off = 0
                return List(n) { i ->
                    val l = lens[i].toInt()
                    val s = inner.subList(off, off + l)
                    off += l
                    s
                }
            }
            Tag.C_GENERIC -> {
                val v = ArrayList<Any?>(r.cap(n))
                for (i in 0 until n) v.add(node())
                return v
            }
        }
        return r.stringsAfterTag(t, n)?.asList() ?: throw WirePackException("bad column tag $t")
    }
}
