#[test]
fn sql_patterns_and_text_ranges_respect_unicode_and_literal_wildcards() {
    use super::super::parser::TrimWhere;
    use super::super::stringfuncs::{eval_sql_like, eval_sql_substring, eval_sql_trim};

    for (text, pattern, expected) in [
        ("a🙂c", "a_c", true),
        ("ab🙂c", "a_c", false),
        ("a_c", "a!_c", true),
        ("a%c", "a!%c", true),
        ("a!c", "a!!c", true),
        ("abc", "%b%", true),
        ("abc", "%z%", false),
        ("abc", "abc%", true),
        ("abc", "abz%", false),
        ("abc", "%bc", true),
        ("", "_", false),
        ("a", "a_", false),
    ] {
        assert_eq!(
            eval_sql_like(text, pattern, '!').unwrap(),
            expected,
            "{text:?} LIKE {pattern:?}"
        );
    }
    for pattern in ["a!", "a!x"] {
        assert_eq!(
            eval_sql_like("abc", pattern, '!').unwrap_err().to_string(),
            "Malformed escape sequence in LIKE clause"
        );
    }

    assert_eq!(eval_sql_substring("a🙂é", 2, Some(1)), "🙂");
    assert_eq!(eval_sql_substring("a🙂é", 0, Some(99)), "a🙂é");
    assert_eq!(eval_sql_substring("a🙂é", 3, None), "é");
    assert_eq!(eval_sql_substring("a🙂é", 4, None), "");
    assert_eq!(eval_sql_trim(None, "", "  body  ").unwrap(), "body");
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Both), "🙂x", "🙂xbodyx🙂").unwrap(),
        "body"
    );
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Leading), "🙂x", "🙂xbodyx🙂").unwrap(),
        "bodyx🙂"
    );
    assert_eq!(
        eval_sql_trim(Some(TrimWhere::Trailing), "🙂x", "🙂xbodyx🙂").unwrap(),
        "🙂xbody"
    );
    assert!(eval_sql_trim(Some(TrimWhere::Misspelled), "x", "xbody").is_err());
}
