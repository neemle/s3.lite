use super::support::{hmac, object_key, open_package, transform};
use md5::{Digest, Md5};
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::{SecretKey, SseKind, TransformError};

const SOURCE: [u8; 16] = [0x6B; 16];

fn stored() -> String {
    transform().stored_etag(&object_key(), &SOURCE).expect("seal")
}

#[test]
fn a_stored_etag_is_the_sealed_source_in_hex() {
    let text = stored();
    assert_eq!(text.len(), 96);
    assert_eq!(text, text.to_ascii_lowercase());
    let key = hmac(&object_key().0, &[b"SSE-etag"]);
    assert_eq!(open_package(&key, &hex::decode(&text).expect("hex")), SOURCE);
}

#[test]
fn an_empty_source_stays_empty() {
    assert_eq!(transform().stored_etag(&object_key(), &[]), Ok(String::new()));
}

#[test]
fn a_managed_key_object_shows_the_source_and_the_others_the_package_tag() {
    let text = stored();
    let managed = transform().client_etag(SseKind::Managed, Some(&object_key()), &text);
    assert_eq!(managed, Ok(hex::encode(SOURCE)));
    for kind in [SseKind::Kms, SseKind::Customer] {
        let shown = transform().client_etag(kind, None, &text);
        assert_eq!(shown, Ok(text[64..].to_string()));
    }
}

#[test]
fn a_multipart_or_unsealed_value_is_shown_as_stored() {
    let plain = hex::encode(SOURCE);
    for text in ["0123456789abcdef0123456789abcdef-3", plain.as_str(), "aabb", ""] {
        for kind in [SseKind::Managed, SseKind::Kms, SseKind::Customer] {
            let shown = transform().client_etag(kind, None, text);
            assert_eq!(shown, Ok(text.to_string()));
        }
    }
}

#[test]
fn a_value_that_is_no_hex_text_is_shown_as_stored() {
    let long = "not a hex text, and longer than thirty-two characters";
    for text in ["not hex", "abc", long] {
        for kind in [SseKind::Managed, SseKind::Kms, SseKind::Customer] {
            let shown = transform().client_etag(kind, Some(&object_key()), text);
            assert_eq!(shown, Ok(text.to_string()));
        }
    }
}

#[test]
fn a_managed_key_object_needs_its_object_key() {
    let shown = transform().client_etag(SseKind::Managed, None, &stored());
    assert_eq!(shown, Err(TransformError::Invalid("object key required")));
}

#[test]
fn a_managed_value_that_does_not_open_is_shown_as_stored() {
    let mut bytes = hex::decode(stored()).expect("hex");
    bytes[20] ^= 1;
    let text = hex::encode(bytes);
    let shown = transform().client_etag(SseKind::Managed, Some(&object_key()), &text);
    assert_eq!(shown, Ok(text));
}

#[test]
fn a_multipart_etag_digests_the_bytes_of_the_part_etags() {
    let parts = [hex::encode(SOURCE), "part two".to_string()];
    let joined = [SOURCE.to_vec(), b"part two".to_vec()].concat();
    let wanted = format!("{}-2", hex::encode(Md5::digest(joined)));
    assert_eq!(transform().multipart_etag(&[&parts[0], &parts[1]]), wanted);
}

#[test]
fn quotes_around_a_part_etag_are_not_digested() {
    let bare = [hex::encode(SOURCE), "part two".to_string()];
    let quoted = [format!("\"{}\"", bare[0]), format!("\"{}\"", bare[1])];
    let wanted = transform().multipart_etag(&[&bare[0], &bare[1]]);
    assert_eq!(transform().multipart_etag(&[&quoted[0], &quoted[1]]), wanted);
}

#[test]
fn the_etag_of_a_managed_object_is_opened_or_shown_as_stored_without_an_error() {
    let text = stored();
    assert_eq!(transform().managed_etag(&object_key(), &text), hex::encode(SOURCE));
    assert_eq!(transform().managed_etag(&object_key(), &text), transform().client_etag(SseKind::Managed, Some(&object_key()), &text).unwrap());
    let plain = hex::encode(SOURCE);
    for text in ["0123456789abcdef0123456789abcdef-3", plain.as_str(), "not hex", ""] {
        assert_eq!(transform().managed_etag(&object_key(), text), text);
    }
    let other = SecretKey(hmac(&object_key().0, &[b"another object"]));
    assert_eq!(transform().managed_etag(&other, &text), text);
}

#[test]
fn an_unsealed_hex_etag_of_a_managed_object_is_shown_in_lower_case() {
    // the ETag of an object that was never sealed is an MD5 digest: the way it was written is not the way it is shown
    for (stored, shown) in [("0123456789ABCDEF0123456789ABCDEF", "0123456789abcdef0123456789abcdef"), ("ABCDEF", "abcdef")] {
        assert_eq!(transform().managed_etag(&object_key(), stored), shown);
    }
    // a value that is no hex text, or too long to be a digest and not sealed, is shown as written
    for text in ["ABCDEG", "0123456789ABCDEF0123456789ABCDEF-3"] {
        assert_eq!(transform().managed_etag(&object_key(), text), text);
    }
}
