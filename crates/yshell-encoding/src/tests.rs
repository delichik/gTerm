use super::*;
use serde::de::value::{Error as DeError, StrDeserializer};
use serde::ser::{Impossible, Serializer};
use serde::{Deserialize, Serialize};

fn decode_all(encoding: Encoding, bytes: &[u8], chunk_size: usize) -> String {
    let mut decoder = StreamDecoder::new(encoding);
    let mut out = String::new();
    for chunk in bytes.chunks(chunk_size.max(1)) {
        out.push_str(&decoder.decode(chunk));
    }
    out.push_str(&decoder.finish());
    out
}

fn rs_encode(encoding: &'static encoding_rs::Encoding, text: &str) -> Vec<u8> {
    let (bytes, _, had_errors) = encoding.encode(text);
    assert!(!had_errors, "test text must be encodable");
    bytes.into_owned()
}

#[derive(Debug)]
struct TestSerError;

impl std::fmt::Display for TestSerError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("expected a string")
    }
}

impl std::error::Error for TestSerError {}

impl serde::ser::Error for TestSerError {
    fn custom<T: std::fmt::Display>(_msg: T) -> Self {
        TestSerError
    }
}

struct IdSerializer;

impl Serializer for IdSerializer {
    type Ok = String;
    type Error = TestSerError;
    type SerializeSeq = Impossible<String, TestSerError>;
    type SerializeTuple = Impossible<String, TestSerError>;
    type SerializeTupleStruct = Impossible<String, TestSerError>;
    type SerializeTupleVariant = Impossible<String, TestSerError>;
    type SerializeMap = Impossible<String, TestSerError>;
    type SerializeStruct = Impossible<String, TestSerError>;
    type SerializeStructVariant = Impossible<String, TestSerError>;

    fn serialize_bool(self, _value: bool) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_i8(self, _value: i8) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_i16(self, _value: i16) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_i32(self, _value: i32) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_i64(self, _value: i64) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_u8(self, _value: u8) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_u16(self, _value: u16) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_u32(self, _value: u32) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_u64(self, _value: u64) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_f32(self, _value: f32) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_f64(self, _value: f64) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_char(self, _value: char) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_str(self, value: &str) -> Result<String, TestSerError> {
        Ok(value.to_owned())
    }

    fn serialize_bytes(self, _value: &[u8]) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_none(self) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_some<T>(self, _value: &T) -> Result<String, TestSerError>
    where
        T: ?Sized + Serialize,
    {
        Err(TestSerError)
    }

    fn serialize_unit(self) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
    ) -> Result<String, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_newtype_struct<T>(
        self,
        _name: &'static str,
        _value: &T,
    ) -> Result<String, TestSerError>
    where
        T: ?Sized + Serialize,
    {
        Err(TestSerError)
    }

    fn serialize_newtype_variant<T>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _value: &T,
    ) -> Result<String, TestSerError>
    where
        T: ?Sized + Serialize,
    {
        Err(TestSerError)
    }

    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, TestSerError> {
        Err(TestSerError)
    }

    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, TestSerError> {
        Err(TestSerError)
    }
}

fn serialize_id(encoding: Encoding) -> String {
    encoding
        .serialize(IdSerializer)
        .expect("Encoding serializes to a string")
}

fn deserialize_id(value: &str) -> Result<Encoding, DeError> {
    Encoding::deserialize(StrDeserializer::<DeError>::new(value))
}

#[test]
fn all_encodings_are_unique_and_ordered_by_group() {
    let mut ids = std::collections::HashSet::new();
    let mut labels = std::collections::HashSet::new();
    for &encoding in Encoding::ALL {
        let id = encoding.id();
        let label = encoding.label();
        assert!(ids.insert(id), "duplicate id: {id}");
        assert!(labels.insert(label), "duplicate label: {label}");
    }
    assert_eq!(ids.len(), Encoding::ALL.len());
    assert_eq!(labels.len(), Encoding::ALL.len());

    let mut last_group = 0usize;
    for &encoding in Encoding::ALL {
        let group = encoding.group();
        let position = EncodingGroup::ALL
            .iter()
            .position(|candidate| *candidate == group)
            .expect("group must be in EncodingGroup::ALL");
        assert!(position >= last_group, "out of group order: {encoding}");
        last_group = position;
    }
}

