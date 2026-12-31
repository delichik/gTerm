//! Shared character encoding layer for SSH, Telnet, and serial connections.
//!
//! [`Encoding`] is serialized as its stable kebab-case id. [`StreamDecoder`]
//! and [`StreamEncoder`] keep conversion state across chunks.

mod codec;

#[cfg(test)]
mod tests;

pub use codec::{StreamDecoder, StreamEncoder};

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Grouping used to order the encoding selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EncodingGroup {
    /// Unicode (UTF-8).
    Unicode,
    /// Chinese encodings.
    Chinese,
    /// Japanese encodings.
    Japanese,
    /// Korean encodings.
    Korean,
    /// ISO-8859 encodings.
    Iso8859,
    /// Windows code pages.
    Windows,
    /// OEM code pages.
    Oem,
    /// Other legacy encodings.
    Other,
}

impl EncodingGroup {
    /// Groups in selector order.
    pub const ALL: &'static [EncodingGroup] = &[
        EncodingGroup::Unicode,
        EncodingGroup::Chinese,
        EncodingGroup::Japanese,
        EncodingGroup::Korean,
        EncodingGroup::Iso8859,
        EncodingGroup::Windows,
        EncodingGroup::Oem,
        EncodingGroup::Other,
    ];

    /// Short human-readable group name.
    pub fn label(self) -> &'static str {
        match self {
            EncodingGroup::Unicode => "Unicode",
            EncodingGroup::Chinese => "Chinese",
            EncodingGroup::Japanese => "Japanese",
            EncodingGroup::Korean => "Korean",
            EncodingGroup::Iso8859 => "ISO-8859",
            EncodingGroup::Windows => "Windows",
            EncodingGroup::Oem => "OEM",
            EncodingGroup::Other => "Other",
        }
    }
}

/// Character encoding for terminal connections.
///
/// `Encoding` serializes to its canonical [`id`](Encoding::id) string and
/// deserializes from any id, label, or alias accepted by
/// [`from_id`](Encoding::from_id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Encoding {
    /// UTF-8. This is the default.
    #[default]
    Utf8,
    /// GB18030.
    Gb18030,
    /// GBK / CP936.
    Gbk,
    /// Big5 with HKSCS extensions.
    Big5,
    /// Shift_JIS / CP932.
    ShiftJis,
    /// EUC-JP.
    EucJp,
    /// ISO-2022-JP (stateful).
    Iso2022Jp,
    /// EUC-KR / CP949.
    EucKr,
    /// ISO-8859-1 (strict Latin-1: bytes map directly to U+0000..U+00FF).
    Iso8859_1,
    /// ISO-8859-2.
    Iso8859_2,
    /// ISO-8859-3.
    Iso8859_3,
    /// ISO-8859-4.
    Iso8859_4,
    /// ISO-8859-5.
    Iso8859_5,
    /// ISO-8859-6.
    Iso8859_6,
    /// ISO-8859-7.
    Iso8859_7,
    /// ISO-8859-8 (visual order).
    Iso8859_8,
    /// ISO-8859-8-I (logical order).
    Iso8859_8I,
    /// ISO-8859-9 (strict Latin-5; not the windows-1254 superset).
    Iso8859_9,
    /// ISO-8859-10.
    Iso8859_10,
    /// ISO-8859-13.
    Iso8859_13,
    /// ISO-8859-14.
    Iso8859_14,
    /// ISO-8859-15.
    Iso8859_15,
    /// ISO-8859-16.
    Iso8859_16,
    /// Windows-874 (Thai).
    Windows874,
    /// Windows-1250.
    Windows1250,
    /// Windows-1251.
    Windows1251,
    /// Windows-1252.
    Windows1252,
    /// Windows-1253.
    Windows1253,
    /// Windows-1254.
    Windows1254,
    /// Windows-1255.
    Windows1255,
    /// Windows-1256.
    Windows1256,
    /// Windows-1257.
    Windows1257,
    /// Windows-1258.
    Windows1258,
    /// OEM CP437.
    Cp437,
    /// OEM CP720.
    Cp720,
    /// OEM CP737.
    Cp737,
    /// OEM CP775.
    Cp775,
    /// OEM CP850.
    Cp850,
    /// OEM CP852.
    Cp852,
    /// OEM CP855.
    Cp855,
    /// OEM CP857 (some byte values are undefined).
    Cp857,
    /// OEM CP858.
    Cp858,
    /// OEM CP860.
    Cp860,
    /// OEM CP861.
    Cp861,
    /// OEM CP862.
    Cp862,
    /// OEM CP863.
    Cp863,
    /// OEM CP864 (some byte values are undefined).
    Cp864,
    /// OEM CP865.
    Cp865,
    /// OEM CP866.
    Cp866,
    /// OEM CP869.
    Cp869,
    /// IBM866 (encoding_rs).
    Ibm866,
    /// KOI8-R.
    Koi8R,
    /// KOI8-U.
    Koi8U,
    /// x-mac-cyrillic.
    XMacCyrillic,
    /// macintosh (Mac Roman).
    Macintosh,
    /// x-user-defined.
    XUserDefined,
}

