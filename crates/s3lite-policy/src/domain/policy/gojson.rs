//! gojson - the parts of Go's encoding/json (and fmt) the policy engine's observable behaviour depends on.
//!
//! The reference is Go 1.27, whose encoding/json is the v1 API on top of json/v2 (`goexperiment.jsonv2` is on by
//! default): the scanner is the jsontext decoder with its messages (mapped back to the v1 wording), decoding keeps
//! going after a semantic error and reports the first one, and an UnmarshalTypeError carries the JSON-pointer path of
//! the value. This module has the scanner (with a value tree that keeps duplicate keys, their order and the input
//! range of every value), the decode error context, Go's string unquoting, `%v` of a decoded `interface{}` and the
//! string escaping of `json.Marshal`.
use std::fmt::Write as _;

/// K - the value of a JSON node (object members keep their order and duplicates, numbers keep their text).
#[derive(Clone, Debug, PartialEq)]
pub enum K {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Node>),
    Obj(Vec<(String, Node)>),
}

/// Node - a decoded JSON value and the byte range it occupied in the input (`start..end`).
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub k: K,
    pub start: usize,
    pub end: usize,
}

impl Node {
    /// kind - the word Go uses in UnmarshalTypeError.Value.
    pub fn kind(&self) -> &'static str {
        match &self.k {
            K::Null => "null",
            K::Bool(_) => "bool",
            K::Num(_) => "number",
            K::Str(_) => "string",
            K::Arr(_) => "array",
            K::Obj(_) => "object",
        }
    }

    /// raw - the input bytes of this value.
    pub fn raw<'a>(&self, data: &'a [u8]) -> &'a [u8] {
        &data[self.start.min(data.len())..self.end.min(data.len())]
    }
}

/// ScanErr - why the scanner stopped.
#[derive(Debug)]
pub enum ScanErr {
    /// the input ended inside a value
    Eof,
    /// a SyntaxError message
    Syntax(String),
}

type SR<T> = Result<T, ScanErr>;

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
            let quoted = go_quote(&character.to_string());
            format!("'{}'", &quoted[1..quoted.len() - 1])
        }
    }
}

/// bad_msg - the text of InvalidTextError{"character", rune at b[i..], where}: "invalid character 'x' where".
fn bad_msg(bytes: &[u8], i: usize, where_: &str) -> String {
    format!("invalid character {} {}", quote_rune_single(bytes, i), where_)
}

/// bad_at - the syntax error of bad_msg.
fn bad_at(bytes: &[u8], i: usize, where_: &str) -> ScanErr {
    ScanErr::Syntax(bad_msg(bytes, i, where_))
}

/// invalid_escape - InvalidTextError for an escape sequence (a surrogate pair when longer than 6 bytes).
fn invalid_escape(what: &[u8]) -> ScanErr {
    let label = if what.len() > 6 { "surrogate pair" } else { "escape sequence" };
    let text = go_string_from_bytes(what);
    let need_escape = text.chars().any(|character| character == '`' || character == '\u{FFFD}' || character.is_whitespace() || !is_print(character));
    // `what` always holds a backslash and at least one more byte, so it is never a single rune
    let shown = if need_escape {
        go_quote(&text)
    } else {
        format!("`{}`", text)
    };
    ScanErr::Syntax(format!("invalid {} {} in string", label, shown))
}

/// has_escaped_utf16_prefix - reports whether b is possibly the truncated prefix of a ￿ escape sequence.
fn has_escaped_utf16_prefix(bytes: &[u8]) -> bool {
    bytes.iter().enumerate().all(|(i, byte)| match i {
        0 => *byte == b'\\',
        1 => *byte == b'u',
        _ => byte.is_ascii_hexdigit(),
    })
}

enum Frame {
    Arr(usize, Vec<Node>),
    Obj(usize, Vec<(String, Node)>, String),
}

struct Sc<'a> {
    bytes: &'a [u8],
    i: usize,
}

