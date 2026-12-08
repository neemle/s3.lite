//! The canonical spelling of an HTTP header name, as Go's `textproto.CanonicalMIMEHeaderKey` writes it.
#![warn(unused_must_use)]

/// `textproto.CanonicalMIMEHeaderKey`: the first letter and every letter after a hyphen upper case, the others lower
/// case (`x-amz-date` becomes `X-Amz-Date`). A key with a byte that is not an RFC 7230 token character (a space, say)
/// is returned as it is.
pub fn canonical_mime_key(key: &str) -> String {
    if !key.bytes().all(is_token_byte) {
        return key.to_string();
    }
    let mut upper = true;
    key.chars()
        .map(|count| {
            let out = if upper { count.to_ascii_uppercase() } else { count.to_ascii_lowercase() };
            upper = count == '-';
            out
        })
        .collect()
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(byte, b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

#[cfg(test)]
mod tests {
    use super::canonical_mime_key;

    #[test]
    fn canonicalises_like_the_reference() {
        assert_eq!(canonical_mime_key("x-amz-date"), "X-Amz-Date");
        assert_eq!(canonical_mime_key("CONTENT-type"), "Content-Type");
        assert_eq!(canonical_mime_key("etag"), "Etag");
        assert_eq!(canonical_mime_key(""), "");
    }

    #[test]
    fn a_key_with_a_non_token_byte_is_left_alone() {
        assert_eq!(canonical_mime_key("bad key"), "bad key");
        assert_eq!(canonical_mime_key("x-é"), "x-é");
    }
}
