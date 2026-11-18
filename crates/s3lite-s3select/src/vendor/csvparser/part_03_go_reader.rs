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

fn rune_count(bytes: &[u8]) -> usize {
    let (mut n, mut rest) = (0, bytes);
    while !rest.is_empty() {
        rest = &rest[decode_rune(rest).1.max(1)..];
        n += 1;
    }
    n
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

// TrimLeftFunc(line, unicode.IsSpace)
fn trim_left_space(line: &[u8]) -> usize {
    let mut i = 0;
    while i < line.len() {
        let (rune, n) = decode_rune(&line[i..]);
        match char::from_u32(rune) {
            Some(character) if character.is_whitespace() && n > 0 => i += n,
            _ => break,
        }
    }
    i
}

// the state of one record while it is parsed: the current line (read position `pos`) and the record under construction
struct RecParse {
    line: Vec<u8>,
    pos: usize,
    rec_line: i64,
    err_read: Option<Error>,
    buf: Vec<u8>,
    idx: Vec<usize>,
}

// what to do after a field
enum Field {
    Next,
    Done,
    Fail(Error),
}

impl Reader {
    /// readLine reads the next line; at the end of the input without data an io.EOF error, a partial last line is returned
    /// with a trailing '\r' dropped. "\r\n" becomes "\n".
    pub(super) fn read_line(&mut self) -> (Vec<u8>, Option<Error>) {
        let mut line: Vec<u8> = Vec::new();
        let err = match self.reader.read_until(b'\n', &mut line) {
            Ok(0) => Some(io_eof()),
            Ok(n) => {
                self.offset += n as i64;
                None
            }
            Err(error) => Some(Error::new(error)),
        };
        let mut err = err;
        if !line.is_empty() && err.as_ref().is_some_and(is_eof) {
            err = None;
        }
        // read_until returns a last line without '\n' with Ok(n): the case of Go's "len(line) > 0 && err == io.EOF"
        if !line.is_empty() && err.is_none() && line.last() != Some(&b'\n') && line.last() == Some(&b'\r') {
            line.pop();
        }
        self.num_line += 1;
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
        let mut state = RecParse { line, pos: 0, rec_line: self.num_line, err_read, buf: Vec::new(), idx: Vec::new() };
        let error = self.parse_fields(&mut state);
        let record = record_fields(&state);
        let mut error = error.or_else(|| state.err_read.take());
        let count_err = self.check_field_count(record.len(), state.rec_line);
        if error.is_none() {
            error = count_err;
        }
        match error {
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
            if err_read.as_ref().is_some_and(is_eof) {
                return Err(err_read.unwrap());
            }
            return Ok((line, err_read));
        }
    }

    // check or update the expected fields per record
    fn check_field_count(&mut self, n: usize, rec_line: i64) -> Option<Error> {
        if self.fields_per_record > 0 {
            if n as i32 != self.fields_per_record {
                return Some(perr(rec_line, rec_line, 0, ERR_FIELD_COUNT));
            }
        } else if self.fields_per_record == 0 {
            self.fields_per_record = n as i32;
        }
        None
    }

    fn parse_fields(&mut self, state: &mut RecParse) -> Option<Error> {
        loop {
            if self.trim_leading_space {
                state.pos += trim_left_space(&state.line[state.pos..]);
            }
            let rest = &state.line[state.pos..];
            let unquoted = rest.is_empty() || self.quote.is_empty() || next_rune(rest) != self.quote[0] as u32;
            let step = if unquoted { self.unquoted_field(state) } else { self.quoted_field(state) };
            match step {
                Field::Next => continue,
                Field::Done => return None,
                Field::Fail(error) => return Some(error),
            }
        }
    }

    // a non-quoted string field
    fn unquoted_field(&mut self, state: &mut RecParse) -> Field {
        let rest = &state.line[state.pos..];
        let i = index_rune(rest, self.comma);
        let field = match i {
            Some(i) => &rest[..i],
            None => &rest[..rest.len() - length_nl(rest)],
        };
        // check to make sure a quote does not appear in field
        if !self.lazy_quotes
            && let Some(j) = self.quote.first().and_then(|quote| index_rune(field, *quote)) {
                let col = rune_count(&state.line[..state.pos + j]);
                return Field::Fail(perr(state.rec_line, self.num_line, col, ERR_BARE_QUOTE));
            }
        state.buf.extend_from_slice(field);
        state.idx.push(state.buf.len());
        match i {
            Some(i) => {
                state.pos += i + rune_len(self.comma);
                Field::Next
            }
            None => Field::Done,
        }
    }

    // a quoted string field: the text up to the next quote or escape, then what follows it decides
    fn quoted_field(&mut self, state: &mut RecParse) -> Field {
        state.pos += rune_len(self.quote[0]);
        loop {
            if let Some(f) = self.quoted_step(state) {
                return f;
            }
        }
    }

    // one step inside a quoted field: None when the field goes on
    fn quoted_step(&mut self, state: &mut RecParse) -> Option<Field> {
        let quote = self.quote[0];
        let rest = &state.line[state.pos..];
        if let Some(i) = index_any(rest, &[quote, self.quote_escape]) {
            // hit next quote or escape quote
            state.buf.extend_from_slice(&rest[..i]);
            let escape = next_rune(&rest[i..]) == self.quote_escape as u32;
            state.pos += i + if escape { rune_len(self.quote_escape) } else { rune_len(quote) };
            return self.after_quote(state, escape);
        }
        if !rest.is_empty() {
            // hit end of line (copy all data so far)
            state.buf.extend_from_slice(rest);
            if state.err_read.is_some() {
                return Some(Field::Done);
            }
            self.next_line(state);
            return None;
        }
        // abrupt end of file (EOF or error)
        if !self.lazy_quotes && state.err_read.is_none() {
            let col = rune_count(&state.line);
            return Some(Field::Fail(perr(state.rec_line, self.num_line, col, ERR_QUOTE)));
        }
        state.idx.push(state.buf.len());
        Some(Field::Done)
    }

    // line, errRead = r.readLine(); if errRead == io.EOF { errRead = nil }
    fn next_line(&mut self, state: &mut RecParse) {
        let (line, error) = self.read_line();
        state.line = line;
        state.pos = 0;
        state.err_read = error.filter(|error| !is_eof(error));
    }

    // the rune after a quote (or an escape) inside a quoted field; None: the field goes on
    fn after_quote(&mut self, state: &mut RecParse, escape: bool) -> Option<Field> {
        let quote = self.quote[0];
        let rn = next_rune(&state.line[state.pos..]);
        if (escape && self.quote_escape != quote) || rn == quote as u32 {
            self.literal_after_quote(state, escape, rn);
            return None;
        }
        let rest = &state.line[state.pos..];
        if rn == self.comma as u32 {
            // `",` sequence (end of field)
            state.pos += rune_len(self.comma);
            state.idx.push(state.buf.len());
            return Some(Field::Next);
        }
        if length_nl(rest) == rest.len() {
            // `" + newline` sequence (end of line)
            state.idx.push(state.buf.len());
            return Some(Field::Done);
        }
        if self.lazy_quotes {
            // `"` sequence (bare quote)
            state.buf.extend_from_slice(quote.to_string().as_bytes());
            return None;
        }
        // `"*` sequence (invalid non-escaped quote)
        let col = rune_count(&state.line[..state.pos - rune_len(quote)]);
        Some(Field::Fail(perr(state.rec_line, self.num_line, col, ERR_QUOTE)))
    }

    // an escaped rune (the escape differs from the quote) or a `""` sequence is data
    fn literal_after_quote(&mut self, state: &mut RecParse, escape: bool, rn: u32) {
        let quote = self.quote[0];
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