/// MAX_DEPTH - the nesting limit of the scanner. Go allows 10000 levels; the decoded tree here is walked and dropped
/// recursively, which at 5000 levels overflows the 2 MiB stack of a request worker (found by tests/it/panics.rs), so
/// the limit is 1000: no policy document or condition value legitimately nests deeper than a handful of levels.
const MAX_DEPTH: usize = 1000;

impl<'a> Sc<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.bytes.len() && matches!(self.bytes[self.i], b' ' | b'\t' | b'\r' | b'\n') {
            self.i += 1;
        }
    }

    fn next(&mut self) -> SR<u8> {
        let byte = *self.bytes.get(self.i).ok_or(ScanErr::Eof)?;
        self.i += 1;
        Ok(byte)
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.i).copied()
    }

    /// bad - an invalid character error at the byte just consumed.
    fn bad(&self, ctx: &str) -> ScanErr {
        bad_at(self.bytes, self.i - 1, ctx)
    }

    /// literal - after the first letter of true/false/null: the rest has to follow.
    fn literal(&mut self, word: &str) -> SR<()> {
        for expect in word.bytes().skip(1) {
            let byte = self.next()?;
            if byte != expect {
                return Err(self.bad(&format!("in literal {} (expecting '{}')", word, expect as char)));
            }
        }
        Ok(())
    }

    fn digits(&mut self) -> usize {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.i - start
    }

    /// number - after the first byte (already consumed, a '-' or a digit) of a number literal.
    fn number(&mut self, first: u8) -> SR<String> {
        let start = self.i - 1;
        if first == b'-' {
            match self.next()? {
                b'0' => {}
                b'1'..=b'9' => {
                    self.digits();
                }
                _ => return Err(self.bad("in numeric literal")),
            }
        } else if first != b'0' {
            self.digits();
        }
        self.number_fraction()?;
        self.number_exponent()?;
        Ok(String::from_utf8_lossy(&self.bytes[start..self.i]).into_owned())
    }

    /// need_digit - a digit has to follow (the number ends early otherwise).
    fn need_digit(&mut self) -> SR<()> {
        match self.peek() {
            None => Err(ScanErr::Eof),
            Some(b'0'..=b'9') => {
                self.digits();
                Ok(())
            }
            Some(_) => Err(bad_at(self.bytes, self.i, "in numeric literal")),
        }
    }

    fn number_fraction(&mut self) -> SR<()> {
        if self.peek() != Some(b'.') {
            return Ok(());
        }
        self.i += 1;
        self.need_digit()
    }

    fn number_exponent(&mut self) -> SR<()> {
        if !matches!(self.peek(), Some(b'e' | b'E')) {
            return Ok(());
        }
        self.i += 1;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.i += 1;
        }
        self.need_digit()
    }

    /// escape - after a backslash at index `bs`: the unescaped bytes are appended to `out`.
    fn escape(&mut self, bs: usize, out: &mut Vec<u8>) -> SR<()> {
        let byte = *self.bytes.get(bs + 1).ok_or(ScanErr::Eof)?;
        let simple = match byte {
            b'"' | b'\\' | b'/' => Some(byte),
            b'b' => Some(8),
            b'f' => Some(12),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            _ => None,
        };
        if let Some(escape) = simple {
            out.push(escape);
            self.i = bs + 2;
            return Ok(());
        }
        if byte != b'u' {
            return Err(invalid_escape(&self.bytes[bs..(bs + 2).min(self.bytes.len())]));
        }
        let rune = self.unicode_escape(bs)?;
        let mut buffer = [0u8; 4];
        out.extend_from_slice(rune.encode_utf8(&mut buffer).as_bytes());
        Ok(())
    }

    /// hex_at - the 16 bit value of the four hex digits at b[i..i+4].
    fn hex_at(&self, i: usize) -> Option<u32> {
        let digits = self.bytes.get(i..i + 4)?;
        digits.iter().try_fold(0u32, |accumulator, digit_byte| (*digit_byte as char).to_digit(16).map(|digit| accumulator * 16 + digit))
    }

    /// unicode_escape - the rune of the \uXXXX escape at `bs` (a surrogate pair is joined, a lone surrogate is U+FFFD).
    fn unicode_escape(&mut self, bs: usize) -> SR<char> {
        let rest = &self.bytes[bs..];
        if rest.len() < 6 {
            return Err(if has_escaped_utf16_prefix(rest) { ScanErr::Eof } else { invalid_escape(rest) });
        }
        let Some(hi) = self.hex_at(bs + 2) else {
            return Err(invalid_escape(&rest[..6]));
        };
        self.i = bs + 6;
        if !(0xD800..0xDC00).contains(&hi) {
            return Ok(char::from_u32(hi).unwrap_or('\u{FFFD}'));
        }
        if self.bytes[self.i..].starts_with(b"\\u")
            && let Some(lo) = self.hex_at(self.i + 2).filter(|lo| (0xDC00..0xE000).contains(lo)) {
                self.i += 6;
                return Ok(char::from_u32(0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)).unwrap_or('\u{FFFD}'));
            }
        Ok('\u{FFFD}')
    }

    /// string - after the opening quote; the unquoted text (invalid UTF-8 becomes U+FFFD per byte, like Go).
    fn string(&mut self) -> SR<String> {
        let mut out: Vec<u8> = Vec::new();
        loop {
            let byte = self.next()?;
            match byte {
                b'"' => return Ok(go_string_from_bytes(&out)),
                b'\\' => {
                    let bs = self.i - 1;
                    self.escape(bs, &mut out)?
                }
                0..=0x1f => return Err(self.bad("in string")),
                _ => out.push(byte),
            }
        }
    }

    fn key(&mut self, ctx: &str) -> SR<String> {
        self.skip_ws();
        let byte = self.next()?;
        if byte != b'"' {
            return Err(self.bad(ctx));
        }
        let k = self.string()?;
        self.skip_ws();
        let byte = self.next()?;
        if byte != b':' {
            return Err(self.bad("after object key"));
        }
        Ok(k)
    }

    /// start - parses the beginning of a value: a scalar is returned, a container pushes its frame.
    fn start(&mut self, stack: &mut Vec<Frame>) -> SR<Option<Node>> {
        self.skip_ws();
        let start = self.i;
        let byte = self.next()?;
        let k = match byte {
            b'{' => return self.open_object(stack, start),
            b'[' => return self.open_array(stack, start),
            b'"' => K::Str(self.string()?),
            b't' => self.literal("true").map(|_| K::Bool(true))?,
            b'f' => self.literal("false").map(|_| K::Bool(false))?,
            b'n' => self.literal("null").map(|_| K::Null)?,
            b'-' | b'0'..=b'9' => K::Num(self.number(byte)?),
            _ => return Err(self.bad("looking for beginning of value")),
        };
        Ok(Some(Node { k, start, end: self.i }))
    }

    fn open_object(&mut self, stack: &mut Vec<Frame>, start: usize) -> SR<Option<Node>> {
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Some(Node { k: K::Obj(Vec::new()), start, end: self.i }));
        }
        let k = self.key("looking for beginning of object key string")?;
        stack.push(Frame::Obj(start, Vec::new(), k));
        Ok(None)
    }

    fn open_array(&mut self, stack: &mut Vec<Frame>, start: usize) -> SR<Option<Node>> {
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Some(Node { k: K::Arr(Vec::new()), start, end: self.i }));
        }
        stack.push(Frame::Arr(start, Vec::new()));
        Ok(None)
    }

    /// after_array_element - ',' continues the array (None), ']' closes it.
    fn after_array_element(&mut self, stack: &mut Vec<Frame>, start: usize, elements: Vec<Node>) -> SR<Option<Node>> {
        self.skip_ws();
        match self.next()? {
            b',' => {
                stack.push(Frame::Arr(start, elements));
                Ok(None)
            }
            b']' => Ok(Some(Node { k: K::Arr(elements), start, end: self.i })),
            _ => Err(self.bad("after array element")),
        }
    }

    /// after_object_value - ',' continues the object (None), '}' closes it.
    fn after_object_value(&mut self, stack: &mut Vec<Frame>, start: usize, members: Vec<(String, Node)>) -> SR<Option<Node>> {
        self.skip_ws();
        match self.next()? {
            b',' => {
                let k = self.key("looking for beginning of object key string")?;
                stack.push(Frame::Obj(start, members, k));
                Ok(None)
            }
            b'}' => Ok(Some(Node { k: K::Obj(members), start, end: self.i })),
            _ => Err(self.bad("after object key:value pair")),
        }
    }

    /// attach - hands a finished node to its parent frame; Some(node) once the outermost value is complete.
    fn attach(&mut self, stack: &mut Vec<Frame>, mut node: Node) -> SR<Option<Node>> {
        loop {
            let closed = match stack.pop() {
                None => return Ok(Some(node)),
                Some(Frame::Arr(start, mut elements)) => {
                    elements.push(node);
                    self.after_array_element(stack, start, elements)?
                }
                Some(Frame::Obj(start, mut elements, k)) => {
                    elements.push((k, node));
                    self.after_object_value(stack, start, elements)?
                }
            };
            match closed {
                Some(n) => node = n,
                None => return Ok(None),
            }
        }
    }

    /// step - parses the next value start and attaches what it completes; Some(root) once the value is done.
    fn step(&mut self, stack: &mut Vec<Frame>) -> SR<Option<Node>> {
        self.start(stack)?.map_or(Ok(None), |n| self.attach(stack, n))
    }

    fn value(&mut self) -> SR<Node> {
        let mut stack: Vec<Frame> = Vec::new();
        loop {
            if stack.len() > MAX_DEPTH {
                return Err(ScanErr::Syntax("exceeded max depth".to_string()));
            }
            if let Some(done) = self.step(&mut stack)? {
                return Ok(done);
            }
        }
    }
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

