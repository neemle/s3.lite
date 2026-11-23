//! The Go encoding/json emulation: scanner, error texts, quoting, `%v` formatting and decode state.
use s3lite_policy::domain::policy::{
    Dec, JsonErr, K, Node, ScanErr, decode_first, field_index, fold_eq, go_quote,
    go_string_from_bytes, marshal_string, marshaler_err, parse_first, sprint_float, sprint_node,
    unmarshal_node, valid,
};
use base64::Engine as _;
use std::fmt::Write as _;

fn err(input: &str) -> String {
    unmarshal_node(input.as_bytes()).unwrap_err()
}

fn ok(input: &str) -> Node {
    unmarshal_node(input.as_bytes()).unwrap_or_else(|error| panic!("{input}: {error}"))
}

#[test]
fn scanner_builds_a_tree_with_input_ranges() {
    let doc = r#" {"a": [1, 2.5e3, -0, true, null, "s"], "b": {}, "a": []} "#;
    let n = ok(doc);
    assert_eq!(n.kind(), "object");
    let K::Obj(members) = &n.k else { panic!("object expected") };
    assert_eq!(members.len(), 3, "duplicate keys are kept in order");
    assert_eq!(members[0].0, "a");
    let K::Arr(items) = &members[0].1.k else { panic!("array expected") };
    let kinds: Vec<&str> = items.iter().map(s3lite_policy::domain::policy::Node::kind).collect();
    assert_eq!(kinds, ["number", "number", "number", "bool", "null", "string"]);
    assert_eq!(items[1].k, K::Num("2.5e3".into()));
    assert_eq!(items[2].k, K::Num("-0".into()));
    assert_eq!(items[3].k, K::Bool(true));
    assert_eq!(items[5].k, K::Str("s".into()));
    assert_eq!(items[1].raw(doc.as_bytes()), b"2.5e3");
    assert_eq!(members[1].1.k, K::Obj(vec![]));
    assert_eq!(members[2].1.k, K::Arr(vec![]));
    assert_eq!(n.raw(doc.as_bytes()), doc.trim().as_bytes());
    // a range past the end of the data is clamped
    assert_eq!(n.raw(b"{"), b"");
    assert_eq!(ok("false").k, K::Bool(false));
    assert_eq!(ok("0").k, K::Num("0".into()));
    assert_eq!(ok("-12.5E-3").k, K::Num("-12.5E-3".into()));
    assert_eq!(ok("1e+9").k, K::Num("1e+9".into()));
}

#[test]
fn scanner_stops_at_the_first_value() {
    let (n, end) = parse_first(b"{\"a\":1} {\"b\":2}").unwrap();
    assert_eq!(n.kind(), "object");
    assert_eq!(end, 7);
    assert!(matches!(parse_first(b"{"), Err(ScanErr::Eof)));
    assert!(matches!(parse_first(b"]"), Err(ScanErr::Syntax(_))));
    assert_eq!(decode_first(b"  ").unwrap_err(), "EOF");
    assert_eq!(decode_first(b"").unwrap_err(), "EOF");
    assert_eq!(decode_first(b"{\"a\"").unwrap_err(), "unexpected EOF");
    assert_eq!(decode_first(b"]").unwrap_err(), "invalid character ']' looking for beginning of value");
    assert_eq!(decode_first(b"[1] trailing").unwrap().1, 3);
}

