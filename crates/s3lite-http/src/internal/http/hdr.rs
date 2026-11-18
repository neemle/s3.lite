//! Header values the way the handlers read and write them: a value is any byte sequence on the wire and a Go string in the
//! code (`s3lite_msgp::GoStringFromBytes` keeps every byte, a plain text is unchanged), a name matches without regard to case.
//! `http::HeaderMap` itself reads only visible ASCII as text, which user metadata is not.
use http::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashMap;
use s3lite_msgp::{go_string_from_bytes, go_string_to_bytes};

/// The first value of the header ("" when it is absent).
pub fn get(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).map(|header_value| go_string_from_bytes(header_value.as_bytes())).unwrap_or_default()
}

/// All values of the header in the order they were added.
pub fn values(headers: &HeaderMap, name: &str) -> Vec<String> {
    headers.get_all(name).iter().map(|header_value| go_string_from_bytes(header_value.as_bytes())).collect()
}

/// Every (name, value) pair, the name in lower case and the value as a Go string.
pub fn pairs(headers: &HeaderMap) -> impl Iterator<Item = (&str, String)> {
    headers.iter().map(|(name, value)| (name.as_str(), go_string_from_bytes(value.as_bytes())))
}

fn entry(name: &str, value: &str) -> Option<(HeaderName, HeaderValue)> {
    let name = HeaderName::from_bytes(name.as_bytes()).ok()?;
    Some((name, HeaderValue::from_bytes(&go_string_to_bytes(value)).ok()?))
}

/// Makes `value` the only value of the header (a name or value HTTP cannot carry is left out).
pub fn set(headers: &mut HeaderMap, name: impl AsRef<str>, value: impl AsRef<str>) {
    if let Some((name, value)) = entry(name.as_ref(), value.as_ref()) {
        headers.insert(name, value);
    }
}

/// Appends a value to the header (a name or value HTTP cannot carry is left out).
pub fn add(headers: &mut HeaderMap, name: impl AsRef<str>, value: impl AsRef<str>) {
    if let Some((name, value)) = entry(name.as_ref(), value.as_ref()) {
        headers.append(name, value);
    }
}

/// The headers as Go's `http.Header` held them: names in their canonical spelling (`X-Amz-Meta-Key`), one entry per name with
/// all its values as Go strings. For the code that matches or reports the names themselves (condition keys, user metadata).
pub type GoMap = HashMap<String, Vec<String>>;

/// The headers as a [`GoMap`].
pub fn go_map(headers: &HeaderMap) -> GoMap {
    let mut out = GoMap::with_capacity(headers.keys_len());
    for (name, value) in headers {
        out.entry(canonical_key(name.as_str())).or_default().push(go_string_from_bytes(value.as_bytes()));
    }
    out
}

/// The first value of a name in a [`GoMap`] ("" when it is absent).
pub fn go_get(map: &GoMap, name: &str) -> String {
    map.get(&canonical_key(name)).and_then(|values| values.first()).cloned().unwrap_or_default()
}

/// All values of a name in a [`GoMap`], if it has the name.
pub fn go_values<'a>(map: &'a GoMap, name: &str) -> Option<&'a Vec<String>> {
    map.get(&canonical_key(name))
}

/// Does the [`GoMap`] have the name?
pub fn go_has(map: &GoMap, name: &str) -> bool {
    map.contains_key(&canonical_key(name))
}

/// Removes a name from a [`GoMap`].
pub fn go_remove(map: &mut GoMap, name: &str) {
    map.remove(&canonical_key(name));
}

/// The spelling of a header name in Go's `textproto.CanonicalMIMEHeaderKey`: `Content-Type`, `X-Amz-Meta-Key` (a name with a
/// byte a header cannot hold is returned as it is).
pub fn canonical_key(text: &str) -> String {
    let token = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    if !text.bytes().all(token) {
        return text.to_string();
    }
    let mut upper = true;
    text.chars()
        .map(|character| {
            let out = if upper { character.to_ascii_uppercase() } else { character.to_ascii_lowercase() };
            upper = character == '-';
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_without_case_and_values_keep_their_bytes() {
        let mut headers = HeaderMap::new();
        set(&mut headers, "X-Amz-Meta-Key", "caf\u{e9}");
        add(&mut headers, "x-amz-meta-key", "two");
        headers.append("x-amz-meta-raw", HeaderValue::from_bytes(&[0x61, 0xff]).unwrap());
        assert_eq!(get(&headers, "X-AMZ-META-KEY"), "caf\u{e9}");
        assert_eq!(values(&headers, "x-amz-meta-key"), ["caf\u{e9}", "two"]);
        let raw = get(&headers, "X-Amz-Meta-Raw");
        assert_eq!(&*go_string_to_bytes(&raw), &[0x61, 0xff]);
        assert_eq!(get(&headers, "absent"), "");
    }

    #[test]
    fn set_replaces_and_a_bad_name_is_left_out() {
        let mut headers = HeaderMap::new();
        add(&mut headers, "ETag", "a");
        set(&mut headers, "etag", "b");
        set(&mut headers, "bad name", "x");
        assert_eq!(values(&headers, "ETag"), ["b"]);
        assert_eq!(headers.len(), 1);
    }

    #[test]
    fn canonical_key_is_the_go_spelling() {
        assert_eq!(canonical_key("x-amz-META-key"), "X-Amz-Meta-Key");
        assert_eq!(canonical_key("with space"), "with space");
    }
}
