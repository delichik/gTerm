//! Stateful decoders and encoders for the public API.

use encoding_rs::{CoderResult, EncoderResult};
use oem_cp::IncompleteCp;

use crate::{EncodeOutcome, Encoding};

/// OEM single-byte code pages backed by the `oem_cp` tables.
#[derive(Debug, Clone, Copy)]
enum OemPage {
    Cp437,
    Cp720,
    Cp737,
    Cp775,
    Cp850,
    Cp852,
    Cp855,
    Cp857,
    Cp858,
    Cp860,
    Cp861,
    Cp862,
    Cp863,
    Cp864,
    Cp865,
    Cp866,
    Cp869,
}

impl OemPage {
    fn decode_byte(self, byte: u8) -> char {
        match self {
            OemPage::Cp437 => char::from(oem_cp::Cp437::from_u8_lossy(byte)),
            OemPage::Cp720 => char::from(oem_cp::Cp720::from_u8_lossy(byte)),
            OemPage::Cp737 => char::from(oem_cp::Cp737::from_u8_lossy(byte)),
            OemPage::Cp775 => char::from(oem_cp::Cp775::from_u8_lossy(byte)),
            OemPage::Cp850 => char::from(oem_cp::Cp850::from_u8_lossy(byte)),
            OemPage::Cp852 => char::from(oem_cp::Cp852::from_u8_lossy(byte)),
            OemPage::Cp855 => char::from(oem_cp::Cp855::from_u8_lossy(byte)),
            OemPage::Cp857 => char::from(oem_cp::Cp857::from_u8_lossy(byte)),
            OemPage::Cp858 => char::from(oem_cp::Cp858::from_u8_lossy(byte)),
            OemPage::Cp860 => char::from(oem_cp::Cp860::from_u8_lossy(byte)),
            OemPage::Cp861 => char::from(oem_cp::Cp861::from_u8_lossy(byte)),
            OemPage::Cp862 => char::from(oem_cp::Cp862::from_u8_lossy(byte)),
            OemPage::Cp863 => char::from(oem_cp::Cp863::from_u8_lossy(byte)),
            OemPage::Cp864 => char::from(oem_cp::Cp864::from_u8_lossy(byte)),
            OemPage::Cp865 => char::from(oem_cp::Cp865::from_u8_lossy(byte)),
            OemPage::Cp866 => char::from(oem_cp::Cp866::from_u8_lossy(byte)),
            OemPage::Cp869 => char::from(oem_cp::Cp869::from_u8_lossy(byte)),
        }
    }

    fn encode_char(self, ch: char) -> Option<u8> {
        match self {
            OemPage::Cp437 => oem_cp::Cp437::try_from(ch).ok().map(u8::from),
            OemPage::Cp720 => oem_cp::Cp720::try_from(ch).ok().map(u8::from),
            OemPage::Cp737 => oem_cp::Cp737::try_from(ch).ok().map(u8::from),
            OemPage::Cp775 => oem_cp::Cp775::try_from(ch).ok().map(u8::from),
            OemPage::Cp850 => oem_cp::Cp850::try_from(ch).ok().map(u8::from),
            OemPage::Cp852 => oem_cp::Cp852::try_from(ch).ok().map(u8::from),
            OemPage::Cp855 => oem_cp::Cp855::try_from(ch).ok().map(u8::from),
            OemPage::Cp857 => oem_cp::Cp857::try_from(ch).ok().map(u8::from),
            OemPage::Cp858 => oem_cp::Cp858::try_from(ch).ok().map(u8::from),
            OemPage::Cp860 => oem_cp::Cp860::try_from(ch).ok().map(u8::from),
            OemPage::Cp861 => oem_cp::Cp861::try_from(ch).ok().map(u8::from),
            OemPage::Cp862 => oem_cp::Cp862::try_from(ch).ok().map(u8::from),
            OemPage::Cp863 => oem_cp::Cp863::try_from(ch).ok().map(u8::from),
            OemPage::Cp864 => oem_cp::Cp864::try_from(ch).ok().map(u8::from),
            OemPage::Cp865 => oem_cp::Cp865::try_from(ch).ok().map(u8::from),
            OemPage::Cp866 => oem_cp::Cp866::try_from(ch).ok().map(u8::from),
            OemPage::Cp869 => oem_cp::Cp869::try_from(ch).ok().map(u8::from),
        }
    }
}

