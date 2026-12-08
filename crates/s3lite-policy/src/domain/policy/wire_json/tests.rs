use super::*;

#[test]
fn the_scanner_keeps_duplicate_members_scalar_text_and_original_byte_ranges() {
    let data = b" \t\r\n{\"b\" : [null, true, false, -0, -12.50e-1, 4E+2, 7e2, {}, []], \"b\": \"end\"}  false";
    let (node, offset) = decode_first(data).unwrap();
    assert_eq!(&data[offset..], b"  false");
    assert_eq!(node.raw(data), &data[4..offset]);
    let K::Obj(entries) = &node.k else {
        panic!("expected an object")
    };
    assert_eq!(entries[0].0, "b");
    assert_eq!(entries[1].0, "b");
    let K::Arr(values) = &entries[0].1.k else {
        panic!("expected an array")
    };
    assert_eq!(
        values.iter().map(Node::kind).collect::<Vec<_>>(),
        [
            "null", "bool", "bool", "number", "number", "number", "number", "object", "array"
        ]
    );
    assert_eq!(values[4].k, K::Num("-12.50e-1".to_owned()));
    assert_eq!(values[4].raw(data), b"-12.50e-1");
    assert_eq!(values[4].raw(&data[..values[4].start]), b"");
    assert_eq!(entries[1].1.kind(), "string");
    assert_eq!(entries[1].1.raw(data), b"\"end\"");
    assert_eq!(
        sprint_node(&entries[0].1),
        "[<nil> true false -0 -1.25 400 700 map[] []]"
    );
    assert_eq!(sprint_node(&node), "map[b:end]");
    assert_eq!(decode_first(&data[offset..]).unwrap().0.k, K::Bool(false));
    assert!(unmarshal_node(data).unwrap_err().ends_with("after top-level value"));
    assert!(valid(&data[..offset]));
    assert!(!valid(data));
}

#[test]
fn malformed_json_identifies_the_token_and_stream_decoding_reports_truncation() {
    for (input, diagnostic) in [
        ("null x", "invalid character 'x' after top-level value"),
        ("nuLl", "invalid character 'L' in literal null (expecting 'l')"),
        ("-x", "invalid character 'x' in numeric literal"),
        ("1.e0", "invalid character 'e' in numeric literal"),
        ("[0e+]", "invalid character ']' in numeric literal"),
        ("[1 2]", "invalid character '2' after array element"),
        ("{\"a\": 1 2}", "invalid character '2' after object key:value pair"),
        (
            "{x: 1}",
            "invalid character 'x' looking for beginning of object key string",
        ),
        ("{\"a\" 1}", "invalid character '1' after object key"),
        ("[1, ]", "invalid character ']' looking for beginning of value"),
        ("'a'", "invalid character '\\'' looking for beginning of value"),
        ("-\"", "invalid character '\"' in numeric literal"),
    ] {
        assert_eq!(unmarshal_node(input.as_bytes()).unwrap_err(), diagnostic, "{input:?}");
        if !input.starts_with("null ") {
            assert_eq!(decode_first(input.as_bytes()).unwrap_err(), diagnostic, "{input:?}");
        }
    }
    for input in [
        "-",
        "1.",
        "1e+",
        "fal",
        "tru",
        "[1",
        "{\"a\"",
        "{\"a\": 1",
        "{\"a\": 1,",
        "{\"a",
        "[",
        "{",
        "\"x",
        "\"x\\",
    ] {
        assert_eq!(
            unmarshal_node(input.as_bytes()).unwrap_err(),
            "unexpected end of JSON input",
            "{input:?}"
        );
        assert_eq!(
            decode_first(input.as_bytes()).unwrap_err(),
            "unexpected EOF",
            "{input:?}"
        );
    }
    assert_eq!(decode_first(b" \n\t\r").unwrap_err(), "EOF");
    assert!(unmarshal_node(&[0xff]).unwrap_err().contains("'\\xff'"));
    assert!(unmarshal_node("é".as_bytes()).unwrap_err().contains("'é'"));
    assert!(unmarshal_node("�".as_bytes()).unwrap_err().contains("'�'"));
    assert!(unmarshal_node(&[0xef]).unwrap_err().contains("'�'"));
    let mut too_deep = vec![b'['; super::constants::MAX_DEPTH + 2];
    too_deep.extend(std::iter::repeat_n(b']', super::constants::MAX_DEPTH + 2));
    assert_eq!(unmarshal_node(&too_deep).unwrap_err(), "exceeded max depth");
}

