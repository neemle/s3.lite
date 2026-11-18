//! csvparser Writer semantics S3 Select output depends on (DOS-83): a NUL quote character (what an empty
//! `<QuoteCharacter/>` in OutputSerialization selects) is an ordinary quote character, and an invalid field delimiter is an
//! error. Both came out of the end-to-end probe against the Go server (select_probe.py case out14).
use s3lite_s3select::vendor::csvparser::new_writer;

fn write(comma: char, quote: char, escape: char, always: bool, rec: &[&str]) -> (String, bool) {
    let mut out: Vec<u8> = Vec::new();
    let ok = {
        let mut w = new_writer(&mut out);
        w.comma = comma;
        w.quote = quote;
        w.quote_escape = escape;
        w.always_quote = always;
        let rec: Vec<String> = rec.iter().map(std::string::ToString::to_string).collect();
        let r = w.write_from(&rec).is_ok();
        w.flush_pending();
        r
    };
    (String::from_utf8(out).unwrap(), ok)
}

#[test]
fn nul_quote_character_quotes_like_any_other() {
    let (s, ok) = write(',', '\0', '"', false, &["a", "q,1", "b"]);
    assert!(ok);
    assert_eq!(s, "a,\0q,1\0,b\n");
    let (s, _) = write(',', '\0', '"', true, &["x"]);
    assert_eq!(s, "\0x\0\n");
}

#[test]
fn quote_inside_a_quoted_field_is_escaped_with_the_escape_character() {
    let (s, _) = write(',', '"', '\\', false, &["say \"hi\""]);
    assert_eq!(s, "\"say \\\"hi\\\"\"\n");
    let (s, _) = write(',', '"', '"', false, &["say \"hi\""]);
    assert_eq!(s, "\"say \"\"hi\"\"\"\n");
}

#[test]
fn invalid_delimiters_are_rejected() {
    for bad in ['\0', '"', '\r', '\n', '\u{FFFD}'] {
        let (s, ok) = write(bad, '"', '"', false, &["a", "b"]);
        assert!(!ok, "{bad:?}");
        assert_eq!(s, "");
    }
}
