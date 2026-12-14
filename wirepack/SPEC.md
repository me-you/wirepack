# WirePack Specification

WirePack Spec for the 0.1 releases. It describes **format revision 2**, the revision every
WirePack 0.1 encoder writes.

WirePack has two flavors:

| Flavor | First byte | Schema | Comparable to |
|---|---|---|---|
| WirePack Dynamic | `0x02` | none (self-describing) | JSON, MessagePack, CBOR |
| WirePack Schema | `0x54` (`'T'`) | shared by both sides (`.wpsc`) | Protocol Buffers |
| WirePack Stream | `0x57` (`'W'`) | none | JSON Lines, server-sent events |

WirePack is an independent format. It is neither compatible with nor an extension of
MessagePack, CBOR or Protocol Buffers.

- **Media types**: `application/vnd.wirepack`, and `application/vnd.wirepack-stream` for streams (§6)
- **File extensions**: `.wpk` for payloads, `.wpsc` for schemas

## Compatibility promise

- Encoders write revision 2.
- Decoders must read revision 2, and also revision 1 (first byte `0x01` for Dynamic, `0x53` for
  Schema; a pre-release revision described in the notes of §3 and §4).
- Future revisions get a new first byte. A decoder rejects first bytes it does not know.
- Every revision that has been written by a released encoder stays readable by later decoders.

Two different guarantees hold between the implementations (Rust, JavaScript, WebAssembly, Kotlin,
Swift, Dart), both checked by interoperability tests:

- **Interoperable decoding** (always): every implementation decodes what any implementation encodes
  into the same value.
- **Identical bytes** (canonical form only, §7): for the same JSON value, every implementation
  writes the same bytes. Without the canonical form the bytes can differ, because languages keep
  object keys in different orders (Rust's `serde_json::Value` sorts them, JavaScript keeps the
  insertion order), because `1.0` and `1` are different numbers in some languages and the same in
  others, and because a reused encoder may choose column encodings from earlier messages. WirePack
  Schema bytes do not depend on key order; a Schema message encoded without a reused encoder is in
  canonical form.

The encoder rules in §2.1 and §3 are part of the specification so that the canonical form is the same
everywhere.

---

## 1. Primitives

### 1.1 varint
Unsigned LEB128: 7 bits per byte, least significant group first; the most significant bit of a
byte is 1 when more bytes follow. At most 10 bytes (64 bits); the 10th byte is
`0x00` or `0x01`.

### 1.2 zigzag
Signed integers are mapped to unsigned with `(x << 1) ^ (x >> 63)` and then written as varints
(0 → 0, −1 → 1, 1 → 2, −2 → 3, …).

### 1.3 String
`varint(byte length)` followed by UTF-8 bytes.

### 1.4 Floating point
IEEE 754, little endian (f32: 4 bytes, f64: 8 bytes).

### 1.5 Bitmap
n booleans packed into `ceil(n / 8)` bytes. Value i is bit `i % 8` (counting from the least
significant bit) of `byte[i / 8]`.

### 1.6 Integer sequence `ints(n)`
```
mode: u8          0 = plain, 1 = delta
n × zigzag varint plain: the values. delta: difference from the previous value (the first one from 0),
                  wrapping on 64-bit overflow
```
The encoder picks the mode with fewer bytes; on a tie it picks plain.

---

## 2. Columns

A column encodes "the n values at the same position" together. n comes from the outside (for
example the number of rows of a table) and is not written in the column.

