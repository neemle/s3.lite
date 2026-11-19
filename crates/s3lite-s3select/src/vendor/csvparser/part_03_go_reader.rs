// Line by line port of Reader.readRecord / readLine of csvparser v1.0.0 (reader.go): the parser works on
// bytes and runes the way the Go one does, so the quote / escape / comment / line ending rules, the errors (text, line and
// column) and the empty-input behaviour are the same as the real library's. DOS-83.
use anyhow::{anyhow, Error, Result};
use std::io::BufRead;
use super::*;

/// utf8.DecodeRune of the first rune of `b`: (RuneError, 0) for an empty slice, (RuneError, 1) for an invalid sequence.
fn decode_rune(bytes: &[u8]) -> (u32, usize) {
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

fn next_rune(bytes: &[u8]) -> u32 {
    decode_rune(bytes).0
}

fn length_nl(bytes: &[u8]) -> usize {
    (bytes.last() == Some(&b'\n')) as usize
}

fn rune_len(character: char) -> usize {
    character.len_utf8()
}

// validDelim: not NUL, quote, CR, LF or an invalid rune
fn valid_delim(character: char) -> bool {
    character != '\0' && character != '"' && character != '\r' && character != '\n' && character != '\u{FFFD}'
}

// bytes.IndexAny(line, chars)
fn index_any(line: &[u8], chars: &[char]) -> Option<usize> {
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
fn index_rune(line: &[u8], character: char) -> Option<usize> {
    index_any(line, &[character])
}

// the state of one record while it is parsed: the current line (read position `pos`) and the record under construction
struct RecParse {
    line: Vec<u8>,
    pos: usize,
    err_read: Option<Error>,
    buf: Vec<u8>,
    idx: Vec<usize>,
}

impl Reader {
    /// readLine reads the next line; at the end of the input without data an io.EOF error, a partial last line is returned
    /// with a trailing '\r' dropped. "\r\n" becomes "\n".
    pub(super) fn read_line(&mut self) -> (Vec<u8>, Option<Error>) {
        let mut line: Vec<u8> = Vec::new();
        let err = match self.reader.read_until(b'\n', &mut line) {
            Ok(0) => Some(io_eof()),
            Ok(_) => None,
            Err(error) => Some(Error::new(error)),
        };
        // a last line without '\n' loses a trailing '\r'
        if err.is_none() && line.last() == Some(&b'\r') {
            line.pop();
        }
        let n = line.len();
        if n >= 2 && line[n - 2] == b'\r' && line[n - 1] == b'\n' {
            line[n - 2] = b'\n';
            line.pop();
        }
        (line, err)
    }

    pub(super) fn read_record(&mut self) -> Result<Vec<String>> {
        if self.comma == self.comment || !valid_delim(self.comma) || (self.comment != '\0' && !valid_delim(self.comment)) {
            return Err(anyhow!("csv: invalid field or comment delimiter"));
        }
        let (line, err_read) = self.first_line()?;
        let mut state = RecParse { line, pos: 0, err_read, buf: Vec::new(), idx: Vec::new() };
        let record = self.parse_fields(&mut state);
        match state.err_read.take() {
            Some(error) => Err(error),
            None => Ok(record),
        }
    }

    // read line (automatically skipping past empty lines and any comments); io.EOF when there is no record left
    fn first_line(&mut self) -> Result<(Vec<u8>, Option<Error>)> {
        loop {
            let (line, err_read) = self.read_line();
            if self.comment != '\0' && next_rune(&line) == self.comment as u32 {
                continue; // Skip comment lines
            }
            if err_read.is_none() && line.len() == length_nl(&line) {
                continue; // Skip empty lines
            }
            return match err_read {
                Some(error) if is_eof(&error) => Err(error),
                other => Ok((line, other)),
            };
        }
    }

    // the fields of the record starting at the current line
    fn parse_fields(&mut self, state: &mut RecParse) -> Vec<String> {
        loop {
            let rest = &state.line[state.pos..];
            let quote = self.quote.filter(|quote| !rest.is_empty() && next_rune(rest) == *quote as u32);
            let more = match quote {
                Some(quote) => self.quoted_field(state, quote),
                None => self.unquoted_field(state),
            };
            if !more {
                return record_fields(state);
            }
        }
    }

    // a non-quoted string field; false when it was the last of the record
    fn unquoted_field(&mut self, state: &mut RecParse) -> bool {
        let rest = &state.line[state.pos..];
        let i = index_rune(rest, self.comma);
        let field = match i {
            Some(i) => &rest[..i],
            None => &rest[..rest.len() - length_nl(rest)],
        };
        state.buf.extend_from_slice(field);
        state.idx.push(state.buf.len());
        match i {
            Some(i) => {
                state.pos += i + rune_len(self.comma);
                true
            }
            None => false,
        }
    }

    // a quoted string field: the text up to the next quote or escape, then what follows it decides; false when it was
    // the last of the record
    fn quoted_field(&mut self, state: &mut RecParse, quote: char) -> bool {
        state.pos += rune_len(quote);
        loop {
            if let Some(more) = self.quoted_step(state, quote) {
                return more;
            }
        }
    }

    // one step inside a quoted field: None when the field goes on, else whether the record goes on
    fn quoted_step(&mut self, state: &mut RecParse, quote: char) -> Option<bool> {
        let rest = &state.line[state.pos..];
        if let Some(i) = index_any(rest, &[quote, self.quote_escape]) {
            // hit next quote or escape quote
            state.buf.extend_from_slice(&rest[..i]);
            let escape = next_rune(&rest[i..]) == self.quote_escape as u32;
            state.pos += i + if escape { rune_len(self.quote_escape) } else { rune_len(quote) };
            return self.after_quote(state, escape, quote);
        }
        if !rest.is_empty() {
            // hit end of line (copy all data so far)
            state.buf.extend_from_slice(rest);
            if state.err_read.is_some() {
                return Some(false);
            }
            self.next_line(state);
            return None;
        }
        // abrupt end of file (EOF or error)
        state.idx.push(state.buf.len());
        Some(false)
    }

    // line, errRead = r.readLine(); if errRead == io.EOF { errRead = nil }
    fn next_line(&mut self, state: &mut RecParse) {
        let (line, error) = self.read_line();
        state.line = line;
        state.pos = 0;
        state.err_read = error.filter(|error| !is_eof(error));
    }

    // the rune after a quote (or an escape) inside a quoted field; None: the field goes on, else whether the record
    // goes on
    fn after_quote(&mut self, state: &mut RecParse, escape: bool, quote: char) -> Option<bool> {
        let rn = next_rune(&state.line[state.pos..]);
        if (escape && self.quote_escape != quote) || rn == quote as u32 {
            self.literal_after_quote(state, escape, rn, quote);
            return None;
        }
        let rest = &state.line[state.pos..];
        if rn == self.comma as u32 {
            // `",` sequence (end of field)
            state.pos += rune_len(self.comma);
            state.idx.push(state.buf.len());
            return Some(true);
        }
        if length_nl(rest) == rest.len() {
            // `" + newline` sequence (end of line)
            state.idx.push(state.buf.len());
            return Some(false);
        }
        // `"` sequence (bare quote)
        state.buf.extend_from_slice(quote.to_string().as_bytes());
        None
    }

    // an escaped rune (the escape differs from the quote) or a `""` sequence is data
    fn literal_after_quote(&mut self, state: &mut RecParse, escape: bool, rn: u32, quote: char) {
        if escape && self.quote_escape != quote {
            state.buf.extend_from_slice(&encode_rune(rn));
            state.pos += decode_rune(&state.line[state.pos..]).1;
        } else {
            state.buf.extend_from_slice(quote.to_string().as_bytes());
            state.pos += rune_len(quote);
        }
    }
}

// utf8.EncodeRune of a rune read by nextRune (RuneError for an invalid sequence)
fn encode_rune(rune: u32) -> Vec<u8> {
    char::from_u32(rune).unwrap_or('\u{FFFD}').to_string().into_bytes()
}

// the fields of the record: slices of the record buffer at the recorded end indexes
fn record_fields(state: &RecParse) -> Vec<String> {
    let mut out = Vec::with_capacity(state.idx.len());
    let mut pre = 0;
    for &i in &state.idx {
        out.push(String::from_utf8_lossy(&state.buf[pre..i]).into_owned());
        pre = i;
    }
    out
}
