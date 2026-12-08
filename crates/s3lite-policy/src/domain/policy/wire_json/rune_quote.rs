use std::fmt::Write as _;
use crate::domain::policy::wire_json::K;
use crate::domain::policy::wire_json::Node;
use crate::domain::policy::wire_json::ScanErr;
use crate::domain::policy::wire_json::format_marshaler::format_g;
use crate::domain::policy::wire_json::sc::Sc;

/// rune_at - the rune at b[i..] and its width (U+FFFD and width 1 for an invalid UTF-8 byte), like utf8.DecodeRune.
fn rune_at(bytes: &[u8], i: usize) -> (char, usize) {
    let rest = &bytes[i.min(bytes.len())..];
    for n in 1..=4.min(rest.len()) {
        if let Some(character) = std::str::from_utf8(&rest[..n]).ok().and_then(|text| text.chars().next()) {
            return (character, n);
        }
    }
    ('\u{FFFD}', 1)
}

/// quote_rune_single - strconv.QuoteRune of the rune at b[i..]; an invalid UTF-8 byte is shown as '\xHH'.
fn quote_rune_single(bytes: &[u8], i: usize) -> String {
    let (character, n) = rune_at(bytes, i);
    if character == '\u{FFFD}' && n == 1 && bytes.get(i).is_some_and(|x| *x != 0xEF) {
        return format!("'\\x{:x}'", bytes[i]);
    }
    match character {
        '\'' => "'\\''".to_string(),
        '"' => "'\"'".to_string(),
        character => {
            let quoted = wire_quote(&character.to_string());
            format!("'{}'", &quoted[1..quoted.len() - 1])
        }
    }
}

/// bad_msg - the text of InvalidTextError{"character", rune at b[i..], where}: "invalid character 'x' where".
fn bad_msg(bytes: &[u8], i: usize, where_: &str) -> String {
    format!("invalid character {} {}", quote_rune_single(bytes, i), where_)
}

/// bad_at - the syntax error of bad_msg.
pub(super) fn bad_at(bytes: &[u8], i: usize, where_: &str) -> ScanErr {
    ScanErr::Syntax(bad_msg(bytes, i, where_))
}

/// invalid_escape - InvalidTextError for an escape sequence.
pub(super) fn invalid_escape(what: &[u8]) -> ScanErr {
    let text = wire_string_from_bytes(what);
    let need_escape = text.chars().any(|character| character == '`' || character == '\u{FFFD}' || character.is_whitespace() || !is_print(character));
    // `what` always holds a backslash and at least one more byte, so it is never a single rune
    let shown = if need_escape {
        wire_quote(&text)
    } else {
        format!("`{}`", text)
    };
    ScanErr::Syntax(format!("invalid escape sequence {} in string", shown))
}

/// has_escaped_utf16_prefix - reports whether b is possibly the truncated prefix of a ￿ escape sequence.
pub(super) fn has_escaped_utf16_prefix(bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(i, byte)| match i {
        0 => *byte == b'\\',
        1 => *byte == b'u',
        _ => byte.is_ascii_hexdigit(),
    })
}

/// parse_first - the first JSON value of data (like json.Decoder.Decode) and the offset right after it.
pub fn parse_first(data: &[u8]) -> Result<(Node, usize), ScanErr> {
    let mut sc = Sc { bytes: data, i: 0 };
    let n = sc.value()?;
    Ok((n, sc.i))
}

fn eof_text() -> String {
    "unexpected end of JSON input".to_string()
}

/// unmarshal_node - json.Unmarshal's syntax check and parse: the whole input must be one value.
pub fn unmarshal_node(data: &[u8]) -> Result<Node, String> {
    let mut sc = Sc { bytes: data, i: 0 };
    let n = match sc.value() {
        Ok(n) => n,
        Err(ScanErr::Eof) => return Err(eof_text()),
        Err(ScanErr::Syntax(message)) => return Err(message),
    };
    sc.skip_ws();
    if sc.peek().is_none() {
        return Ok(n);
    }
    Err(bad_msg(data, sc.i, "after top-level value"))
}

