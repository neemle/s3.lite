use crate::prelude::{Error, Result};
use anyhow::{anyhow};

// ---- Writer ------------------------------------------------------------------------------------

pub struct Writer<'a> {
    pub comma: char,       // Field delimiter (set to ',' by NewWriter)
    pub quote: char,       // Quote character ('"' by NewWriter); '\0' disables quoting
    pub quote_escape: char, // Escape character for Quote inside a quoted field ('"' by NewWriter)
    pub always_quote: bool, // True to quote all fields
    pub(super) out: &'a mut Vec<u8>,
}

impl<'a> Writer<'a> {
pub(super) fn put(&mut self, character: char) {
        let mut buffer = [0u8; 4];
        self.out.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
    }

/// Write appends a single CSV record along with any necessary quoting; nothing is written when the delimiter is not valid.
    pub fn write_from(&mut self, record: &[String]) -> Result<()> {
        // validDelim: not NUL, `"`, CR, LF or the replacement character
        if matches!(self.comma, '\0' | '"' | '\r' | '\n' | '\u{FFFD}') {
            return Err(anyhow!("csv: invalid field or comment delimiter"));
        }
        for (n, field) in record.iter().enumerate() {
            if n > 0 {
                self.put(self.comma);
            }

            // If we don't have to have a quoted field then just write out the field and
            // continue to the next field.
            if !self.always_quote && !self.field_needs_quotes(field) {
                self.out.extend_from_slice(field.as_bytes());
                continue;
            }
            self.write_quoted(field);
        }
        self.out.push(b'\n');
        Ok(())
    }

// writeQuoted writes the field in quotes, escaping the quote characters.
    fn write_quoted(&mut self, field: &str) {
        // a NUL quote character is an ordinary quote character (S3 Select output with an empty <QuoteCharacter/>)
        self.put(self.quote);
        for character in field.chars() {
            self.put_quoted_char(character);
        }
        self.put(self.quote);
    }

fn put_quoted_char(&mut self, character: char) {
        if character == self.quote {
            self.put(self.quote_escape);
            self.put(character);
        } else {
            self.put(character);
        }
    }

/// fieldNeedsQuotes reports whether our field must be enclosed in quotes.
    pub(super) fn field_needs_quotes(&self, field: &str) -> bool {
        // a NUL quote character is an ordinary quote character (the S3 Select output with an empty <QuoteCharacter/>)
        if field.is_empty() {
            return false;
        }
        if field == "\\." {
            return true;
        }
        if field.contains(self.comma) || field.contains(self.quote) || field.contains('\n') || field.contains('\r') {
            return true;
        }
        field.chars().next().is_some_and(|r1| r1.is_whitespace())
    }
}