#[test]
fn required_encodings_are_present() {
    let required = [
        "utf-8",
        "gb18030",
        "gbk",
        "big5",
        "shift-jis",
        "euc-jp",
        "iso-2022-jp",
        "euc-kr",
        "iso-8859-1",
        "iso-8859-2",
        "iso-8859-3",
        "iso-8859-4",
        "iso-8859-5",
        "iso-8859-6",
        "iso-8859-7",
        "iso-8859-8",
        "iso-8859-8-i",
        "iso-8859-9",
        "iso-8859-10",
        "iso-8859-13",
        "iso-8859-14",
        "iso-8859-15",
        "iso-8859-16",
        "windows-874",
        "windows-1250",
        "windows-1251",
        "windows-1252",
        "windows-1253",
        "windows-1254",
        "windows-1255",
        "windows-1256",
        "windows-1257",
        "windows-1258",
        "ibm866",
        "koi8-r",
        "koi8-u",
        "x-mac-cyrillic",
        "cp437",
        "cp737",
        "cp775",
        "cp850",
        "cp852",
        "cp855",
        "cp857",
        "cp860",
        "cp862",
        "cp863",
        "cp865",
        "cp866",
        "cp869",
    ];
    for id in required {
        assert!(Encoding::from_id(id).is_some(), "missing encoding: {id}");
    }
}

#[test]
fn ids_labels_aliases_and_serde_round_trip() {
    assert_eq!(Encoding::default(), Encoding::Utf8);
    assert_eq!(Encoding::Utf8.id(), "utf-8");
    assert_eq!(Encoding::Utf8.label(), "UTF-8");
    assert_eq!(Encoding::Utf8.group(), EncodingGroup::Unicode);
    assert_eq!(Encoding::Utf8.to_string(), "utf-8");

    for &encoding in Encoding::ALL {
        assert_eq!(Encoding::from_id(encoding.id()), Some(encoding));
        assert_eq!(Encoding::from_id(encoding.label()), Some(encoding));
        assert_eq!(encoding.to_string(), encoding.id());
        let serialized = serialize_id(encoding);
        assert_eq!(serialized, encoding.id());
        let deserialized = deserialize_id(&serialized).expect("canonical id must deserialize");
        assert_eq!(deserialized, encoding);
    }

    assert_eq!(Encoding::from_id(" UTF_8 "), Some(Encoding::Utf8));
    assert_eq!(Encoding::from_id("Shift_JIS"), Some(Encoding::ShiftJis));
    assert_eq!(Encoding::from_id("iso_8859_1"), Some(Encoding::Iso8859_1));
    assert_eq!(Encoding::from_id("LATIN1"), Some(Encoding::Iso8859_1));
    assert_eq!(
        Encoding::from_id("WINDOWS_1252"),
        Some(Encoding::Windows1252)
    );
    assert_eq!(Encoding::from_id("cp437"), Some(Encoding::Cp437));
    assert_eq!(Encoding::from_id("GB2312"), Some(Encoding::Gbk));
    assert_eq!(Encoding::from_id("x-mac-roman"), Some(Encoding::Macintosh));
    assert_eq!(
        Encoding::from_id("iso-8859-8-i"),
        Some(Encoding::Iso8859_8I)
    );
    assert_eq!(Encoding::from_id("not-an-encoding"), None);
    assert_eq!(Encoding::from_id(""), None);

    let decoded = deserialize_id("Shift_JIS").expect("aliases must deserialize");
    assert_eq!(decoded, Encoding::ShiftJis);
    assert_eq!(serialize_id(decoded), "shift-jis");
    assert!(deserialize_id("not-an-encoding").is_err());
    assert_eq!(
        deserialize_id("windows_1252").expect("case tolerant"),
        Encoding::Windows1252
    );
}