fn oem_page_for(encoding: Encoding) -> Option<OemPage> {
    match encoding {
        Encoding::Cp437 => Some(OemPage::Cp437),
        Encoding::Cp720 => Some(OemPage::Cp720),
        Encoding::Cp737 => Some(OemPage::Cp737),
        Encoding::Cp775 => Some(OemPage::Cp775),
        Encoding::Cp850 => Some(OemPage::Cp850),
        Encoding::Cp852 => Some(OemPage::Cp852),
        Encoding::Cp855 => Some(OemPage::Cp855),
        Encoding::Cp857 => Some(OemPage::Cp857),
        Encoding::Cp858 => Some(OemPage::Cp858),
        Encoding::Cp860 => Some(OemPage::Cp860),
        Encoding::Cp861 => Some(OemPage::Cp861),
        Encoding::Cp862 => Some(OemPage::Cp862),
        Encoding::Cp863 => Some(OemPage::Cp863),
        Encoding::Cp864 => Some(OemPage::Cp864),
        Encoding::Cp865 => Some(OemPage::Cp865),
        Encoding::Cp866 => Some(OemPage::Cp866),
        Encoding::Cp869 => Some(OemPage::Cp869),
        _ => None,
    }
}

enum DecoderInner {
    EncodingRs(encoding_rs::Decoder),
    Oem(OemPage),
    Latin1,
    Latin5,
}

/// Incremental decoder that keeps conversion state across chunks.
///
/// `encoding_rs` decoders use lossy replacement (U+FFFD). OEM pages use the
/// `oem_cp` tables and map undefined bytes to `'?'` via `from_u8_lossy`.
pub struct StreamDecoder {
    encoding: Encoding,
    inner: DecoderInner,
}

impl StreamDecoder {
    /// Create a decoder for `encoding`.
    ///
    /// `encoding_rs` decoders do not sniff or strip BOMs; BOM bytes decode as data.
    pub fn new(encoding: Encoding) -> Self {
        let inner = if let Some(page) = oem_page_for(encoding) {
            DecoderInner::Oem(page)
        } else if encoding == Encoding::Iso8859_1 {
            DecoderInner::Latin1
        } else if encoding == Encoding::Iso8859_9 {
            DecoderInner::Latin5
        } else {
            let rs = encoding.encoding_rs().expect("encoding_rs-backed encoding");
            DecoderInner::EncodingRs(rs.new_decoder_without_bom_handling())
        };
        Self { encoding, inner }
    }

    /// Decode the next chunk. A partial trailing sequence is kept for the next call.
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        match &mut self.inner {
            DecoderInner::EncodingRs(decoder) => decode_with_decoder(decoder, bytes),
            DecoderInner::Oem(page) => {
                let page = *page;
                bytes
                    .iter()
                    .copied()
                    .map(|byte| page.decode_byte(byte))
                    .collect()
            }
            DecoderInner::Latin1 => bytes.iter().copied().map(char::from).collect(),
            DecoderInner::Latin5 => bytes.iter().copied().map(decode_iso8859_9).collect(),
        }
    }

    /// Flush pending state at end of stream, then reset the decoder.
    ///
    /// An incomplete trailing sequence is emitted as U+FFFD by `encoding_rs`.
    pub fn finish(&mut self) -> String {
        let out = match &mut self.inner {
            DecoderInner::EncodingRs(decoder) => finish_decoder(decoder),
            DecoderInner::Oem(_) | DecoderInner::Latin1 | DecoderInner::Latin5 => String::new(),
        };
        self.reset_decoder();
        out
    }

    /// Discard pending bytes and state, starting a new stream.
    pub fn reset_decoder(&mut self) {
        *self = Self::new(self.encoding);
    }
}

fn decode_with_decoder(decoder: &mut encoding_rs::Decoder, bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut rest = bytes;
    let mut extra = 0usize;
    while !rest.is_empty() {
        let capacity = decoder
            .max_utf8_buffer_length(rest.len())
            .unwrap_or_else(|| rest.len().saturating_mul(3).saturating_add(8))
            .saturating_add(extra)
            .max(4);
        out.reserve(capacity);
        let (result, read, _replaced) = decoder.decode_to_string(rest, &mut out, false);
        rest = &rest[read..];
        match result {
            CoderResult::InputEmpty => break,
            CoderResult::OutputFull => {
                if read == 0 {
                    extra = extra.saturating_add(capacity.max(8));
                }
            }
        }
    }
    out
}

