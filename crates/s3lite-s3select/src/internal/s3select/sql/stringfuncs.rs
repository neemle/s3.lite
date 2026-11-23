//! PORT OF go-src/internal/s3select/sql/stringfuncs.go (199 lines)
#![warn(unused_must_use)]
use crate::internal::s3select::sql::parser::TrimWhere;
use base64::Engine as _;
use anyhow::anyhow;
use crate::prelude::{Error, Result};

pub(crate) fn err_malformed_escape_sequence() -> Error { anyhow!("Malformed escape sequence in LIKE clause") }
pub(crate) fn err_invalid_trim_arg() -> Error { anyhow!("Trim argument is invalid - this should not happen") }

pub(crate) const PERCENT: char = '%';
pub(crate) const UNDERSCORE: char = '_';
pub(crate) const RUNE_ZERO: char = '\0';

// likeMatcher is the state of evalSQLLike: the remaining text, the literal run of the pattern seen since the
// last wildcard, the previous pattern character and whether a leading `%` applies to that literal run.
struct LikeMatcher {
    text: String,
    pattern_runes: Vec<char>,
    prev: char,
    has_leading_percent: bool,
}

impl LikeMatcher {
    // escaped handles the character that follows an escape character.
    fn escaped(&mut self, rune: char, escape: char) -> Result<()> {
        if rune != PERCENT && rune != escape && rune != UNDERSCORE {
            return Err(err_malformed_escape_sequence());
        }
        self.pattern_runes.push(rune);
        self.prev = if rune == escape { RUNE_ZERO } else { rune };
        Ok(())
    }

    // matchPending matches the pending literal run against the text.
    fn match_pending(&mut self) -> bool {
        let sstr: String = self.pattern_runes.iter().collect();
        let (text, ok) = matcher(&self.text, &sstr, self.has_leading_percent);
        self.text = text;
        ok
    }

    fn drop_one(&mut self) -> bool {
        let (text, ok) = drop_rune(&self.text);
        self.text = text;
        ok
    }

    // onPercent returns Some(result) when the match is decided.
    fn on_percent(&mut self, i: usize, pat_len: usize) -> Option<bool> {
        if self.pattern_runes.is_empty() {
            self.has_leading_percent = true;
            return None;
        }
        if !self.match_pending() {
            return Some(false);
        }
        self.has_leading_percent = true;
        self.pattern_runes = Vec::new();

        // Last pattern character is a %, so we are done.
        (i == pat_len - 1).then_some(true)
    }

    fn on_underscore(&mut self) -> Option<bool> {
        if self.pattern_runes.is_empty() {
            return (!self.drop_one()).then_some(false);
        }
        if !self.match_pending() {
            return Some(false);
        }
        self.has_leading_percent = false;

        if !self.drop_one() {
            return Some(false);
        }
        self.pattern_runes = Vec::new();
        None
    }

    // step consumes one pattern character; Some(result) when the match is decided.
    fn step(&mut self, i: usize, rune: char, escape: char, pat_len: usize) -> Result<Option<bool>> {
        if i > 0 && self.prev == escape {
            self.escaped(rune, escape)?;
            return Ok(None);
        }

        self.prev = rune;

        if rune == PERCENT {
            Ok(self.on_percent(i, pat_len))
        } else if rune == UNDERSCORE {
            Ok(self.on_underscore())
        } else if rune == escape {
            if i == pat_len - 1 {
                return Err(err_malformed_escape_sequence());
            }
            // Otherwise do nothing.
            Ok(None)
        } else {
            self.pattern_runes.push(rune);
            Ok(None)
        }
    }

    fn finish(&self) -> bool {
        let sstr: String = self.pattern_runes.iter().collect();
        if self.has_leading_percent {
            return self.text.ends_with(&sstr);
        }
        sstr == self.text
    }
}

pub(crate) fn eval_sql_like(text: &str, pattern: &str, escape: char) -> Result<bool> {
    let mut matcher = LikeMatcher { text: text.to_string(), pattern_runes: Vec::new(), prev: RUNE_ZERO, has_leading_percent: false };
    let pat_len = pattern.chars().count();
    for (i, rune) in pattern.char_indices() {
        if let Some(decided) = matcher.step(i, rune, escape, pat_len)? {
            return Ok(decided);
        }
    }
    Ok(matcher.finish())
}

// matcher - Finds `pat` in `text`, and returns the part remainder of
// `text`, after the match. If leadingPercent is false, `pat` must be
// the prefix of `text`, otherwise it must be a substring.
pub(crate) fn matcher(text: &str, pat: &str, leading_percent: bool) -> (String, bool) {
    let res: String;
    if !leading_percent {
        res = text.strip_prefix(pat).unwrap_or(text).to_string();
        if text.len() == res.len() {
            return (String::new(), false);
        }
    } else {
        let parts: Vec<&str> = text.splitn(2, pat).collect();
        if parts.len() == 1 {
            return (String::new(), false);
        }
        res = parts[1].to_string();
    }
    (res, true)
}

pub(crate) fn drop_rune(text: &str) -> (String, bool) {
    let runes: Vec<char> = text.chars().collect();
    if runes.is_empty() {
        return (String::new(), false);
    }
    (runes[1..].iter().collect(), true)
}

pub(crate) fn eval_sql_substring(text: &str, start_idx: i64, length: Option<i64>) -> String {
    let rs: Vec<char> = text.chars().collect();
    let len = rs.len() as i64;

    // According to s3 document, if startIdx < 1, it is set to 1; StartIdx is 1-based in the input
    let start = start_idx.clamp(1, len + 1) - 1;
    let end = match length {
        // the length is not negative (the evaluation checked it)
        Some(length) => start + length.min(len - start),
        None => len,
    };

    rs[start as usize..end as usize].iter().collect()
}

pub(crate) fn eval_sql_trim(trim_where: Option<TrimWhere>, trim_chars: &str, text: &str) -> Result<String> {
    let mut cut_set = " ";
    if trim_chars != "" {
        cut_set = trim_chars;
    }

    let in_set = |character: char| cut_set.contains(character);
    match trim_where {
        None | Some(TrimWhere::Both) => Ok(text.trim_matches(in_set).to_string()),
        Some(TrimWhere::Leading) => Ok(text.trim_start_matches(in_set).to_string()),
        Some(TrimWhere::Trailing) => Ok(text.trim_end_matches(in_set).to_string()),
        Some(TrimWhere::Misspelled) => Err(err_invalid_trim_arg()),
    }
}
