use crate::prelude::{Error, Result};
use anyhow::{anyhow};
use crate::vendor::csvparser::rune_index::{decode_rune, encode_rune, index_any, index_rune, io_eof, length_nl, next_rune, record_fields, rune_len, valid_delim};
use crate::vendor::csvparser::rec_parse::RecParse;

// ---- Reader ------------------------------------------------------------------------------------

pub struct Reader {
    // Comma is the field delimiter.
    pub comma: char,
    // Comment, if not '\0', is the comment character. Lines beginning with the Comment character
    // without preceding whitespace are ignored.
    pub comment: char,
    // Quote is the quote character; None means quoting is disabled.
    pub quote: Option<char>,
    // QuoteEscape is the character that escapes a quote inside a quoted field. When it equals the
    // quote character (or is '\0') a quote is escaped by doubling it.
    pub quote_escape: char,
    // The parser is lazy about quotes (a quote may appear in an unquoted field and a non-doubled quote in a quoted
    // field), takes records of any number of fields and keeps leading white space: what S3 Select configures.
    // the input (S3 Select hands over whole blocks) and the read position of the next line
    pub(super) input: Vec<u8>,
    pub(super) pos: usize,
}

impl Reader {
/// Read reads one record (a slice of fields) from r.
    /// At end of input an io EOF error is returned.
    /// TODO(port): Go returns the record together with ErrFieldCount; here only the error.
    pub fn read_into(&mut self) -> Result<Vec<String>> {
        self.read_record()
    }
}

impl Reader {
/// readLine reads the next line of the input, None at its end; a partial last line is returned with a trailing '\r'
    /// dropped. "\r\n" becomes "\n".
    fn read_line(&mut self) -> Option<Vec<u8>> {
        let rest = &self.input[self.pos..];
        if rest.is_empty() {
            return None;
        }
        let length = rest.iter().position(|byte| *byte == b'\n').map_or(rest.len(), |i| i + 1);
        let mut line = rest[..length].to_vec();
        self.pos += length;
        // a last line without '\n' loses a trailing '\r'
        if line.last() == Some(&b'\r') {
            line.pop();
        }
        let n = line.len();
        if n >= 2 && line[n - 2] == b'\r' && line[n - 1] == b'\n' {
            line[n - 2] = b'\n';
            line.pop();
        }
        Some(line)
    }

pub(super) fn read_record(&mut self) -> Result<Vec<String>> {
        if self.comma == self.comment || !valid_delim(self.comma) || (self.comment != '\0' && !valid_delim(self.comment)) {
            return Err(anyhow!("csv: invalid field or comment delimiter"));
        }
        let line = self.first_line()?;
        let mut state = RecParse { line, pos: 0, buf: Vec::new(), idx: Vec::new() };
        Ok(self.parse_fields(&mut state))
    }

// read line (automatically skipping past empty lines and any comments); io.EOF when there is no record left
    fn first_line(&mut self) -> Result<Vec<u8>> {
        loop {
            let Some(line) = self.read_line() else { return Err(io_eof()) };
            if self.comment != '\0' && next_rune(&line) == self.comment as u32 {
                continue; // Skip comment lines
            }
            if line.len() == length_nl(&line) {
                continue; // Skip empty lines
            }
            return Ok(line);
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
            self.next_line(state);
            return None;
        }
        // abrupt end of file
        state.idx.push(state.buf.len());
        Some(false)
    }

// the next line of a quoted field that goes on; empty at the end of the input
    fn next_line(&mut self, state: &mut RecParse) {
        state.line = self.read_line().unwrap_or_default();
        state.pos = 0;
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