#[test]
fn utf8_multibyte_split_into_single_bytes_decodes_identically() {
    let text = "héllo 世界 😀";
    let bytes = text.as_bytes();
    assert_eq!(decode_all(Encoding::Utf8, bytes, bytes.len()), text);
    assert_eq!(decode_all(Encoding::Utf8, bytes, 1), text);
    assert_eq!(decode_all(Encoding::Utf8, bytes, 2), text);
    assert_eq!(decode_all(Encoding::Utf8, bytes, 3), text);
}

#[test]
fn gb18030_and_gbk_multibyte_split_into_single_bytes_decodes_identically() {
    let cases: [(Encoding, &'static encoding_rs::Encoding, &str); 2] = [
        (Encoding::Gb18030, encoding_rs::GB18030, "中文测试\u{1F600}"),
        (Encoding::Gbk, encoding_rs::GBK, "中文测试"),
    ];
    for (encoding, rs, text) in cases {
        let bytes = rs_encode(rs, text);
        assert!(bytes.len() > text.chars().count());
        assert_eq!(decode_all(encoding, bytes.as_slice(), 1), text);
        assert_eq!(decode_all(encoding, bytes.as_slice(), bytes.len()), text);
    }
}

#[test]
fn japanese_korean_and_iso2022jp_multibyte_split_into_single_bytes_decodes_identically() {
    let cases: [(Encoding, &'static encoding_rs::Encoding, &str); 4] = [
        (Encoding::ShiftJis, encoding_rs::SHIFT_JIS, "日本語テスト"),
        (Encoding::EucJp, encoding_rs::EUC_JP, "日本語テスト"),
        (
            Encoding::Iso2022Jp,
            encoding_rs::ISO_2022_JP,
            "日本語ABCかなカナ",
        ),
        (Encoding::EucKr, encoding_rs::EUC_KR, "한국어 테스트"),
    ];
    for (encoding, rs, text) in cases {
        let bytes = rs_encode(rs, text);
        assert_eq!(decode_all(encoding, bytes.as_slice(), 1), text);
        assert_eq!(decode_all(encoding, bytes.as_slice(), bytes.len()), text);
    }
}

#[test]
fn decoder_keeps_partial_state_between_calls() {
    let mut decoder = StreamDecoder::new(Encoding::Utf8);
    let bytes = "世界".as_bytes();
    assert_eq!(decoder.decode(&bytes[..2]), "");
    assert_eq!(decoder.decode(&bytes[2..4]), "世");
    assert_eq!(decoder.decode(&bytes[4..]), "界");
    assert_eq!(decoder.finish(), "");

    let bytes = rs_encode(encoding_rs::SHIFT_JIS, "日");
    assert_eq!(bytes.len(), 2);
    let mut decoder = StreamDecoder::new(Encoding::ShiftJis);
    assert_eq!(decoder.decode(&bytes[..1]), "");
    assert_eq!(decoder.decode(&bytes[1..]), "日");
    assert_eq!(decoder.finish(), "");

    let bytes = rs_encode(encoding_rs::GB18030, "😀");
    assert_eq!(bytes.len(), 4);
    let mut decoder = StreamDecoder::new(Encoding::Gb18030);
    assert_eq!(decoder.decode(&bytes[..2]), "");
    assert_eq!(decoder.decode(&bytes[2..]), "😀");
    assert_eq!(decoder.finish(), "");
}

#[test]
fn decoder_flushes_incomplete_sequences_and_resets_on_finish() {
    let mut decoder = StreamDecoder::new(Encoding::Utf8);
    assert_eq!(decoder.decode(&[0xE4]), "");
    assert_eq!(decoder.finish(), "\u{FFFD}");
    // finish() resets the decoder, so decoding can start a new stream.
    assert_eq!(decoder.decode(b"ok"), "ok");
    assert_eq!(decoder.finish(), "");
    assert_eq!(decoder.finish(), "");

    let mut decoder = StreamDecoder::new(Encoding::ShiftJis);
    assert_eq!(decoder.decode(&[0x82]), "");
    assert_eq!(decoder.finish(), "\u{FFFD}");
}

#[test]
fn reset_decoder_discards_pending_state() {
    let mut decoder = StreamDecoder::new(Encoding::Utf8);
    assert_eq!(decoder.decode(&[0xE4]), "");
    decoder.reset_decoder();
    assert_eq!(decoder.decode(b"ok"), "ok");
    assert_eq!(decoder.finish(), "");
}

#[test]
fn decoder_replaces_invalid_bytes_lossily() {
    let mut decoder = StreamDecoder::new(Encoding::Utf8);
    assert_eq!(decoder.decode(&[0xFF, b'a']), "\u{FFFD}a");
    assert_eq!(decoder.finish(), "");

    // OEM CP857 has undefined byte values; oem_cp maps them to '?' via from_u8_lossy.
    let mut decoder = StreamDecoder::new(Encoding::Cp857);
    assert_eq!(decoder.decode(&[0xD5, 0xE7, 0xF2]), "???");
    assert_eq!(decoder.finish(), "");
}

#[test]
fn iso_8859_1_is_strict_latin_1() {
    let bytes: Vec<u8> = (0u8..=255).collect();
    let decoded = decode_all(Encoding::Iso8859_1, bytes.as_slice(), bytes.len());
    let expected: String = (0u8..=255).map(char::from).collect();
    assert_eq!(decoded, expected);

    let mut decoder = StreamDecoder::new(Encoding::Iso8859_1);
    assert_eq!(decoder.decode(&[0x80]), "\u{80}");
    assert_eq!(decoder.finish(), "");

    let mut decoder = StreamDecoder::new(Encoding::Windows1252);
    assert_eq!(decoder.decode(&[0x80]), "€");
    assert_eq!(decoder.finish(), "");

    let mut encoder = StreamEncoder::new(Encoding::Iso8859_1);
    let encoded = encoder.encode(&decoded);
    assert!(encoded.unmappable.is_empty());
    assert_eq!(encoded.bytes, bytes);

    let mut encoder = StreamEncoder::new(Encoding::Iso8859_1);
    let encoded = encoder.encode("Aé€");
    assert_eq!(encoded.bytes, vec![0x41, 0xE9]);
    assert_eq!(encoded.unmappable, vec!['€']);
}

#[test]
fn iso_8859_9_is_strict_latin_5() {
    let mut decoder = StreamDecoder::new(Encoding::Iso8859_9);
    assert_eq!(decoder.decode(&[0x80]), "\u{80}");
    assert_eq!(
        decoder.decode(&[0xD0, 0xDD, 0xDE, 0xF0, 0xFD, 0xFE]),
        "\u{011E}\u{0130}\u{015E}\u{011F}\u{0131}\u{015F}"
    );
    assert_eq!(decoder.finish(), "");

    let mut encoder = StreamEncoder::new(Encoding::Iso8859_9);
    let encoded = encoder.encode("\u{011E}\u{0130}\u{015E}\u{011F}\u{0131}\u{015F}");
    assert_eq!(encoded.bytes, vec![0xD0, 0xDD, 0xDE, 0xF0, 0xFD, 0xFE]);
    assert!(encoded.unmappable.is_empty());

    let encoded = encoder.encode("\u{00D0}\u{00DD}\u{00DE}\u{00F0}\u{00FD}\u{00FE}€");
    assert!(encoded.bytes.is_empty());
    assert_eq!(
        encoded.unmappable,
        vec!['\u{00D0}', '\u{00DD}', '\u{00DE}', '\u{00F0}', '\u{00FD}', '\u{00FE}', '€']
    );
}

#[test]
fn utf8_encoder_writes_raw_bytes() {
    let text = "héllo 世界 😀";
    let mut encoder = StreamEncoder::new(Encoding::Utf8);
    let encoded = encoder.encode(text);
    assert_eq!(encoded.bytes, text.as_bytes().to_vec());
    assert!(encoded.unmappable.is_empty());

    let once = encoder.encode_once("again 世界");
    assert_eq!(once.bytes, "again 世界".as_bytes().to_vec());
    assert!(once.unmappable.is_empty());
    assert!(encoder.finish().is_empty());
    assert_eq!(encoder.encode("ok").bytes, b"ok".to_vec());
}

#[test]
fn encoder_skips_unmappable_characters_without_placeholders() {
    let mut encoder = StreamEncoder::new(Encoding::Gbk);
    let encoded = encoder.encode("A中😀B");
    assert_eq!(encoded.unmappable, vec!['😀']);
    assert_eq!(
        decode_all(Encoding::Gbk, encoded.bytes.as_slice(), encoded.bytes.len()),
        "A中B"
    );
    assert!(!encoded.bytes.contains(&b'?'));

    let mut encoder = StreamEncoder::new(Encoding::Windows1252);
    let encoded = encoder.encode("a€中b");
    assert_eq!(encoded.unmappable, vec!['中']);
    assert_eq!(encoded.bytes, vec![b'a', 0x80, b'b']);
    assert_eq!(
        decode_all(Encoding::Windows1252, encoded.bytes.as_slice(), 1),
        "a€b"
    );

    let mut encoder = StreamEncoder::new(Encoding::Cp437);
    let encoded = encoder.encode("Aé€B");
    assert_eq!(encoded.bytes, vec![0x41, 0x82, 0x42]);
    assert_eq!(encoded.unmappable, vec!['€']);

    let mut encoder = StreamEncoder::new(Encoding::Cp437);
    let encoded = encoder.encode("€€");
    assert_eq!(encoded.unmappable, vec!['€', '€']);
    assert!(encoded.bytes.is_empty());
}

#[test]
fn gb18030_encodes_four_byte_characters_and_gbk_skips_them() {
    let text = "中文😀";
    let mut encoder = StreamEncoder::new(Encoding::Gb18030);
    let encoded = encoder.encode(text);
    assert!(encoded.unmappable.is_empty());
    assert_eq!(
        decode_all(Encoding::Gb18030, encoded.bytes.as_slice(), 1),
        text
    );

    let mut encoder = StreamEncoder::new(Encoding::Gbk);
    let encoded = encoder.encode(text);
    assert_eq!(encoded.unmappable, vec!['😀']);
    assert_eq!(
        decode_all(Encoding::Gbk, encoded.bytes.as_slice(), 1),
        "中文"
    );

    let emoji = StreamEncoder::new(Encoding::Gb18030).encode_once("😀");
    assert!(emoji.unmappable.is_empty());
    assert_eq!(emoji.bytes.len(), 4);
}

#[test]
fn cp437_and_cp850_round_trip_every_byte() {
    for encoding in [Encoding::Cp437, Encoding::Cp850] {
        let bytes: Vec<u8> = (0u8..=255).collect();
        let text = decode_all(encoding, bytes.as_slice(), 1);
        assert_eq!(text.chars().count(), 256, "complete table for {encoding}");
        let mut encoder = StreamEncoder::new(encoding);
        let encoded = encoder.encode(&text);
        assert!(
            encoded.unmappable.is_empty(),
            "unmappable for {encoding}: {:?}",
            encoded.unmappable
        );
        assert_eq!(encoded.bytes, bytes, "round trip bytes for {encoding}");
    }
}

#[test]
fn iso_2022_jp_encoder_keeps_shift_state_across_calls() {
    let mut encoder = StreamEncoder::new(Encoding::Iso2022Jp);
    let first = encoder.encode("日本語");
    let second = encoder.encode("abc");
    assert!(first.unmappable.is_empty());
    assert!(second.unmappable.is_empty());
    assert!(first
        .bytes
        .windows(3)
        .any(|window| window == &b"\x1b$B"[..]));
    assert!(second
        .bytes
        .windows(3)
        .any(|window| window == &b"\x1b(B"[..]));

    let mut decoder = StreamDecoder::new(Encoding::Iso2022Jp);
    let mut decoded = decoder.decode(first.bytes.as_slice());
    decoded.push_str(&decoder.decode(second.bytes.as_slice()));
    decoded.push_str(&decoder.finish());
    assert_eq!(decoded, "日本語abc");
}

#[test]
fn iso_2022_jp_encoder_finish_flushes_to_ascii_and_resets() {
    let mut encoder = StreamEncoder::new(Encoding::Iso2022Jp);
    let body = encoder.encode("日本語");
    assert!(!body.bytes.ends_with(&[0x1B, b'(', b'B']));
    let tail = encoder.finish();
    assert_eq!(tail, vec![0x1B, b'(', b'B']);
    // finish() resets the encoder, so the next call starts in ASCII mode.
    let next = encoder.encode("abc");
    assert_eq!(next.bytes, vec![b'a', b'b', b'c']);

    let mut decoder = StreamDecoder::new(Encoding::Iso2022Jp);
    let mut decoded = decoder.decode(body.bytes.as_slice());
    decoded.push_str(&decoder.decode(tail.as_slice()));
    decoded.push_str(&decoder.finish());
    assert_eq!(decoded, "日本語");
}

#[test]
fn iso_2022_jp_lists_actual_control_characters_as_unmappable() {
    let mut encoder = StreamEncoder::new(Encoding::Iso2022Jp);
    let encoded = encoder.encode("日\u{1B}本😀語");
    assert_eq!(encoded.unmappable, vec!['\u{1B}', '😀']);
    let mut stream = encoded.bytes;
    stream.extend(encoder.finish());

    let mut decoder = StreamDecoder::new(Encoding::Iso2022Jp);
    let mut decoded = decoder.decode(stream.as_slice());
    decoded.push_str(&decoder.finish());
    assert_eq!(decoded, "日本語");
}

#[test]
fn iso_2022_jp_roman_and_mode_transitions_round_trip() {
    let text = "A\u{00A5}B\u{203E}C\\~D日本語\u{00A5}\u{203E}\\~E\u{1B}終";
    let expected = "A\u{00A5}B\u{203E}C\\~D日本語\u{00A5}\u{203E}\\~E終";
    let mut encoder = StreamEncoder::new(Encoding::Iso2022Jp);
    let encoded = encoder.encode(text);
    assert_eq!(encoded.unmappable, vec!['\u{1B}']);
    let mut stream = encoded.bytes;
    stream.extend(encoder.finish());

    let mut decoder = StreamDecoder::new(Encoding::Iso2022Jp);
    let mut decoded = decoder.decode(stream.as_slice());
    decoded.push_str(&decoder.finish());
    assert_eq!(decoded, expected);
    assert_eq!(
        decode_all(Encoding::Iso2022Jp, stream.as_slice(), 1),
        expected
    );
}

#[test]
fn encode_once_uses_a_fresh_complete_stream_without_touching_state() {
    let mut encoder = StreamEncoder::new(Encoding::Iso2022Jp);
    let first = encoder.encode("日本");
    let once = encoder.encode_once("abc");
    assert_eq!(once.bytes, vec![b'a', b'b', b'c']);
    assert!(once.unmappable.is_empty());

    // self stayed in JIS mode: the next encode starts with JIS bytes, not ESC $ B.
    let second = encoder.encode("語");
    assert!(!second.bytes.starts_with(&[0x1B]));

    let mut decoder = StreamDecoder::new(Encoding::Iso2022Jp);
    let mut decoded = decoder.decode(first.bytes.as_slice());
    decoded.push_str(&decoder.decode(second.bytes.as_slice()));
    decoded.push_str(&decoder.finish());
    assert_eq!(decoded, "日本語");

    let standalone = StreamEncoder::new(Encoding::Iso2022Jp).encode_once("日本語");
    assert!(standalone.unmappable.is_empty());
    assert!(standalone.bytes.ends_with(&[0x1B, b'(', b'B']));
    assert_eq!(
        decode_all(Encoding::Iso2022Jp, standalone.bytes.as_slice(), 1),
        "日本語"
    );
}
