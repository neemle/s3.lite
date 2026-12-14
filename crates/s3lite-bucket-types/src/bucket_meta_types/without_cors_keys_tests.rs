//! A stored metadata document that is damaged is refused when its CORS keys are to be left out, not cut short.
use super::without_cors_keys;

#[test]
fn a_damaged_document_is_not_rewritten_without_its_cors_keys() {
    for (damaged, what) in [
        (&[0x01_u8][..], "no map"),
        (&[0x81, 0xc0, 0xc0][..], "a key that is not a string"),
        (&[0x81, 0xa1, b'k'][..], "a key without a value"),
    ] {
        assert!(without_cors_keys(damaged).is_err(), "{what}");
    }
}