/// decode_first - json.Decoder.Decode's first value: io.EOF for an empty stream, io.ErrUnexpectedEOF mid-value.
pub fn decode_first(data: &[u8]) -> Result<(Node, usize), String> {
    match parse_first(data) {
        Ok(node) => Ok(node),
        Err(ScanErr::Syntax(message)) => Err(message),
        Err(ScanErr::Eof) => {
            if data.iter().all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n')) {
                Err("EOF".to_string())
            } else {
                Err("unexpected EOF".to_string())
            }
        }
    }
}

/// valid - json.Valid.
pub fn valid(data: &[u8]) -> bool {
    unmarshal_node(data).is_ok()
}

/// wire_string_from_bytes - a Go string conversion: every invalid UTF-8 byte becomes U+FFFD.
pub fn wire_string_from_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                out.push_str(text);
                return out;
            }
            Err(error) => {
                let (ok, bad) = rest.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(ok).unwrap_or(""));
                out.push('\u{FFFD}');
                rest = &bad[1..];
            }
        }
    }
}

/// is_print - an approximation of unicode.IsPrint (only used to quote text for messages and hashes).
fn is_print(character: char) -> bool {
    if character == ' ' {
        return true;
    }
    if character.is_control() || character.is_whitespace() {
        return false;
    }
    !matches!(character as u32, 0xAD | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064 | 0xFEFF | 0xE000..=0xF8FF | 0xFFF9..=0xFFFB)
}

/// wire_quote - strconv.Quote.
pub fn wire_quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        quote_rune(character, &mut out);
    }
    out.push('"');
    out
}

fn quote_rune(character: char, out: &mut String) {
    match character {
        '"' => out.push_str("\\\""),
        '\\' => out.push_str("\\\\"),
        '\u{07}' => out.push_str("\\a"),
        '\u{08}' => out.push_str("\\b"),
        '\u{0c}' => out.push_str("\\f"),
        '\n' => out.push_str("\\n"),
        '\r' => out.push_str("\\r"),
        '\t' => out.push_str("\\t"),
        '\u{0b}' => out.push_str("\\v"),
        character if is_print(character) => out.push(character),
        character if (character as u32) < 0x20 || character as u32 == 0x7f => {
            let _ = write!(out, "\\x{:02x}", character as u32);
        }
        // the other unprintable characters are all below U+10000
        character => {
            let _ = write!(out, "\\u{:04x}", character as u32);
        }
    }
}

/// marshal_string - json.Marshal of a string (HTML escaping on, like the default encoder).
pub fn marshal_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '<' | '>' | '&' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            character if (character as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", character as u32);
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

/// sprint_node - fmt.Sprintf("%v", v) for the interface{} json.Unmarshal builds from a node.
pub fn sprint_node(n: &Node) -> String {
    match &n.k {
        K::Null => "<nil>".to_string(),
        K::Bool(flag) => flag.to_string(),
        K::Num(number) => sprint_float(number.parse::<f64>().unwrap_or(f64::INFINITY)),
        K::Str(text) => text.clone(),
        K::Arr(elements) => format!("[{}]", elements.iter().map(sprint_node).collect::<Vec<_>>().join(" ")),
        K::Obj(members) => sprint_map(members),
    }
}

fn sprint_map(members: &[(String, Node)]) -> String {
    let mut last: std::collections::BTreeMap<&str, &Node> = std::collections::BTreeMap::new();
    for (k, value) in members {
        last.insert(k.as_str(), value);
    }
    let items: Vec<String> = last.iter().map(|(k, value)| format!("{}:{}", k, sprint_node(value))).collect();
    format!("map[{}]", items.join(" "))
}

/// sprint_float - %v of a float64: the shortest representation that round-trips, in %g form.
pub fn sprint_float(f: f64) -> String {
    if f.is_infinite() {
        return if f > 0.0 { "+Inf".to_string() } else { "-Inf".to_string() };
    }
    if f == 0.0 {
        return if f.is_sign_negative() { "-0".to_string() } else { "0".to_string() };
    }
    let sci = format!("{:e}", f.abs());
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mant.chars().filter(|character| *character != '.').collect();
    let sign = if f < 0.0 { "-" } else { "" };
    format!("{}{}", sign, format_g(&digits, exp))
}
