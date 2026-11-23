use crate::prelude::{Error, Result};
use anyhow::{anyhow};
use crate::vendor::csvparser::reader::Reader;
use crate::vendor::csvparser::writer::Writer;
use crate::vendor::csvparser::rec_parse::RecParse;

// ---- errors ------------------------------------------------------------------------------------

pub(super) fn io_eof() -> Error {
    Error::new(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "EOF"))
}

/// NewReader returns a new Reader that reads from r.
pub fn new_reader(input: Vec<u8>) -> Reader {
    Reader {
        comma: ',',
        comment: '\0',
        quote: Some('"'),
        quote_escape: '"',
        input,
        pos: 0,
    }
}

/// NewWriter returns a new Writer that appends to `out`.
pub fn new_writer<'a>(out: &'a mut Vec<u8>) -> Writer<'a> {
    Writer { comma: ',', quote: '"', quote_escape: '"', always_quote: false, out }
}

/// utf8.DecodeRune of the first rune of `b`: (RuneError, 0) for an empty slice, (RuneError, 1) for an invalid sequence.
pub(super) fn decode_rune(bytes: &[u8]) -> (u32, usize) {
    let Some(&first) = bytes.first() else { return (0xFFFD, 0) };
    let n = match first {
        0..=0x7F => return (first as u32, 1),
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (0xFFFD, 1),
    };
    match bytes.get(..n).and_then(|text| std::str::from_utf8(text).ok()).and_then(|text| text.chars().next()) {
        Some(character) => (character as u32, n),
        None => (0xFFFD, 1),
    }
}

pub(super) fn next_rune(bytes: &[u8]) -> u32 {
    decode_rune(bytes).0
}

pub(super) fn length_nl(bytes: &[u8]) -> usize {
    (bytes.last() == Some(&b'\n')) as usize
}

pub(super) fn rune_len(character: char) -> usize {
    character.len_utf8()
}

// validDelim: not NUL, quote, CR, LF or an invalid rune
pub(super) fn valid_delim(character: char) -> bool {
    character != '\0' && character != '"' && character != '\r' && character != '\n' && character != '\u{FFFD}'
}

// bytes.IndexAny(line, chars)
pub(super) fn index_any(line: &[u8], chars: &[char]) -> Option<usize> {
    let mut i = 0;
    while i < line.len() {
        let (rune, n) = decode_rune(&line[i..]);
        if chars.iter().any(|character| *character as u32 == rune) {
            return Some(i);
        }
        i += n.max(1);
    }
    None
}

// bytes.IndexRune(line, c)
pub(super) fn index_rune(line: &[u8], character: char) -> Option<usize> {
    index_any(line, &[character])
}

// utf8.EncodeRune of a rune read by nextRune (RuneError for an invalid sequence)
pub(super) fn encode_rune(rune: u32) -> Vec<u8> {
    char::from_u32(rune).unwrap_or('\u{FFFD}').to_string().into_bytes()
}

// the fields of the record: slices of the record buffer at the recorded end indexes
pub(super) fn record_fields(state: &RecParse) -> Vec<String> {
    let mut out = Vec::with_capacity(state.idx.len());
    let mut pre = 0;
    for &i in &state.idx {
        out.push(String::from_utf8_lossy(&state.buf[pre..i]).into_owned());
        pre = i;
    }
    out
}
