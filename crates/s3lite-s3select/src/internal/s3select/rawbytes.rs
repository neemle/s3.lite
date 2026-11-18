//! Strings that carry bytes which are not UTF-8. A Go string keeps them as they are; a Rust `String` cannot, so every
//! byte of 0x80..=0xFF that is not part of a valid UTF-8 sequence is held as the private use character U+10FF00 + byte
//! (the S3 Select JSON reader makes them, one per invalid byte like Go's range loop sees them). json.Marshal turns them
//! into U+FFFD (the values of a JSON record, nested values in CSV); the key of an object and a CSV field get the byte
//! back. DOS-83.

const BASE: u32 = 0x10FF00;

/// The char that stands for an invalid byte.
pub(crate) fn byte_char(byte: u8) -> char {
    char::from_u32(BASE + byte as u32).expect("private use plane")
}

/// The byte a char stands for, if it is one of the stand-ins.
pub(crate) fn char_byte(character: char) -> Option<u8> {
    let code_point = character as u32;
    (BASE + 0x80..=BASE + 0xFF).contains(&code_point).then(|| (code_point - BASE) as u8)
}

/// bytes -> String: valid sequences stay, each invalid byte becomes its stand-in.
pub(crate) fn bytes_to_string(mut bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                out.push_str(text);
                return out;
            }
            Err(error) => {
                let (good, rest) = bytes.split_at(error.valid_up_to());
                out.push_str(std::str::from_utf8(good).expect("valid prefix"));
                out.push(byte_char(rest[0]));
                bytes = &rest[1..];
            }
        }
    }
}

/// strings.ToLower / ToUpper see an invalid byte as utf8.RuneError and write U+FFFD for it.
pub(crate) fn stand_ins_to_replacement(text: &str) -> String {
    text.chars()
        .map(|character| if char_byte(character).is_some() { '\u{FFFD}' } else { character })
        .collect()
}

// the 4 bytes of a stand-in are F4 8F (BE|BF) xx
fn stand_in_at(bytes: &[u8], i: usize) -> Option<u8> {
    if bytes[i] == 0xF4 && i + 4 <= bytes.len() && bytes[i + 1] == 0x8F && (bytes[i + 2] == 0xBE || bytes[i + 2] == 0xBF) {
        std::str::from_utf8(&bytes[i..i + 4])
            .ok()
            .and_then(|text| text.chars().next())
            .and_then(char_byte)
    } else {
        None
    }
}

/// The bytes of a written record: the stand-ins become the raw byte (`raw`, CSV) or U+FFFD (JSON).
pub fn restore(bytes: &[u8], raw: bool) -> Option<Vec<u8>> {
    if !bytes.contains(&0xF4) {
        return None;
    }
    let (mut out, mut i, mut changed) = (Vec::with_capacity(bytes.len()), 0, false);
    while i < bytes.len() {
        match stand_in_at(bytes, i) {
            Some(x) => {
                changed = true;
                if raw {
                    out.push(x);
                } else {
                    out.extend_from_slice("\u{FFFD}".as_bytes());
                }
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    changed.then_some(out)
}