#[test]
fn scanner_error_texts() {
    for (input, want) in [
        ("", "unexpected end of JSON input"),
        ("tru", "unexpected end of JSON input"),
        ("trux", "invalid character 'x' in literal true (expecting 'e')"),
        ("nul1", "invalid character '1' in literal null (expecting 'l')"),
        ("fals ", "invalid character ' ' in literal false (expecting 'e')"),
        ("[1,]", "invalid character ']' looking for beginning of value"),
        ("[1 2]", "invalid character '2' after array element"),
        ("{\"a\" 1}", "invalid character '1' after object key"),
        ("{\"a\":1 \"b\":2}", "invalid character '\"' after object key:value pair"),
        ("{1:2}", "invalid character '1' looking for beginning of object key string"),
        ("{\"a\":1,}", "invalid character '}' looking for beginning of object key string"),
        ("{\"a\":1", "unexpected end of JSON input"),
        ("[", "unexpected end of JSON input"),
        ("01", "invalid character '1' after top-level value"),
        ("{} x", "invalid character 'x' after top-level value"),
        ("-", "unexpected end of JSON input"),
        ("-x", "invalid character 'x' in numeric literal"),
        ("1.", "unexpected end of JSON input"),
        ("1.x", "invalid character 'x' in numeric literal"),
        ("1e", "unexpected end of JSON input"),
        ("1e+", "unexpected end of JSON input"),
        ("1e+x", "invalid character 'x' in numeric literal"),
        ("\"abc", "unexpected end of JSON input"),
        ("\"a\tb\"", "invalid character '\\t' in string"),
        ("\"a\nb\"", "invalid character '\\n' in string"),
        ("\"\\x\"", "invalid escape sequence `\\x` in string"),
        ("\"\\", "unexpected end of JSON input"),
        ("\"\\uZZZZ\"", "invalid escape sequence `\\uZZZZ` in string"),
        ("\"\\u12\"", "invalid escape sequence `\\u12\"` in string"),
        ("\"\\u12", "unexpected end of JSON input"),
        ("\"\\ \"", "invalid escape sequence \"\\\\ \" in string"),
        ("\"\\`\"", "invalid escape sequence \"\\\\`\" in string"),
        ("'a'", "invalid character '\\'' looking for beginning of value"),
        ("\u{e9}", "invalid character 'é' looking for beginning of value"),
        ("\u{0}", "invalid character '\\x00' looking for beginning of value"),
    ] {
        assert_eq!(err(input), want, "input {input:?}");
    }
    assert!(!valid(b"{"));
    assert!(valid(b" [1, 2] "));
    assert!(!valid(b"[1,2]]"));
}

#[test]
fn scanner_escape_of_an_invalid_byte_is_quoted() {
    // a backslash followed by a byte that is no escape letter: the replacement character forces quoting
    let error = unmarshal_node(b"\"\\\xff\"").unwrap_err();
    assert_eq!(error, "invalid escape sequence \"\\\\\u{FFFD}\" in string");
    // a backslash followed by a multi-byte character reports the cut-off lead byte the same way
    let error = unmarshal_node("\"\\\u{e9}\"".as_bytes()).unwrap_err();
    assert_eq!(error, "invalid escape sequence \"\\\\\u{FFFD}\" in string");
}

#[test]
fn scanner_invalid_utf8_in_error_text() {
    let error = unmarshal_node(b"\xff").unwrap_err();
    assert_eq!(error, "invalid character '\\xff' looking for beginning of value");
    let error = unmarshal_node(b"\xef\xbf\xbd").unwrap_err();
    assert_eq!(error, "invalid character '\u{FFFD}' looking for beginning of value", "a real replacement character is printed as is");
    let error = unmarshal_node(b"\xef").unwrap_err();
    assert_eq!(error, "invalid character '\u{FFFD}' looking for beginning of value", "a cut-off three byte sequence shows the replacement character");
}

