// WirePack Stream: WirePack Dynamic values sent one after another, for streaming responses such as
// AI chat completions or server-sent events. Each frame decodes as soon as it arrives. Keys and strings
// sent in earlier frames are remembered by both sides and referenced by number in later frames.
// Produces the same bytes as the Rust implementation (SPEC.md §6).
package wirepack

import java.io.InputStream

object WirePackStream {
    /** The media type for WirePack streams (Content-Type / Accept) */
    const val MEDIA_TYPE = "application/vnd.wirepack-stream"
    /** First byte of a stream ('W') */
    const val MAGIC = 0x57
    /** Number of keys and strings carried over from one frame to the next (each table) */
    const val CARRY_LIMIT = 1024
    /** Largest frame accepted by the decoder (64 MiB) */
    const val MAX_FRAME = 64 shl 20
}

private fun varintBytes(x0: Int): ByteArray {
    var x = x0
    val out = ArrayList<Byte>(5)
    while (x >= 0x80) {
        out.add(((x and 0x7F) or 0x80).toByte())
        x = x ushr 7
    }
    out.add(x.toByte())
    return out.toByteArray()
}

private fun trim(m: HashMap<String, Long>, limit: Int) {
    val it = m.entries.iterator()
    while (it.hasNext()) if (it.next().value >= limit) it.remove()
}

/** Encodes values as the frames of a WirePack stream. Send the returned bytes in order. */
class StreamEncoder @JvmOverloads constructor(keyDict: List<String>? = null) {
    private val e = DynEnc()
    private var started = false
    private val keyLimit = maxOf(WirePackStream.CARRY_LIMIT, keyDict?.size ?: 0)

    init {
        keyDict?.forEachIndexed { i, k -> e.keys[k] = i.toLong() }
    }

    /** Encodes a value as the next frame (the first frame also carries the stream header) */
    fun encode(value: Any?): ByteArray {
        e.w.len = 0
        e.value(value)
        // Carry over only the first entries of each table
        if (e.keys.size > keyLimit) trim(e.keys, keyLimit)
        if (e.strs.size > WirePackStream.CARRY_LIMIT) trim(e.strs, WirePackStream.CARRY_LIMIT)
        val head = if (started) ByteArray(0) else byteArrayOf(WirePackStream.MAGIC.toByte(), Tag.VERSION.toByte())
        started = true
        val body = e.w.toByteArray()
        return head + varintBytes(body.size) + body
    }

    /** The end-of-stream marker (with the header if no frame was written) */
    fun end(): ByteArray {
        val out = if (started) byteArrayOf(0) else byteArrayOf(WirePackStream.MAGIC.toByte(), Tag.VERSION.toByte(), 0)
        started = true
        return out
    }
}

/** Decodes a WirePack stream. Push bytes as they arrive, then call next() until it returns NONE. */
class StreamDecoder @JvmOverloads constructor(keyDict: List<String>? = null, private val limits: DecodeLimits? = null) {
    private var buf = ByteArray(0)
    private var pos = 0
    private val keys = ArrayList<String>(keyDict ?: emptyList())
    private val strs = ArrayList<String>()
    private val keyLimit = maxOf(WirePackStream.CARRY_LIMIT, keyDict?.size ?: 0)
    private var header = false

    /** Whether the end-of-stream marker has been read */
    var ended = false
        private set

    /** Bytes received but not decoded yet (an incomplete frame) */
    val pending: Int get() = buf.size - pos

    /** Adds received bytes (pieces of any size) */
    fun push(bytes: ByteArray, offset: Int = 0, length: Int = bytes.size - offset) {
        val nb = ByteArray(buf.size - pos + length)
        System.arraycopy(buf, pos, nb, 0, buf.size - pos)
        System.arraycopy(bytes, offset, nb, buf.size - pos, length)
        buf = nb
        pos = 0
    }

    /** Whether a complete frame (or the end marker) is available */
    fun hasNext(): Boolean = frameEnd() != null

    private fun frameEnd(): Pair<Int, Int>? {
        if (ended) return null
        var p = pos
        if (!header) {
            if (buf.size - p < 2) return null
            p += 2
        }
        var len = 0L
        var shift = 0
        while (true) {
            if (p >= buf.size) return null
            val c = buf[p++].toInt() and 0xFF
            if (shift >= 35) throw WirePackException("frame length overflow")
            len = len or ((c and 0x7F).toLong() shl shift)
            shift += 7
            if (c < 0x80) break
        }
        if (len > WirePackStream.MAX_FRAME) throw WirePackException("frame too large")
        if (buf.size - p < len) return null
        return p to len.toInt()
    }

    /**
     * The next complete frame, or [NONE] if more bytes are needed or the stream has ended
     * (a frame can itself decode to null, so the absence of a frame is a separate value).
     */
    fun next(): Any? {
        if (ended) return NONE
        if (!header) {
            if (buf.size - pos < 2) return NONE
            if ((buf[pos].toInt() and 0xFF) != WirePackStream.MAGIC) throw WirePackException("not a WirePack stream")
            val v = buf[pos + 1].toInt() and 0xFF
            if (v != Tag.VERSION) throw WirePackException("unsupported WirePack stream revision $v")
            pos += 2
            header = true
        }
        val (start, len) = frameEnd() ?: return NONE
        if (len == 0) {
            pos = start
            ended = true
            return NONE
        }
        val d = DynDec(Reader(buf, start, start + len))
        d.keys.addAll(keys)
        d.strs.addAll(strs)
        val k0 = keys.size
        val s0 = strs.size
        val v = withLimits(limits) {
            val x = d.node()
            if (d.r.p != start + len) throw WirePackException("trailing bytes in frame")
            x
        }
        for (j in k0 until minOf(d.keys.size, keyLimit)) keys.add(d.keys[j])
        for (j in s0 until minOf(d.strs.size, WirePackStream.CARRY_LIMIT)) strs.add(d.strs[j])
        pos = start + len
        return v
    }

    /** Reads every frame from an InputStream (blocking), calling onValue as each one arrives */
    fun readAll(input: InputStream, onValue: (Any?) -> Unit) {
        val chunk = ByteArray(8192)
        while (!ended) {
            val n = input.read(chunk)
            if (n < 0) break
            push(chunk, 0, n)
            while (true) {
                val v = next()
                if (v === NONE) break
                onValue(v)
            }
        }
        if (!ended && pending > 0) throw WirePackException("the stream ends inside a frame")
    }

    companion object {
        /** Returned by [next] when no complete frame is available */
        @JvmField val NONE = Any()
    }
}