| Tag | Name | Contents |
|---|---|---|
| 0 | GENERIC | n values (value encoding of §3) |
| 1 | NULLABLE | bitmap(n) (1 = present) + column(number of present values) |
| 2 | ALLNULL | nothing (all values are null) |
| 3 | BOOL | bitmap(n) |
| 4 | INT | ints(n) |
| 5 | F32 | n × f32 |
| 6 | F64 | n × f64 |
| 7 | DEC | k: u8 + ints(n). Each value is m / 10^k (f64). k ≤ 18 |
| 8 | STR_RAW | n × string |
| 9 | STR_DICT | u: varint, u × string (dictionary), n × varint (dictionary index) |
| 10 | STR_AFFIX | prefix (varint length + bytes), suffix (same), mode: u8. mode = 1: ints(n) (the middle parts as decimal integers); mode = 0: n × (varint length + bytes). Each value is prefix + middle + suffix |
| 11 | STR_ISO | variant: u8 + ints(n). Variant 0 = UNIX seconds → `YYYY-MM-DDTHH:MM:SSZ`; variant 1 = UNIX milliseconds → `YYYY-MM-DDTHH:MM:SS.mmmZ` |
| 12 | TABLE | number of columns: varint, then that many × (key + column(n)) |
| 13 | LIST | ints(n) (length of each row's array) + column(sum of the lengths) (all elements, flattened) |
| 14 | SPARSE | only as a column of a TABLE. bitmap(n) (1 = the row has the key) + column(number of rows with the key). Rows without the key decode to objects without that key |
| 15 | TUPLE | L: varint (2–64) + L × column(n). Column j holds element j of every row |

Prefixes and suffixes are cut at byte boundaries, so they may split a UTF-8 character. A decoder
joins prefix + middle + suffix first and then reads the result as UTF-8.

### 2.1 Choosing a column encoding

Encoders follow these rules so that all implementations produce the same bytes:

1. If all values are null: ALLNULL. If some are null: NULLABLE, and the non-null values form the inner column.
2. If all values have the same type:
   - booleans → BOOL
   - integers → INT
   - decimals → DEC with the first k in 0..6 for which every value v gives an integer m = round(v × 10^k)
     with |m| ≤ 9 × 10^15 and m / 10^k equal to v bit for bit. Otherwise F32 if every value is exactly
     representable as f32, else F64.
   - strings, in this order:
     1. If every value is an ISO timestamp of §2 (a real date) with the same variant: STR_ISO.
     2. Otherwise compute the byte size of plain, dictionary and prefix/suffix. Pick prefix/suffix if it is
        smaller than both others; else dictionary if it is smaller than plain; else plain (ties go to plain).
        For prefix/suffix, two candidates are compared: the longest common prefix and suffix, and the same
        with trailing (or leading) digits removed so a number is not split. If every middle part is an
        integer of at most 18 digits without leading zeros, mode = 1.
   - objects with the same keys (in the same order) → TABLE
   - objects whose keys differ by row and meet the "table with different keys" rule of §3 → TABLE
     (columns for keys present in only some rows are SPARSE)
   - arrays → TUPLE if all have the same length L (2–64), their elements are not all of one broad kind
     (§3.1), and they contain no objects. Otherwise LIST.
3. A column of numbers mixing integers and decimals is treated as decimals (when the integers are within ±2^53).
4. Anything else: GENERIC.

---

## 3. WirePack Dynamic (`0x02`)

```
0x02 value
```

### 3.1 Values

| Tag | Contents |
|---|---|
| 0x00 | null |
| 0x01 / 0x02 | false / true |
| 0x03 | integer (zigzag varint) |
| 0x04 | f32 |
| 0x05 | f64 |
| 0x06 | new string (varint length + UTF-8) |
| 0x07 | earlier string (varint index) |
| 0x08 | array: varint count + count × value |
| 0x09 | object: varint count + count × (key + value) |
| 0x0A | table: varint rows + number of columns + columns × (key + column(rows)) |
| 0x0B | unsigned integer of 2^63 or more (varint) |
| 0x0C | array stored as a column: varint count + column(count) |
| 0x0D | map: varint count + string column(count) (keys) + column(count) (values) |
| 0x20–0x3F | new string of 0–31 bytes |
| 0x60–0x6F | object with 0–15 entries |
| 0x70–0x7F | array with 0–15 elements |
| 0x80–0xFF | integer −16 to 111 (tag − 0x80 − 16) |

The broad kinds used in this specification are: number (integer or decimal), string, boolean, array.

- **String indexes**: new strings (0x06, 0x20–0x3F) are numbered from 0 in order. Strings inside
  columns (STR_* columns) are not numbered.
- **Keys**: written as `varint(k)`. If k is odd, a new key follows as `(k − 1) / 2` bytes of UTF-8 and
  is added to the key table. If k is even, it refers to entry `k / 2` of the key table.
- **Key dictionary**: when both sides share a key dictionary in advance, the key table starts with
  that list. Both sides must use exactly the same list in the same order.
- **Tables**: an array of 2 or more elements whose elements are all objects with the same set of keys
  is written as a table. The key order follows the first element (JSON objects have no meaningful key
  order; the Rust implementation reads keys in sorted order, so it never sees a difference).
- **Tables with different keys**: an array of 2 or more objects that is not a table uses the keys of all
  rows (in order of first appearance) as columns, but only if
  "sum of the number of keys of each row × 2 ≥ rows × number of all keys" (each row has at least half of
  all keys). Columns for keys present in only some rows are SPARSE.
- **Maps (0x0D)**: an object with 8 or more entries, where some key is not a valid name
  (does not match `[A-Za-z_][A-Za-z0-9_]*`) or there are 64 or more entries, and the values have the
  same shape. Values have the same shape when they are all objects that can form a table or a table
  with different keys, or when they all have the same broad kind.
- **−0**: the number −0 is written as 0 (like `JSON.stringify`; the Rust implementation also reads
  the JSON `-0` as 0).
- **Arrays stored as a column (0x0C)**: an array of 2 or more elements that is not a table, whose
  elements are all numbers (integers or decimals), all strings, all booleans or all arrays, is written
  as one column (coordinates, series of numbers, …).
- A decimal is written as 0x04 if it is exactly representable as f32, else as 0x05.

**Revision 1 (`0x01`)** has no tables with different keys, no maps and no tuple columns. Otherwise
it is read the same way.

---

## 4. WirePack Schema (`0x54`)

```
0x54 message (one message)
```

For each schema type, n values are written as follows. With n = 0 nothing is written for any type.

| Type | n = 1 | n ≥ 2 |
|---|---|---|
| i32 / i64 / u32 / u64 | zigzag varint | ints(n) (no tag) |
| bool | bitmap(1) | bitmap(n) |
| f64 | decimal column (with tag: DEC / F32 / F64) | same |
| string | string (varint length + UTF-8) | string column (with tag: STR_RAW / DICT / AFFIX / ISO) |
| T? (optional) | bitmap(n) + T(number of present values) | same |
| [T] (list) | the lengths, as for integer types + T(sum of the lengths) | same |
| message | §4.1 | §4.1 |

u64 is written as the i64 with the same bit pattern.

### 4.1 message
```
varint number of fields written
fields × ( varint (field number × 8 + wire kind), data )
```

| Kind | Used for (n = number of messages) | Data |
|---|---|---|
| 0 | integer types with n = 1 | zigzag varint |
| 1 | bool | bitmap(n) |
| 2 | everything else | varint byte length + the column data of the type (table above). For a string with n = 1: varint byte length + UTF-8 (no inner length) |
| 3 | string with n = 1 whose value is an ISO timestamp (seconds) | zigzag varint (UNIX seconds) |
| 4 | string with n = 1 whose value is an ISO timestamp (milliseconds) | zigzag varint (UNIX milliseconds) |

- Fields are written in the order they are declared in the schema.
- A field whose values are all defaults (0, false, "", null, empty list; for f64, +0 bit for bit) is
  not written. Fields of message type are always written.
- An optional value (T?) with n = 1 that is present is written as T, without the bitmap (and with T's kind).
- Nested messages use the same revision 2 layout.
- A decoder skips unknown field numbers according to their kind (kinds 0, 3 and 4: one varint;
  kind 1: bitmap(n); kind 2: byte length).
- Fields in the schema but not in the data are filled with defaults (0, "", false, null, [], or a
  message whose fields all have defaults).

**Revision 1 (`0x53`)** writes each field as `varint field number, varint byte length, column data`,
and also writes fields with default values.

### 4.2 Schema evolution (same rules as Protocol Buffers)
- Fields can be added and removed at any time.
- Never change or reuse a field number.
- Never change a field's type. To change it, add a field with a new number.

### 4.3 Schema language (`.wpsc`)

```
// comment
message Track {
  id: i64 = 1;            // field_name: type = field_number;
  album: Album? = 4;      // T? = optional (nullable)
  tags: [string] = 10;    // [T] = list
}
```

- Types: `bool`, `i32`, `i64`, `u32`, `u64`, `f64`, `string`, or a message name; `T?` and `[T]` can be nested.
- Field numbers are integers of 1 or more, unique within a message. Field names are unique within a message.
- A message must not contain itself through required fields only (use `?` or `[]`).

---

## 5. Decoder safety

A decoder must accept everything an encoder writes, and must reject hostile input with an error
(never a crash, never unbounded memory or recursion).

- **Lengths of bytes** (string lengths, prefix and suffix lengths, the number of dictionary entries,
  the number of table columns or tuple positions, the number of schema fields) are at most the
  number of input bytes that remain. Each unit takes at least one byte.
- **Counts of values** (array and object lengths, table rows, column lengths, the total of list
  lengths) are *not* bounded by the input size: an all-null column or a table of empty objects
  describes many values in a few bytes. Instead every decode call has a **budget of values**
  (default 10,000,000). Each array or object length, table row count, column length and list total
  is subtracted from the budget; going below zero is an error.
- **Nesting** is at most a **maximum depth** (default 128); deeper input is an error. A level is
  added by each array, object, table, column-array and map value, each column that holds other
  columns or values (generic, nullable, table, list, tuple), and each schema message. Schema fields decoded from their own byte ranges share the budget and the
  depth of the message they belong to.
- **String bytes** are limited by a **byte budget** (default 64 MiB) on the total UTF-8 bytes of the
  strings and keys the call decodes from the input. Every string and key is counted each time it appears in the
  result, before it is built: a dictionary entry once per reference, a string rebuilt from a prefix and
  a suffix with its full length, a key once per object that has it (in a table: once per row that has
  it), a date-time string with its formatted length. A small input can otherwise expand into a large
  amount of text (a long key on a million rows), which the value budget alone does not bound.
- **WirePack Schema** counts in its own way, the same whatever path a value takes:
  - The value budget counts each **message row** and each **list element** (a list of messages counts
    its elements both as list elements and as message rows). The scalar values inside a row are not
    counted separately: a row has a fixed number of fields, given by the schema.
  - The byte budget counts every string the decoder produces: a single string field its bytes, a single
    timestamp stored as an integer its formatted length.
  - Values **filled in** for fields missing from the data (schema evolution, omitted defaults) count as
    the same values would if they were written: nothing for a scalar (so a value the encoder omitted,
    such as 0, counts the same as a written one), and for a message n rows and a nesting level, with its
    own missing message fields counted the same way. The filled-in values themselves are the defaults
    of the field's type, including custom defaults defined by the application.
  - **Strings supplied by defaults** are not counted against the byte budget: a filled-in value comes
    from the application (the type's default, or a custom default such as a `Default` implementation
    in Rust or `zero` in Swift and Kotlin), not from the input. The byte budget therefore bounds the
    text decoded from the input, not the total text of the returned value; an application whose
    custom defaults hold long strings accounts for them itself.
  - **Field names** of schema messages are not counted as key bytes: they come from the schema, not from
    the input, and their number is bounded by the size of the schema times the number of rows, which the
    value budget bounds.
- The limits can be changed by the application. They protect the decoder and are not part of the
  wire format: an encoder may write data that a decoder with smaller limits rejects.
- A varint is at most 10 bytes, and the 10th byte must be `0x00` or `0x01` (bit 63 only). Anything
  else is a varint overflow.
- Trailing bytes after the value are an error.
- Invalid UTF-8, out-of-range references and varint overflow are errors.

---

## 6. WirePack Stream (`0x57`)

A stream is a sequence of WirePack Dynamic values (*frames*) sent one after another, for streaming
responses such as AI chat completions. Each frame can be decoded as soon as all its bytes have arrived.

```
stream := 0x57 0x02 frame* [0x00]
frame  := varint(length) value      ; length ≥ 1; value as in §3.1, without a leading version byte
0x00   := end of stream (optional)
```

- The second byte is the format revision of the frames (2). Decoders reject other values.
- **Shared state**: the key table and the string table (§3.1) are not reset between frames. A frame
  starts with the tables as they were at the end of the previous frame, so keys and strings from earlier
  frames are referenced by number.
- **Carry limit**: at the end of each frame, both tables are truncated to their first 1024 entries
  (the key table to 1024 entries or the size of the shared key dictionary, whichever is larger). New
  entries in the next frame are numbered from the truncated size. This bounds the memory of long streams.
- With a shared key dictionary, the key table of the first frame starts with the dictionary.
- A frame must contain exactly one value; trailing bytes within a frame are an error.
- Decoders reject frames longer than their limit (implementations use 64 MiB).
- A stream that ends without the `0x00` marker is complete if it ends at a frame boundary.

---

## 7. Canonical form

The canonical form gives one byte sequence per JSON value, so that WirePack Dynamic bytes can be
hashed, signed, cached by content or compared. A canonical encoder:

1. writes the keys of every object in **UTF-8 byte order** (the same as Unicode code point order;
   not UTF-16 code unit order), whatever the order of the input. This order is used everywhere keys
   appear: objects, tables (the key order of the first row), table columns of keys present in only
   some rows (order of first appearance, with every row's keys sorted), and maps (§3.1);
2. writes a decimal whose value is an integer with magnitude at most 2^53 − 1 as that **integer**
   (`1.0` is `1`, `-0.0` is `0`). Larger integral decimals stay decimals, because a JavaScript
   number cannot tell them apart; integers given as integers stay integers whatever their size;
3. uses **no state from earlier messages** (no remembered column encodings); a shared key dictionary
   may be used, and then both sides must use the same dictionary;
4. otherwise follows §2.1 and §3 as usual.

Every implementation provides the canonical form: Rust, JavaScript, Kotlin, Swift and Dart for any value
of the language, and the WebAssembly build for JSON text and for JavaScript values without integral
numbers beyond 2^53 − 1 (JSON text cannot tell such a number from an integer, so the WebAssembly build
rejects it in canonical mode; the JavaScript build handles it).

Canonical bytes are ordinary WirePack Dynamic bytes: any decoder reads them. Decoding them gives
integral decimals back as integers (rule 2), and columns mixing integers and decimals as decimals
(§2.1). The canonical form covers single WirePack Dynamic messages; it does not cover WirePack
Stream frames.

