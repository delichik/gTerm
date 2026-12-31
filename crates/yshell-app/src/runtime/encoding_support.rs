//! Host-side streaming character-set codec for remote terminal sessions.
//!
//! Remote transports (SSH, Telnet, serial) deliver raw bytes.  The terminal
//! parser always receives Unicode (UTF-8) bytes, so every remote session owns a
//! [`SessionCodec`] that keeps decoder/encoder state across reads and writes.
//! Local shells are Unicode native and never create a codec.

use std::fmt;

use yshell_encoding::{EncodeOutcome, Encoding, StreamDecoder, StreamEncoder};

/// Streaming decoder + encoder pair bound to one remote session.
///
/// The boxed stream types do not implement `Debug`, so this wrapper provides a
/// compact manual `Debug` (the runtime stores the codec inside `SessionRuntime`).
pub(crate) struct SessionCodec {
    encoding: Encoding,
    decoder: StreamDecoder,
    encoder: StreamEncoder,
    /// Decoder mirroring the *sent* input byte stream. The transcript log in
    /// text (`Sanitized`) mode needs the Unicode text that was transmitted, and
    /// re-decoding each write with a fresh decoder would break stateful
    /// encodings such as ISO-2022-JP. This decoder only feeds logging; it never
    /// touches the terminal parser or the output decoder.
    transcript_input_decoder: StreamDecoder,
}

impl fmt::Debug for SessionCodec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionCodec")
            .field("encoding", &self.encoding)
            .finish_non_exhaustive()
    }
}

impl SessionCodec {
    /// Builds a decoder/encoder pair for `encoding`.
    pub(crate) fn new(encoding: Encoding) -> Self {
        Self {
            encoding,
            decoder: StreamDecoder::new(encoding),
            encoder: StreamEncoder::new(encoding),
            transcript_input_decoder: StreamDecoder::new(encoding),
        }
    }

    /// The encoding currently bound to the codec.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// Switches both directions to `encoding` for subsequent bytes only.
    ///
    /// Decoder state from the previous encoding is discarded (a partial
    /// multi-byte sequence from the old stream must not leak into the new one);
    /// already displayed content is untouched.
    pub(crate) fn set_encoding(&mut self, encoding: Encoding) {
        if self.encoding == encoding {
            return;
        }
        self.encoding = encoding;
        // Rebuild the decoder from the *new* encoding: `reset_decoder` would
        // re-create it with the old `self.encoding`, so subsequent output would
        // still be decoded as the previous character set.
        self.decoder = StreamDecoder::new(encoding);
        self.transcript_input_decoder = StreamDecoder::new(encoding);
        self.encoder = StreamEncoder::new(encoding);
    }

    /// Decodes one raw output chunk, preserving state across chunks.
    pub(crate) fn decode(&mut self, bytes: &[u8]) -> String {
        self.decoder.decode(bytes)
    }

    /// Flushes a dangling multi-byte sequence at the end of the old stream.
    pub(crate) fn finish_decode(&mut self) -> String {
        self.decoder.finish()
    }

    /// Encodes user text for transmission. Unmappable characters are omitted
    /// from `bytes` and listed in `unmappable` so the caller can report them.
    pub(crate) fn encode(&mut self, text: &str) -> EncodeOutcome {
        self.encoder.encode(text)
    }

    /// Characters of `text` that the current encoding cannot represent.
    ///
    /// Uses a throw-away encoder so validation does not disturb the streaming
    /// encoder state used for the next real write.
    pub(crate) fn unmappable_chars(&self, text: &str) -> Vec<char> {
        StreamEncoder::new(self.encoding)
            .encode_once(text)
            .unmappable
    }

    /// Decodes input bytes as the transcript's Unicode text while keeping
    /// stream state across writes (for stateful encodings).
    pub(crate) fn decode_transcript_input(&mut self, bytes: &[u8]) -> String {
        self.transcript_input_decoder.decode(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_codec_round_trips_text() {
        let mut codec = SessionCodec::new(Encoding::Utf8);
        let outcome = codec.encode("hello 世界");
        assert!(outcome.unmappable.is_empty());
        assert_eq!(outcome.bytes, "hello 世界".as_bytes());
        assert_eq!(codec.decode(&outcome.bytes), "hello 世界");
    }

    #[test]
    fn decoder_state_survives_chunk_boundaries() {
        let mut codec = SessionCodec::new(Encoding::Utf8);
        let bytes = "中".as_bytes();
        assert_eq!(codec.decode(&bytes[..1]), "");
        assert_eq!(codec.decode(&bytes[1..]), "中");
    }

    #[test]
    fn switching_encoding_resets_pending_decoder_state() {
        let mut codec = SessionCodec::new(Encoding::Utf8);
        let bytes = "中".as_bytes();
        assert_eq!(codec.decode(&bytes[..1]), "");
        // Same encoding is a no-op: the pending lead byte stays pending.
        codec.set_encoding(Encoding::Utf8);
        assert_eq!(codec.decode(&bytes[1..]), "中");
        // Switching to a genuinely different encoding discards the pending
        // state and rebuilds the decoder from the new encoding.
        let pending = "中".as_bytes();
        assert_eq!(codec.decode(&pending[..1]), "");
        codec.set_encoding(Encoding::Gbk);
        assert_eq!(codec.encoding().id(), "gbk");
        // GBK bytes for "中" are D6 D0.
        assert_eq!(codec.decode(&[0xD6]), "");
        assert_eq!(codec.decode(&[0xD0]), "中");
    }

    #[test]
    fn switching_from_utf8_to_gbk_decodes_gbk_bytes_with_the_new_encoding() {
        let mut codec = SessionCodec::new(Encoding::Utf8);
        codec.set_encoding(Encoding::Gbk);
        let outcome = codec.encode("中文");
        assert!(outcome.unmappable.is_empty());
        assert_eq!(outcome.bytes, vec![0xD6, 0xD0, 0xCE, 0xC4]);
        assert_eq!(codec.decode(&outcome.bytes), "中文");
        assert_eq!(codec.decode(b"abc"), "abc");
    }

    #[test]
    fn unmappable_chars_uses_the_current_encoding_without_touching_encoder_state() {
        let mut codec = SessionCodec::new(Encoding::Gbk);
        assert!(codec.unmappable_chars("中文").is_empty());
        assert_eq!(codec.unmappable_chars("中😀"), vec!['😀']);
        // The streaming encoder still round-trips after validation.
        let outcome = codec.encode("中文");
        assert_eq!(outcome.bytes, vec![0xD6, 0xD0, 0xCE, 0xC4]);
        let mut shifted = SessionCodec::new(Encoding::ShiftJis);
        assert!(shifted.unmappable_chars("日本語").is_empty());
        let shifted_outcome = shifted.encode("日本語");
        assert_eq!(shifted.decode(&shifted_outcome.bytes), "日本語");
    }

    #[test]
    fn transcript_input_decoder_tracks_stateful_encoding_across_writes() {
        let mut codec = SessionCodec::new(Encoding::Iso2022Jp);
        let first = codec.encode("日本");
        let second = codec.encode("語");
        let mut logged = codec.decode_transcript_input(&first.bytes);
        logged.push_str(&codec.decode_transcript_input(&second.bytes));
        assert_eq!(logged, "日本語");
    }
}
