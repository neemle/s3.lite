//! The few strconv behaviours participle's messages need: Quote / QuoteRune, ParseInt(s, 0, 64) and ParseFloat(s, 64)
//! on the digit strings of Int / Float tokens, with Go's error texts.

// isPrint - an approximation of unicode.IsPrint (Go's Quote escapes what is not printable)
fn is_print(c: char) -> bool {
    if c == ' ' {
        return true;
    }
    if c.is_control() || c.is_whitespace() {
        return false;
    }
    !matches!(c as u32, 0xAD | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064 | 0xFEFF | 0xE000..=0xF8FF | 0xFFF9..=0xFFFB)
}

fn escape(c: char, quote: char, out: &mut String) {
    match c {
        c if c == quote => {
            out.push('\\');
            out.push(c);
        }
        '\\' => out.push_str("\\\\"),
        '\u{07}' => out.push_str("\\a"),
        '\u{08}' => out.push_str("\\b"),
        '\u{0c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{0b}' => out.push_str("\\v"),
        c if (c as u32) < 0x20 || c as u32 == 0x7f => out.push_str(&format!("\\x{:02x}", c as u32)),
        c if is_print(c) => out.push(c),
        c if (c as u32) < 0x10000 => out.push_str(&format!("\\u{:04x}", c as u32)),
        c => out.push_str(&format!("\\U{:08x}", c as u32)),
    }
}

/// quote - strconv.Quote
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        escape(c, '"', &mut out);
    }
    out.push('"');
    out
}

/// quote_rune - strconv.QuoteRune
pub fn quote_rune(c: char) -> String {
    let mut out = String::from("'");
    escape(c, '\'', &mut out);
    out.push('\'');
    out
}

fn num_error(func: &str, text: &str, why: &str) -> String {
    format!("strconv.{}: parsing {}: {}", func, quote(text), why)
}

/// parse_int_base0 - strconv.ParseInt(s, 0, 64) for a string of decimal digits: a leading 0 selects octal.
pub fn parse_int_base0(text: &str) -> Result<i64, String> {
    let (digits, radix) = if text.len() > 1 && text.starts_with('0') { (&text[1..], 8u32) } else { (text, 10u32) };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return Err(num_error("ParseInt", text, "invalid syntax"));
    }
    let mut n: u128 = 0;
    for c in digits.chars() {
        n = n * radix as u128 + c.to_digit(radix).unwrap_or(0) as u128;
        if n > i64::MAX as u128 {
            return Err(num_error("ParseInt", text, "value out of range"));
        }
    }
    Ok(n as i64)
}

/// check_float - strconv.ParseFloat(s, 64) on a Float / Int token: only an overflow is an error.
pub(crate) fn check_float(text: &str) -> Result<(), String> {
    match text.parse::<f64>() {
        Ok(v) if v.is_infinite() => Err(num_error("ParseFloat", text, "value out of range")),
        Ok(_) => Ok(()),
        Err(_) => Err(num_error("ParseFloat", text, "invalid syntax")),
    }
}