fn finish_decoder(decoder: &mut encoding_rs::Decoder) -> String {
    let mut out = String::new();
    let mut extra = 0usize;
    loop {
        let capacity = decoder
            .max_utf8_buffer_length(0)
            .unwrap_or(16)
            .saturating_add(extra)
            .max(16);
        out.reserve(capacity);
        let (result, _read, _replaced) = decoder.decode_to_string(b"", &mut out, true);
        match result {
            CoderResult::InputEmpty => break,
            CoderResult::OutputFull => {
                extra = extra.saturating_add(capacity.max(8));
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Iso2022JpMode {
    #[default]
    Ascii,
    Roman,
    Jis0208,
}

#[derive(Debug, Clone, Copy)]
enum Iso2022JpChar {
    Ascii(u8),
    Roman(u8),
    Jis(u8, u8),
}

fn map_iso2022jp_char(ch: char) -> Option<Iso2022JpChar> {
    if ch.is_ascii() {
        let byte = u8::try_from(u32::from(ch)).ok()?;
        if matches!(byte, 0x0E | 0x0F | 0x1B) {
            return None;
        }
        return Some(Iso2022JpChar::Ascii(byte));
    }
    match ch {
        '\u{00A5}' => return Some(Iso2022JpChar::Roman(0x5C)),
        '\u{203E}' => return Some(Iso2022JpChar::Roman(0x7E)),
        _ => {}
    }
    let mut src = [0u8; 4];
    let utf8 = ch.encode_utf8(&mut src);
    let mut encoder = encoding_rs::ISO_2022_JP.new_encoder();
    let mut out = [0u8; 16];
    let (result, read, written) =
        encoder.encode_from_utf8_without_replacement(utf8, &mut out, false);
    if !matches!(result, EncoderResult::InputEmpty) || read != utf8.len() {
        return None;
    }
    match &out[..written] {
        [0x1B, b'$', b'B', lead, trail] => Some(Iso2022JpChar::Jis(*lead, *trail)),
        [0x1B, b'(', b'J', byte] => Some(Iso2022JpChar::Roman(*byte)),
        [byte] if *byte <= 0x7F => Some(Iso2022JpChar::Ascii(*byte)),
        _ => None,
    }
}

#[derive(Debug, Default)]
struct Iso2022JpEncoder {
    mode: Iso2022JpMode,
}

impl Iso2022JpEncoder {
    /// Encode with state retained across calls. Unmappable characters are
    /// skipped without changing mode, so no redundant escape pairs appear.
    fn encode(&mut self, text: &str, finish: bool) -> EncodeOutcome {
        let mut bytes = Vec::with_capacity(text.len());
        let mut unmappable = Vec::new();
        for ch in text.chars() {
            let Some(encoded) = map_iso2022jp_char(ch) else {
                unmappable.push(ch);
                continue;
            };
            match encoded {
                Iso2022JpChar::Ascii(byte) => {
                    if self.mode == Iso2022JpMode::Roman && byte != b'\\' && byte != b'~' {
                        bytes.push(byte);
                    } else {
                        if self.mode != Iso2022JpMode::Ascii {
                            bytes.extend_from_slice(b"\x1b(B");
                            self.mode = Iso2022JpMode::Ascii;
                        }
                        bytes.push(byte);
                    }
                }
                Iso2022JpChar::Roman(byte) => {
                    if self.mode != Iso2022JpMode::Roman {
                        bytes.extend_from_slice(b"\x1b(J");
                        self.mode = Iso2022JpMode::Roman;
                    }
                    bytes.push(byte);
                }
                Iso2022JpChar::Jis(lead, trail) => {
                    if self.mode != Iso2022JpMode::Jis0208 {
                        bytes.extend_from_slice(b"\x1b$B");
                        self.mode = Iso2022JpMode::Jis0208;
                    }
                    bytes.push(lead);
                    bytes.push(trail);
                }
            }
        }
        if finish {
            bytes.extend_from_slice(&self.finish());
        }
        EncodeOutcome { bytes, unmappable }
    }

    fn finish(&mut self) -> Vec<u8> {
        if self.mode == Iso2022JpMode::Ascii {
            Vec::new()
        } else {
            self.mode = Iso2022JpMode::Ascii;
            b"\x1b(B".to_vec()
        }
    }
}

enum EncoderInner {
    Utf8,
    Latin1,
    Latin5,
    Oem(OemPage),
    Iso2022Jp(Iso2022JpEncoder),
    EncodingRs(encoding_rs::Encoder),
}

/// Incremental encoder that keeps conversion state across chunks.
///
/// Encodable characters are written to [`EncodeOutcome::bytes`]; unencodable
/// characters are skipped and listed in [`EncodeOutcome::unmappable`] in input
/// order. No placeholder bytes are emitted.
pub struct StreamEncoder {
    encoding: Encoding,
    inner: EncoderInner,
}

impl StreamEncoder {
    /// Create an encoder for `encoding`.
    pub fn new(encoding: Encoding) -> Self {
        let inner = if let Some(page) = oem_page_for(encoding) {
            EncoderInner::Oem(page)
        } else if encoding == Encoding::Iso8859_1 {
            EncoderInner::Latin1
        } else if encoding == Encoding::Iso8859_9 {
            EncoderInner::Latin5
        } else if encoding == Encoding::Utf8 {
            EncoderInner::Utf8
        } else if encoding == Encoding::Iso2022Jp {
            EncoderInner::Iso2022Jp(Iso2022JpEncoder::default())
        } else {
            let rs = encoding.encoding_rs().expect("encoding_rs-backed encoding");
            EncoderInner::EncodingRs(rs.new_encoder())
        };
        Self { encoding, inner }
    }

    /// Encode the next chunk, preserving encoder state between calls.
    pub fn encode(&mut self, text: &str) -> EncodeOutcome {
        match &mut self.inner {
            EncoderInner::Utf8 => EncodeOutcome {
                bytes: text.as_bytes().to_vec(),
                unmappable: Vec::new(),
            },
            EncoderInner::Latin1 => encode_latin1(text),
            EncoderInner::Latin5 => encode_iso8859_9_text(text),
            EncoderInner::Oem(page) => encode_oem(*page, text),
            EncoderInner::Iso2022Jp(encoder) => encoder.encode(text, false),
            EncoderInner::EncodingRs(encoder) => encode_with_encoder(encoder, text, false),
        }
    }

    /// Encode a complete string from a fresh state without changing `self`.
    ///
    /// For ISO-2022-JP the returned bytes are a complete stream ending back in
    /// ASCII mode. Streaming state in `self` is left untouched.
    pub fn encode_once(&self, text: &str) -> EncodeOutcome {
        match &self.inner {
            EncoderInner::Utf8 => EncodeOutcome {
                bytes: text.as_bytes().to_vec(),
                unmappable: Vec::new(),
            },
            EncoderInner::Latin1 => encode_latin1(text),
            EncoderInner::Latin5 => encode_iso8859_9_text(text),
            EncoderInner::Oem(page) => encode_oem(*page, text),
            EncoderInner::Iso2022Jp(_) => Iso2022JpEncoder::default().encode(text, true),
            EncoderInner::EncodingRs(encoder) => {
                let mut fresh = encoder.encoding().new_encoder();
                encode_with_encoder(&mut fresh, text, true)
            }
        }
    }

    /// Finish the current stream and reset the encoder.
    ///
    /// Pending state (for example the ISO-2022-JP shift back to ASCII) is
    /// flushed into the returned bytes. Encoding again after `finish` starts a
    /// new stream.
    pub fn finish(&mut self) -> Vec<u8> {
        let bytes = match &mut self.inner {
            EncoderInner::EncodingRs(encoder) => flush_encoder(encoder),
            EncoderInner::Iso2022Jp(encoder) => encoder.finish(),
            EncoderInner::Utf8
            | EncoderInner::Latin1
            | EncoderInner::Latin5
            | EncoderInner::Oem(_) => Vec::new(),
        };
        *self = Self::new(self.encoding);
        bytes
    }
}

fn encode_latin1(text: &str) -> EncodeOutcome {
    let mut bytes = Vec::with_capacity(text.len());
    let mut unmappable = Vec::new();
    for ch in text.chars() {
        match u8::try_from(u32::from(ch)) {
            Ok(byte) => bytes.push(byte),
            Err(_) => unmappable.push(ch),
        }
    }
    EncodeOutcome { bytes, unmappable }
}

fn encode_oem(page: OemPage, text: &str) -> EncodeOutcome {
    let mut bytes = Vec::with_capacity(text.len());
    let mut unmappable = Vec::new();
    for ch in text.chars() {
        match page.encode_char(ch) {
            Some(byte) => bytes.push(byte),
            None => unmappable.push(ch),
        }
    }
    EncodeOutcome { bytes, unmappable }
}

fn decode_iso8859_9(byte: u8) -> char {
    match byte {
        0xD0 => '\u{011E}',
        0xDD => '\u{0130}',
        0xDE => '\u{015E}',
        0xF0 => '\u{011F}',
        0xFD => '\u{0131}',
        0xFE => '\u{015F}',
        other => char::from(other),
    }
}

fn encode_iso8859_9(ch: char) -> Option<u8> {
    match ch {
        '\u{011E}' => Some(0xD0),
        '\u{0130}' => Some(0xDD),
        '\u{015E}' => Some(0xDE),
        '\u{011F}' => Some(0xF0),
        '\u{0131}' => Some(0xFD),
        '\u{015F}' => Some(0xFE),
        _ => {
            let code = u32::from(ch);
            if code <= 0xFF && !matches!(code, 0xD0 | 0xDD | 0xDE | 0xF0 | 0xFD | 0xFE) {
                u8::try_from(code).ok()
            } else {
                None
            }
        }
    }
}

fn encode_iso8859_9_text(text: &str) -> EncodeOutcome {
    let mut bytes = Vec::with_capacity(text.len());
    let mut unmappable = Vec::new();
    for ch in text.chars() {
        match encode_iso8859_9(ch) {
            Some(byte) => bytes.push(byte),
            None => unmappable.push(ch),
        }
    }
    EncodeOutcome { bytes, unmappable }
}

fn encode_with_encoder(
    encoder: &mut encoding_rs::Encoder,
    text: &str,
    finish: bool,
) -> EncodeOutcome {
    let mut bytes = Vec::new();
    let mut unmappable = Vec::new();
    let mut rest = text;
    let mut extra = 0usize;
    while !rest.is_empty() {
        let capacity = encoder
            .max_buffer_length_from_utf8_without_replacement(rest.len())
            .unwrap_or_else(|| rest.len().saturating_mul(4).saturating_add(16))
            .saturating_add(extra)
            .max(8);
        let mut buffer = vec![0u8; capacity];
        let (result, read, written) =
            encoder.encode_from_utf8_without_replacement(rest, &mut buffer, false);
        bytes.extend_from_slice(&buffer[..written]);
        match result {
            EncoderResult::InputEmpty => break,
            EncoderResult::OutputFull => {
                if read == 0 {
                    extra = extra.saturating_add(capacity.max(8));
                }
                rest = &rest[read..];
            }
            EncoderResult::Unmappable(reported) => {
                let skipped = rest
                    .get(..read)
                    .and_then(|consumed| consumed.chars().last())
                    .unwrap_or(reported);
                unmappable.push(skipped);
                rest = &rest[read..];
                if read == 0 {
                    break;
                }
            }
        }
    }
    if finish {
        bytes.extend_from_slice(&flush_encoder(encoder));
    }
    EncodeOutcome { bytes, unmappable }
}

fn flush_encoder(encoder: &mut encoding_rs::Encoder) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut buffer = vec![0u8; 64];
    loop {
        let (result, _read, written) =
            encoder.encode_from_utf8_without_replacement("", &mut buffer, true);
        bytes.extend_from_slice(&buffer[..written]);
        match result {
            EncoderResult::InputEmpty => break,
            EncoderResult::OutputFull => {
                let next = buffer.len().saturating_mul(2);
                if next == buffer.len() {
                    break;
                }
                buffer.resize(next, 0);
            }
            // No input remains at end of stream, so this cannot happen in practice.
            EncoderResult::Unmappable(_) => break,
        }
    }
    bytes
}