#[test]
fn json_strings_decode_escapes_and_replace_invalid_unicode() {
    let node = unmarshal_node(br#""\"\\\/\b\f\n\r\t\u00e9\uD83D\uDE80\uDC00\uD800\u0020\uD800""#).unwrap();
    assert_eq!(node.k, K::Str("\"\\/\x08\x0c\n\r\té🚀�� �".to_owned()));
    let bytes = b"\"good\xf0\x9f\"";
    assert_eq!(unmarshal_node(bytes).unwrap().k, K::Str("good��".to_owned()));
    assert_eq!(
        unmarshal_node(b"\"line\nbreak\"").unwrap_err(),
        "invalid character '\\n' in string"
    );
    for (text, diagnostic) in [
        (r#""\q""#, r#"invalid escape sequence `\q` in string"#),
        (r#""\`""#, r#"invalid escape sequence "\\`" in string"#),
        (r#""\uXY00""#, r#"invalid escape sequence `\uXY00` in string"#),
        (r#""\uXYZ"#, r#"invalid escape sequence `\uXYZ` in string"#),
        (r#""\u123"#, "unexpected end of JSON input"),
        (r#""\uD800\u1"#, "unexpected end of JSON input"),
    ] {
        assert_eq!(unmarshal_node(text.as_bytes()).unwrap_err(), diagnostic, "{text:?}");
    }
    for escape in ["\\ ", "\\\u{0001}", "\\\u{200b}", "\\�"] {
        let doc = format!("\"{escape}\"");
        let error = unmarshal_node(doc.as_bytes()).unwrap_err();
        assert!(
            error.starts_with("invalid escape sequence \""),
            "{doc:?} gave {error:?}"
        );
    }
}

#[test]
fn reference_diagnostics_and_json_output_use_their_respective_string_escapes() {
    let raw = "\"\\\x07\x08\x0c\n\r\t\x0b\x00\x7f é🚀\u{ad}\u{200b}\u{a0}<>&\u{2028}\u{2029}";
    assert_eq!(
        wire_quote(raw),
        r#""\"\\\a\b\f\n\r\t\v\x00\x7f é🚀\u00ad\u200b\u00a0<>&\u2028\u2029""#
    );
    let mut encoded = String::new();
    marshal_string(raw, &mut encoded);
    assert!(encoded.starts_with(r#""\"\\\u0007\b\f\n\r\t\u000b\u0000"#));
    assert!(encoded.ends_with(r#"\u003c\u003e\u0026\u2028\u2029""#));
    assert_eq!(unmarshal_node(encoded.as_bytes()).unwrap().k, K::Str(raw.to_owned()));
    assert_eq!(field_index(&["Statement", "statement"], "statement"), Some(1));
    assert_eq!(field_index(&["Statement"], "ſTATEMENT"), Some(0));
    assert_eq!(field_index(&["Key"], "KEY"), Some(0));
    assert_eq!(field_index(&["Key"], "unknown"), None);
}

#[test]
fn reference_numbers_choose_fixed_and_scientific_format_at_the_documented_thresholds() {
    for (input, displayed) in [
        ("0", "0"),
        ("-0", "-0"),
        ("0.0001", "0.0001"),
        ("0.0000125", "1.25e-05"),
        ("123.25", "123.25"),
        ("999999", "999999"),
        ("1000000", "1e+06"),
        ("-1250000", "-1.25e+06"),
        ("1e400", "+Inf"),
        ("-1e400", "-Inf"),
    ] {
        let node = unmarshal_node(input.as_bytes()).unwrap();
        assert_eq!(sprint_node(&node), displayed, "{input}");
    }
}
