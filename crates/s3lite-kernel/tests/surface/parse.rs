use s3lite_kernel::domain::kernel::parse::{parse_bool};

#[test]
fn accepts_the_reference_spellings() {
    for text in ["1", "t", "T", "TRUE", "true", "True"] {
        assert_eq!(parse_bool(text), Ok(true), "{text}");
    }
    for text in ["0", "f", "F", "FALSE", "false", "False"] {
        assert_eq!(parse_bool(text), Ok(false), "{text}");
    }
}

#[test]
fn rejects_everything_else() {
    for text in ["", "yes", "on", "tRuE", " true", "2"] {
        assert!(parse_bool(text).is_err(), "{text:?}");
    }
}