impl Encoding {
    /// All encodings in selector order: Unicode, Chinese, Japanese, Korean,
    /// ISO-8859, Windows, OEM, Other.
    pub const ALL: &'static [Encoding] = &[
        Encoding::Utf8,
        Encoding::Gb18030,
        Encoding::Gbk,
        Encoding::Big5,
        Encoding::ShiftJis,
        Encoding::EucJp,
        Encoding::Iso2022Jp,
        Encoding::EucKr,
        Encoding::Iso8859_1,
        Encoding::Iso8859_2,
        Encoding::Iso8859_3,
        Encoding::Iso8859_4,
        Encoding::Iso8859_5,
        Encoding::Iso8859_6,
        Encoding::Iso8859_7,
        Encoding::Iso8859_8,
        Encoding::Iso8859_8I,
        Encoding::Iso8859_9,
        Encoding::Iso8859_10,
        Encoding::Iso8859_13,
        Encoding::Iso8859_14,
        Encoding::Iso8859_15,
        Encoding::Iso8859_16,
        Encoding::Windows874,
        Encoding::Windows1250,
        Encoding::Windows1251,
        Encoding::Windows1252,
        Encoding::Windows1253,
        Encoding::Windows1254,
        Encoding::Windows1255,
        Encoding::Windows1256,
        Encoding::Windows1257,
        Encoding::Windows1258,
        Encoding::Cp437,
        Encoding::Cp720,
        Encoding::Cp737,
        Encoding::Cp775,
        Encoding::Cp850,
        Encoding::Cp852,
        Encoding::Cp855,
        Encoding::Cp857,
        Encoding::Cp858,
        Encoding::Cp860,
        Encoding::Cp861,
        Encoding::Cp862,
        Encoding::Cp863,
        Encoding::Cp864,
        Encoding::Cp865,
        Encoding::Cp866,
        Encoding::Cp869,
        Encoding::Ibm866,
        Encoding::Koi8R,
        Encoding::Koi8U,
        Encoding::XMacCyrillic,
        Encoding::Macintosh,
        Encoding::XUserDefined,
    ];

    /// Stable lowercase kebab-case id.
    pub fn id(self) -> &'static str {
        match self {
            Encoding::Utf8 => "utf-8",
            Encoding::Gb18030 => "gb18030",
            Encoding::Gbk => "gbk",
            Encoding::Big5 => "big5",
            Encoding::ShiftJis => "shift-jis",
            Encoding::EucJp => "euc-jp",
            Encoding::Iso2022Jp => "iso-2022-jp",
            Encoding::EucKr => "euc-kr",
            Encoding::Iso8859_1 => "iso-8859-1",
            Encoding::Iso8859_2 => "iso-8859-2",
            Encoding::Iso8859_3 => "iso-8859-3",
            Encoding::Iso8859_4 => "iso-8859-4",
            Encoding::Iso8859_5 => "iso-8859-5",
            Encoding::Iso8859_6 => "iso-8859-6",
            Encoding::Iso8859_7 => "iso-8859-7",
            Encoding::Iso8859_8 => "iso-8859-8",
            Encoding::Iso8859_8I => "iso-8859-8-i",
            Encoding::Iso8859_9 => "iso-8859-9",
            Encoding::Iso8859_10 => "iso-8859-10",
            Encoding::Iso8859_13 => "iso-8859-13",
            Encoding::Iso8859_14 => "iso-8859-14",
            Encoding::Iso8859_15 => "iso-8859-15",
            Encoding::Iso8859_16 => "iso-8859-16",
            Encoding::Windows874 => "windows-874",
            Encoding::Windows1250 => "windows-1250",
            Encoding::Windows1251 => "windows-1251",
            Encoding::Windows1252 => "windows-1252",
            Encoding::Windows1253 => "windows-1253",
            Encoding::Windows1254 => "windows-1254",
            Encoding::Windows1255 => "windows-1255",
            Encoding::Windows1256 => "windows-1256",
            Encoding::Windows1257 => "windows-1257",
            Encoding::Windows1258 => "windows-1258",
            Encoding::Cp437 => "cp437",
            Encoding::Cp720 => "cp720",
            Encoding::Cp737 => "cp737",
            Encoding::Cp775 => "cp775",
            Encoding::Cp850 => "cp850",
            Encoding::Cp852 => "cp852",
            Encoding::Cp855 => "cp855",
            Encoding::Cp857 => "cp857",
            Encoding::Cp858 => "cp858",
            Encoding::Cp860 => "cp860",
            Encoding::Cp861 => "cp861",
            Encoding::Cp862 => "cp862",
            Encoding::Cp863 => "cp863",
            Encoding::Cp864 => "cp864",
            Encoding::Cp865 => "cp865",
            Encoding::Cp866 => "cp866",
            Encoding::Cp869 => "cp869",
            Encoding::Ibm866 => "ibm866",
            Encoding::Koi8R => "koi8-r",
            Encoding::Koi8U => "koi8-u",
            Encoding::XMacCyrillic => "x-mac-cyrillic",
            Encoding::Macintosh => "macintosh",
            Encoding::XUserDefined => "x-user-defined",
        }
    }

    /// Short human-readable label.
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Gb18030 => "GB18030",
            Encoding::Gbk => "GBK",
            Encoding::Big5 => "Big5",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::EucJp => "EUC-JP",
            Encoding::Iso2022Jp => "ISO-2022-JP",
            Encoding::EucKr => "EUC-KR",
            Encoding::Iso8859_1 => "ISO-8859-1",
            Encoding::Iso8859_2 => "ISO-8859-2",
            Encoding::Iso8859_3 => "ISO-8859-3",
            Encoding::Iso8859_4 => "ISO-8859-4",
            Encoding::Iso8859_5 => "ISO-8859-5",
            Encoding::Iso8859_6 => "ISO-8859-6",
            Encoding::Iso8859_7 => "ISO-8859-7",
            Encoding::Iso8859_8 => "ISO-8859-8",
            Encoding::Iso8859_8I => "ISO-8859-8-I",
            Encoding::Iso8859_9 => "ISO-8859-9",
            Encoding::Iso8859_10 => "ISO-8859-10",
            Encoding::Iso8859_13 => "ISO-8859-13",
            Encoding::Iso8859_14 => "ISO-8859-14",
            Encoding::Iso8859_15 => "ISO-8859-15",
            Encoding::Iso8859_16 => "ISO-8859-16",
            Encoding::Windows874 => "Windows-874",
            Encoding::Windows1250 => "Windows-1250",
            Encoding::Windows1251 => "Windows-1251",
            Encoding::Windows1252 => "Windows-1252",
            Encoding::Windows1253 => "Windows-1253",
            Encoding::Windows1254 => "Windows-1254",
            Encoding::Windows1255 => "Windows-1255",
            Encoding::Windows1256 => "Windows-1256",
            Encoding::Windows1257 => "Windows-1257",
            Encoding::Windows1258 => "Windows-1258",
            Encoding::Cp437 => "CP437",
            Encoding::Cp720 => "CP720",
            Encoding::Cp737 => "CP737",
            Encoding::Cp775 => "CP775",
            Encoding::Cp850 => "CP850",
            Encoding::Cp852 => "CP852",
            Encoding::Cp855 => "CP855",
            Encoding::Cp857 => "CP857",
            Encoding::Cp858 => "CP858",
            Encoding::Cp860 => "CP860",
            Encoding::Cp861 => "CP861",
            Encoding::Cp862 => "CP862",
            Encoding::Cp863 => "CP863",
            Encoding::Cp864 => "CP864",
            Encoding::Cp865 => "CP865",
            Encoding::Cp866 => "CP866",
            Encoding::Cp869 => "CP869",
            Encoding::Ibm866 => "IBM866",
            Encoding::Koi8R => "KOI8-R",
            Encoding::Koi8U => "KOI8-U",
            Encoding::XMacCyrillic => "Mac Cyrillic",
            Encoding::Macintosh => "Mac Roman",
            Encoding::XUserDefined => "x-user-defined",
        }
    }

    /// Selector group.
    pub fn group(self) -> EncodingGroup {
        match self {
            Encoding::Utf8 => EncodingGroup::Unicode,
            Encoding::Gb18030 | Encoding::Gbk | Encoding::Big5 => EncodingGroup::Chinese,
            Encoding::ShiftJis | Encoding::EucJp | Encoding::Iso2022Jp => EncodingGroup::Japanese,
            Encoding::EucKr => EncodingGroup::Korean,
            Encoding::Iso8859_1
            | Encoding::Iso8859_2
            | Encoding::Iso8859_3
            | Encoding::Iso8859_4
            | Encoding::Iso8859_5
            | Encoding::Iso8859_6
            | Encoding::Iso8859_7
            | Encoding::Iso8859_8
            | Encoding::Iso8859_8I
            | Encoding::Iso8859_9
            | Encoding::Iso8859_10
            | Encoding::Iso8859_13
            | Encoding::Iso8859_14
            | Encoding::Iso8859_15
            | Encoding::Iso8859_16 => EncodingGroup::Iso8859,
            Encoding::Windows874
            | Encoding::Windows1250
            | Encoding::Windows1251
            | Encoding::Windows1252
            | Encoding::Windows1253
            | Encoding::Windows1254
            | Encoding::Windows1255
            | Encoding::Windows1256
            | Encoding::Windows1257
            | Encoding::Windows1258 => EncodingGroup::Windows,
            Encoding::Cp437
            | Encoding::Cp720
            | Encoding::Cp737
            | Encoding::Cp775
            | Encoding::Cp850
            | Encoding::Cp852
            | Encoding::Cp855
            | Encoding::Cp857
            | Encoding::Cp858
            | Encoding::Cp860
            | Encoding::Cp861
            | Encoding::Cp862
            | Encoding::Cp863
            | Encoding::Cp864
            | Encoding::Cp865
            | Encoding::Cp866
            | Encoding::Cp869 => EncodingGroup::Oem,
            Encoding::Ibm866
            | Encoding::Koi8R
            | Encoding::Koi8U
            | Encoding::XMacCyrillic
            | Encoding::Macintosh
            | Encoding::XUserDefined => EncodingGroup::Other,
        }
    }

    /// Resolve an id, label, or common alias.
    ///
    /// Matching ignores ASCII case, `-`, `_`, and whitespace.
    pub fn from_id(id: &str) -> Option<Encoding> {
        let normalized = id
            .trim()
            .chars()
            .filter(|ch| *ch != '-' && *ch != '_' && !ch.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        match normalized.as_str() {
            "utf8" | "unicode" => Some(Encoding::Utf8),
            "gb18030" | "gb180302000" | "gb180302022" => Some(Encoding::Gb18030),
            "gbk" | "gb2312" | "gb231280" | "cp936" | "ms936" => Some(Encoding::Gbk),
            "big5" | "big5hkscs" | "hkscs" | "cp950" | "ms950" => Some(Encoding::Big5),
            "shiftjis" | "sjis" | "cp932" | "ms932" | "windows31j" => Some(Encoding::ShiftJis),
            "eucjp" | "ujis" => Some(Encoding::EucJp),
            "iso2022jp" => Some(Encoding::Iso2022Jp),
            "euckr" | "cp949" | "ms949" | "uhc" | "ksc5601" => Some(Encoding::EucKr),
            "iso88591" | "latin1" | "l1" | "cp28591" => Some(Encoding::Iso8859_1),
            "iso88592" | "latin2" | "l2" | "cp28592" => Some(Encoding::Iso8859_2),
            "iso88593" | "latin3" | "l3" | "cp28593" => Some(Encoding::Iso8859_3),
            "iso88594" | "latin4" | "l4" | "cp28594" => Some(Encoding::Iso8859_4),
            "iso88595" | "cyrillic" | "cp28595" => Some(Encoding::Iso8859_5),
            "iso88596" | "arabic" | "cp28596" => Some(Encoding::Iso8859_6),
            "iso88597" | "greek" | "greek8" | "cp28597" => Some(Encoding::Iso8859_7),
            "iso88598" | "hebrew" | "cp28598" => Some(Encoding::Iso8859_8),
            "iso88598i" | "hebrewlogical" | "cp38598" => Some(Encoding::Iso8859_8I),
            "iso88599" | "latin5" | "l5" | "cp28599" => Some(Encoding::Iso8859_9),
            "iso885910" | "latin6" | "l6" | "cp28600" => Some(Encoding::Iso8859_10),
            "iso885913" | "latin7" | "l7" | "cp28603" => Some(Encoding::Iso8859_13),
            "iso885914" | "latin8" | "l8" | "cp28604" => Some(Encoding::Iso8859_14),
            "iso885915" | "latin9" | "l9" | "cp28605" => Some(Encoding::Iso8859_15),
            "iso885916" | "latin10" | "l10" | "cp28606" => Some(Encoding::Iso8859_16),
            "windows874" | "cp874" | "ms874" | "tis620" | "iso885911" | "thai" => {
                Some(Encoding::Windows874)
            }
            "windows1250" | "cp1250" | "ms1250" | "win1250" => Some(Encoding::Windows1250),
            "windows1251" | "cp1251" | "ms1251" | "win1251" => Some(Encoding::Windows1251),
            "windows1252" | "cp1252" | "ms1252" | "win1252" => Some(Encoding::Windows1252),
            "windows1253" | "cp1253" | "ms1253" | "win1253" => Some(Encoding::Windows1253),
            "windows1254" | "cp1254" | "ms1254" | "win1254" => Some(Encoding::Windows1254),
            "windows1255" | "cp1255" | "ms1255" | "win1255" => Some(Encoding::Windows1255),
            "windows1256" | "cp1256" | "ms1256" | "win1256" => Some(Encoding::Windows1256),
            "windows1257" | "cp1257" | "ms1257" | "win1257" => Some(Encoding::Windows1257),
            "windows1258" | "cp1258" | "ms1258" | "win1258" => Some(Encoding::Windows1258),
            "cp437" | "ibm437" | "oem437" | "dos437" | "437" => Some(Encoding::Cp437),
            "cp720" | "ibm720" | "oem720" | "720" => Some(Encoding::Cp720),
            "cp737" | "ibm737" | "oem737" | "737" => Some(Encoding::Cp737),
            "cp775" | "ibm775" | "oem775" | "775" => Some(Encoding::Cp775),
            "cp850" | "ibm850" | "oem850" | "850" => Some(Encoding::Cp850),
            "cp852" | "ibm852" | "oem852" | "852" => Some(Encoding::Cp852),
            "cp855" | "ibm855" | "oem855" | "855" => Some(Encoding::Cp855),
            "cp857" | "ibm857" | "oem857" | "857" => Some(Encoding::Cp857),
            "cp858" | "ibm858" | "oem858" | "858" => Some(Encoding::Cp858),
            "cp860" | "ibm860" | "oem860" | "860" => Some(Encoding::Cp860),
            "cp861" | "ibm861" | "oem861" | "861" => Some(Encoding::Cp861),
            "cp862" | "ibm862" | "oem862" | "862" => Some(Encoding::Cp862),
            "cp863" | "ibm863" | "oem863" | "863" => Some(Encoding::Cp863),
            "cp864" | "ibm864" | "oem864" | "864" => Some(Encoding::Cp864),
            "cp865" | "ibm865" | "oem865" | "865" => Some(Encoding::Cp865),
            "cp866" | "oem866" | "866" => Some(Encoding::Cp866),
            "cp869" | "ibm869" | "oem869" | "869" => Some(Encoding::Cp869),
            "ibm866" => Some(Encoding::Ibm866),
            "koi8r" | "cp20866" => Some(Encoding::Koi8R),
            "koi8u" | "cp21866" => Some(Encoding::Koi8U),
            "xmaccyrillic" | "maccyrillic" | "cp10017" => Some(Encoding::XMacCyrillic),
            "macintosh" | "macroman" | "xmacroman" | "cp10000" | "mac" => Some(Encoding::Macintosh),
            "xuserdefined" => Some(Encoding::XUserDefined),
            _ => None,
        }
    }

    /// The encoding_rs backend, if this encoding is not Latin-1 or an OEM page.
    pub(crate) fn encoding_rs(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Encoding::Utf8 => Some(encoding_rs::UTF_8),
            Encoding::Gb18030 => Some(encoding_rs::GB18030),
            Encoding::Gbk => Some(encoding_rs::GBK),
            Encoding::Big5 => Some(encoding_rs::BIG5),
            Encoding::ShiftJis => Some(encoding_rs::SHIFT_JIS),
            Encoding::EucJp => Some(encoding_rs::EUC_JP),
            Encoding::Iso2022Jp => Some(encoding_rs::ISO_2022_JP),
            Encoding::EucKr => Some(encoding_rs::EUC_KR),
            Encoding::Iso8859_2 => Some(encoding_rs::ISO_8859_2),
            Encoding::Iso8859_3 => Some(encoding_rs::ISO_8859_3),
            Encoding::Iso8859_4 => Some(encoding_rs::ISO_8859_4),
            Encoding::Iso8859_5 => Some(encoding_rs::ISO_8859_5),
            Encoding::Iso8859_6 => Some(encoding_rs::ISO_8859_6),
            Encoding::Iso8859_7 => Some(encoding_rs::ISO_8859_7),
            Encoding::Iso8859_8 => Some(encoding_rs::ISO_8859_8),
            Encoding::Iso8859_8I => Some(encoding_rs::ISO_8859_8_I),
            Encoding::Iso8859_10 => Some(encoding_rs::ISO_8859_10),
            Encoding::Iso8859_13 => Some(encoding_rs::ISO_8859_13),
            Encoding::Iso8859_14 => Some(encoding_rs::ISO_8859_14),
            Encoding::Iso8859_15 => Some(encoding_rs::ISO_8859_15),
            Encoding::Iso8859_16 => Some(encoding_rs::ISO_8859_16),
            Encoding::Windows874 => Some(encoding_rs::WINDOWS_874),
            Encoding::Windows1250 => Some(encoding_rs::WINDOWS_1250),
            Encoding::Windows1251 => Some(encoding_rs::WINDOWS_1251),
            Encoding::Windows1252 => Some(encoding_rs::WINDOWS_1252),
            Encoding::Windows1253 => Some(encoding_rs::WINDOWS_1253),
            Encoding::Windows1254 => Some(encoding_rs::WINDOWS_1254),
            Encoding::Windows1255 => Some(encoding_rs::WINDOWS_1255),
            Encoding::Windows1256 => Some(encoding_rs::WINDOWS_1256),
            Encoding::Windows1257 => Some(encoding_rs::WINDOWS_1257),
            Encoding::Windows1258 => Some(encoding_rs::WINDOWS_1258),
            Encoding::Ibm866 => Some(encoding_rs::IBM866),
            Encoding::Koi8R => Some(encoding_rs::KOI8_R),
            Encoding::Koi8U => Some(encoding_rs::KOI8_U),
            Encoding::XMacCyrillic => Some(encoding_rs::X_MAC_CYRILLIC),
            Encoding::Macintosh => Some(encoding_rs::MACINTOSH),
            Encoding::XUserDefined => Some(encoding_rs::X_USER_DEFINED),
            Encoding::Iso8859_1
            | Encoding::Iso8859_9
            | Encoding::Cp437
            | Encoding::Cp720
            | Encoding::Cp737
            | Encoding::Cp775
            | Encoding::Cp850
            | Encoding::Cp852
            | Encoding::Cp855
            | Encoding::Cp857
            | Encoding::Cp858
            | Encoding::Cp860
            | Encoding::Cp861
            | Encoding::Cp862
            | Encoding::Cp863
            | Encoding::Cp864
            | Encoding::Cp865
            | Encoding::Cp866
            | Encoding::Cp869 => None,
        }
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.id())
    }
}

impl Serialize for Encoding {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for Encoding {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct EncodingVisitor;

        impl<'de> Visitor<'de> for EncodingVisitor {
            type Value = Encoding;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a yshell encoding id")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                Encoding::from_id(value)
                    .ok_or_else(|| de::Error::custom(format!("unknown encoding: {value}")))
            }
        }

        deserializer.deserialize_str(EncodingVisitor)
    }
}

/// Result of encoding a piece of text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EncodeOutcome {
    /// Bytes produced from the encodable characters.
    pub bytes: Vec<u8>,
    /// Unencodable characters that were skipped, in input order.
    pub unmappable: Vec<char>,
}
