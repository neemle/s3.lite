use crate::transform::{SecretKey, TransformError};

#[test]
fn a_key_never_shows_its_bytes() {
    assert_eq!(format!("{:?}", SecretKey([7; 32])), "SecretKey(..)");
}

#[test]
fn every_error_says_what_is_wrong() {
    let cases = [
        (TransformError::Damaged("iv"), "damaged transformation metadata: iv"),
        (
            TransformError::Unsupported("scheme"),
            "unsupported transformation: scheme",
        ),
        (TransformError::NotAuthentic, "sealed value is not authentic"),
        (TransformError::Invalid("kind"), "invalid transformation request: kind"),
        (TransformError::OutOfRange, "range outside the object"),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}