#[test]
fn scanner_truncated_low_surrogate_escape() {
    // a high surrogate followed by an escape that is cut off: the lone surrogate is replaced, the cut-off escape is the error
    let error = unmarshal_node(br#""\ud83d\u12""#).unwrap_err();
    assert!(error.starts_with("invalid escape sequence"), "{error}");
}

#[test]
fn scanner_string_unescaping() {
    assert_eq!(ok(r#""a\"b\\c\/d\b\f\n\r\t""#).k, K::Str("a\"b\\c/d\u{8}\u{c}\n\r\t".into()));
    assert_eq!(ok(r#""\u00e9\u20AC""#).k, K::Str("\u{e9}\u{20ac}".into()));
    assert_eq!(ok(r#""\ud83d\ude00""#).k, K::Str("\u{1F600}".into()), "a surrogate pair joins");
    assert_eq!(ok(r#""\ud83d""#).k, K::Str("\u{FFFD}".into()), "a lone high surrogate");
    assert_eq!(ok(r#""\ud83dx""#).k, K::Str("\u{FFFD}x".into()));
    assert_eq!(ok(r#""\ud83d\u0041""#).k, K::Str("\u{FFFD}A".into()), "a high surrogate followed by a plain escape");
    assert_eq!(ok(r#""\ude00""#).k, K::Str("\u{FFFD}".into()), "a lone low surrogate");
    assert_eq!(unmarshal_node(b"\"a\xffb\"").unwrap().k, K::Str("a\u{FFFD}b".into()), "invalid UTF-8 becomes U+FFFD");
}

#[test]
fn scanner_depth_limit() {
    let deep_ok = format!("{}1{}", "[".repeat(900), "]".repeat(900));
    assert_eq!(ok(&deep_ok).kind(), "array");
    let too_deep = "[".repeat(1_001);
    assert_eq!(err(&too_deep), "exceeded max depth");
}

#[test]
fn go_string_conversion_replaces_invalid_bytes() {
    assert_eq!(go_string_from_bytes(b"plain"), "plain");
    assert_eq!(go_string_from_bytes(b"a\xffb"), "a\u{FFFD}b");
    assert_eq!(go_string_from_bytes(b"\xff\xfe"), "\u{FFFD}\u{FFFD}");
    assert_eq!(go_string_from_bytes(b"\xc3"), "\u{FFFD}");
    assert_eq!(go_string_from_bytes("é".as_bytes()), "é");
    assert_eq!(go_string_from_bytes(b""), "");
}

#[test]
fn quoting_like_strconv() {
    assert_eq!(go_quote("plain"), "\"plain\"");
    assert_eq!(go_quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(go_quote("\u{7}\u{8}\u{c}\n\r\t\u{b}"), "\"\\a\\b\\f\\n\\r\\t\\v\"");
    assert_eq!(go_quote("\u{1}\u{7f}"), "\"\\x01\\x7f\"");
    assert_eq!(go_quote("é😀"), "\"é😀\"");
    assert_eq!(go_quote("\u{200b}\u{ad}\u{feff}"), "\"\\u200b\\u00ad\\ufeff\"");
    assert_eq!(go_quote("a b"), "\"a b\"");
    assert_eq!(go_quote("\u{a0}"), "\"\\u00a0\"", "a no-break space is not printable");
    assert_eq!(go_quote(""), "\"\"");
}

#[test]
fn json_string_escaping_like_marshal() {
    let enc = |text: &str| {
        let mut out = String::new();
        marshal_string(text, &mut out);
        out
    };
    assert_eq!(enc("plain"), "\"plain\"");
    assert_eq!(enc("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(enc("\n\r\t\u{8}\u{c}"), "\"\\n\\r\\t\\b\\f\"");
    assert_eq!(enc("<>&"), "\"\\u003c\\u003e\\u0026\"");
    assert_eq!(enc("\u{2028}\u{2029}"), "\"\\u2028\\u2029\"");
    assert_eq!(enc("\u{1}\u{1f}"), "\"\\u0001\\u001f\"");
    assert_eq!(enc("é😀"), "\"é😀\"");
}

#[test]
fn percent_v_formatting_of_decoded_values() {
    let value = |text: &str| sprint_node(&ok(text));
    assert_eq!(value("null"), "<nil>");
    assert_eq!(value("true"), "true");
    assert_eq!(value("\"s\""), "s");
    assert_eq!(value("[1,\"a\",[true]]"), "[1 a [true]]");
    assert_eq!(value(r#"{"b":2,"a":{"c":null}}"#), "map[a:map[c:<nil>] b:2]");
    assert_eq!(value(r#"{"a":1,"a":2}"#), "map[a:2]", "the last duplicate wins");
    for (count, want) in [
        ("0", "0"),
        ("-0", "-0"),
        ("1", "1"),
        ("1.5", "1.5"),
        ("-2.5", "-2.5"),
        ("100000", "100000"),
        ("123456", "123456"),
        ("1234567", "1.234567e+06"),
        ("1000000", "1e+06"),
        ("0.0001", "0.0001"),
        ("0.00001", "1e-05"),
        ("0.000123", "0.000123"),
        ("123456789", "1.23456789e+08"),
        ("1e21", "1e+21"),
        ("1.5e-7", "1.5e-07"),
        ("12.375", "12.375"),
    ] {
        assert_eq!(value(count), want, "number {count}");
    }
    assert_eq!(value("1e999"), "+Inf", "an overflowing literal is infinite");
    assert_eq!(value("-1e999"), "-Inf");
    assert_eq!(sprint_float(f64::INFINITY), "+Inf");
    assert_eq!(sprint_float(f64::NEG_INFINITY), "-Inf");
    assert_eq!(sprint_float(0.0), "0");
    assert_eq!(sprint_float(-0.0), "-0");
}

#[test]
fn marshaler_errors_are_wrapped() {
    assert_eq!(marshaler_err("*policy.Foo", "bad"), "json: error calling MarshalJSON for type *policy.Foo: bad");
}

#[test]
fn type_errors_render_with_their_path() {
    assert_eq!(JsonErr::type_err("string", "int").text(), "json: cannot unmarshal string into Go value of type int");
    assert_eq!(JsonErr::msg("custom").text(), "custom");
    let mut dec = Dec::new("root", false);
    dec.type_err("number", "string");
    assert_eq!(dec.finish(()).unwrap_err().text(), "json: cannot unmarshal number into Go value of type string");

    let mut dec = Dec::new("root", false);
    dec.push("Statement");
    dec.push("0");
    dec.push("Effect");
    dec.type_err("number", "policy.Effect");
    let text = dec.finish(()).unwrap_err().text();
    assert_eq!(text, "json: cannot unmarshal number into Go struct field root.Statement.0.Effect of type policy.Effect");

    // a path that ends in an array index does not say "struct field"
    let mut dec = Dec::new("root", false);
    dec.push("List");
    dec.push("3");
    dec.type_err("string", "int");
    assert_eq!(dec.finish(()).unwrap_err().text(), "json: cannot unmarshal string into root.List.3 of type int");

    // tokens are escaped like JSON pointers and the first error wins
    let mut dec = Dec::new("root", true);
    assert!(dec.disallow);
    dec.push("a/b~c");
    dec.type_err("bool", "string");
    dec.pop();
    dec.fail(JsonErr::msg("second"));
    dec.type_err("null", "int");
    assert_eq!(dec.finish(1).unwrap_err().text(), "json: cannot unmarshal bool into Go struct field root.a~1b~0c of type string");

    assert_eq!(Dec::new("root", false).finish(5).unwrap(), 5);
}

#[test]
fn field_lookup_folds_case() {
    let names = ["Sid", "Effect", "Action"];
    assert_eq!(field_index(&names, "Effect"), Some(1));
    assert_eq!(field_index(&names, "effect"), Some(1));
    assert_eq!(field_index(&names, "ACTION"), Some(2));
    assert_eq!(field_index(&names, "nothing"), None);
    assert!(fold_eq("Kelvin", "\u{212A}elvin"), "the Kelvin sign folds to k");
    assert!(fold_eq("stop", "\u{17F}top"), "the long s folds to s");
    assert!(!fold_eq("ab", "abc"));
    assert!(!fold_eq("ab", "ac"));
    assert!(fold_eq("", ""));
}
