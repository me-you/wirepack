/// WirePack: adaptive binary serialization for Web APIs (Dart and Flutter). Produces the same bytes as the Rust implementation.
library wirepack;

export 'src/core.dart' show WirePackException, Writer, Reader, DecodeLimits;
export 'src/dynamic.dart' show WirePack, WirePackStream, StreamEncoder, StreamDecoder, streamNone;
export 'src/schema.dart'
    show
        Codec,
        IntCodec,
        BoolCodec,
        F64Codec,
        StringCodec,
        OptionalCodec,
        ListCodec,
        MessageCodec,
        FieldDef,
        field,
        optional,
        list,
        i32,
        i64,
        u32,
        u64,
        f64,
        boolCodec,
        stringCodec,
        deepEquals,
        deepHash,
        Schema,
        SchemaMessage,
        SchemaField,
        SchemaType,
        ScalarType,
        MessageType,
        OptionalType,
        ListType;