/// go_string_from_bytes - a Go string conversion: every invalid UTF-8 byte becomes U+FFFD.
pub fn go_string_from_bytes(bytes: &[u8]) -> String {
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

/// go_quote - strconv.Quote.
pub fn go_quote(text: &str) -> String {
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
        // no character above U+FFFF is unprintable by `is_print`, so the long form is only a safeguard
        character => {
            let _ = if (character as u32) < 0x10000 { write!(out, "\\u{:04x}", character as u32) } else { write!(out, "\\U{:08x}", character as u32) };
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

/// format_g - strconv 'g' with the shortest digits: %e when the exponent is < -4 or >= 6 (the shortest form uses
/// precision 6 for this decision), else %f.
fn format_g(digits: &str, exp: i32) -> String {
    if !(-4..6).contains(&exp) {
        let mut mantissa = digits[..1].to_string();
        if digits.len() > 1 {
            mantissa.push('.');
            mantissa.push_str(&digits[1..]);
        }
        let sign = if exp < 0 { '-' } else { '+' };
        return format!("{}e{}{:02}", mantissa, sign, exp.abs());
    }
    if exp < 0 {
        return format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits);
    }
    let int_len = exp as usize + 1;
    if digits.len() <= int_len {
        return format!("{}{}", digits, "0".repeat(int_len - digits.len()));
    }
    format!("{}.{}", &digits[..int_len], &digits[int_len..])
}

/// marshaler_err - encoding/json's MarshalerError text.
pub fn marshaler_err(ty: &str, inner: &str) -> String {
    format!("json: error calling MarshalJSON for type {}: {}", ty, inner)
}

// ---------------------------------------------------------------------------------------------
// decode errors
// ---------------------------------------------------------------------------------------------

/// JsonErr - an error of a Go decode: an UnmarshalTypeError (with the root type name and the path of the value) or
/// any other message (custom unmarshaler errors, unknown fields).
#[derive(Clone, Debug)]
pub enum JsonErr {
    Type { value: String, ty: String, st: String, field: String },
    Msg(String),
}

impl JsonErr {
    pub fn msg(message: impl Into<String>) -> JsonErr {
        JsonErr::Msg(message.into())
    }

    /// type_err - UnmarshalTypeError{Value: kind, Type: ty} with no path (a value of the root).
    pub fn type_err(value: &str, ty: &str) -> JsonErr {
        JsonErr::Type { value: value.to_string(), ty: ty.to_string(), st: String::new(), field: String::new() }
    }

    /// text - UnmarshalTypeError.Error() of the json/v2 based encoding/json.
    pub fn text(&self) -> String {
        match self {
            JsonErr::Msg(message) => message.clone(),
            JsonErr::Type { value, ty, st, field } => {
                if st.is_empty() && field.is_empty() {
                    return format!("json: cannot unmarshal {} into Go value of type {}", value, ty);
                }
                // as a heuristic, a path ending in an array index does not say "Go struct field"
                let last = field.rsplit('.').next().unwrap_or("");
                let into = if !last.is_empty() && last.bytes().all(|byte| byte.is_ascii_digit()) { "" } else { "Go struct field " };
                format!("json: cannot unmarshal {} into {}{}.{} of type {}", value, into, st, field, ty)
            }
        }
    }
}

/// pointer_token - a JSON pointer reference token (RFC 6901 escaping).
fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

/// Dec - the state of one Go decoder run: the root type name, the path of the value being decoded, the first
/// (non-fatal) error and DisallowUnknownFields. Decoding continues after an error; the first one is reported.
pub struct Dec {
    pub disallow: bool,
    root: &'static str,
    path: Vec<String>,
    first: Option<JsonErr>,
}

impl Dec {
    pub fn new(root: &'static str, disallow: bool) -> Dec {
        Dec { disallow, root, path: Vec::new(), first: None }
    }

    /// push - descends into an object member (its name as it appears in the input) or an array element.
    pub fn push(&mut self, token: &str) {
        self.path.push(pointer_token(token));
    }

    pub fn pop(&mut self) {
        self.path.pop();
    }

    /// fail - records an error unless one has been recorded already.
    pub fn fail(&mut self, json_error: JsonErr) {
        if self.first.is_none() {
            self.first = Some(json_error);
        }
    }

    /// type_err - records an UnmarshalTypeError for the value at the current path.
    pub fn type_err(&mut self, value: &str, ty: &str) {
        let (state, field) = if self.path.is_empty() { (String::new(), String::new()) } else { (self.root.to_string(), self.path.join(".")) };
        self.fail(JsonErr::Type { value: value.to_string(), ty: ty.to_string(), st: state, field });
    }

    /// finish - the result of Unmarshal: the first recorded error, or the value.
    pub fn finish<T>(self, value: T) -> Result<T, JsonErr> {
        match self.first {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }
}

/// fold_eq - strings.EqualFold for the field name lookup (ASCII, plus the two non-ASCII runes folding to ASCII).
pub fn fold_eq(left: &str, right: &str) -> bool {
    fn fold(character: char) -> char {
        match character {
            '\u{212A}' => 'k',
            '\u{017F}' => 's',
            character => character.to_ascii_lowercase(),
        }
    }
    left.chars().map(fold).eq(right.chars().map(fold))
}

/// field_index - the struct field a JSON key selects: an exact name first, then a case-insensitive one.
pub fn field_index(names: &[&str], key: &str) -> Option<usize> {
    names.iter().position(|n| *n == key).or_else(|| names.iter().position(|n| fold_eq(n, key)))
}
