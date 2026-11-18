//! The grammar compiler and the strconv texts of the engine, on small grammars of their own.
use super::build::{Conv, FieldDef, Grammar, StructDef};
use super::goquote::{check_float, parse_int_base0, quote, quote_rune};
use super::tags::{lex_tag, Tk};

/// A grammar of one struct `S` with one field `F` tagged `tag`, the field of the struct `Other` named `target` if given.
fn grammar(tag: &'static str, target: Option<&'static str>, symbols: &[&str]) -> Result<Grammar, String> {
    let fields: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "F", tag, target, conv: Conv::None }]));
    let other: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "G", tag: "\"x\"", target: None, conv: Conv::None }]));
    let defs = [StructDef { name: "S", fields }, StructDef { name: "Other", fields: other }];
    Grammar::build("S", &defs, symbols)
}

fn error_of(tag: &'static str) -> String {
    grammar(tag, None, &["Ident", "Int"]).err().unwrap_or_else(|| panic!("{tag:?} compiles"))
}

#[test]
fn a_tag_of_every_kind_of_term_compiles() {
    for tag in ["\"a\"", "\"a\" \"b\"", "\"a\" | \"b\"", "\"a\"?", "\"a\"*", "\"a\"+", "\"a\"!", "[\"a\"]", "{\"a\"}", "(\"a\" | \"b\") \"c\"", "@Ident", "@\"a\"", "@(\"a\")", "Int", "\"a\":Ident"] {
        assert!(grammar(tag, None, &["Ident", "Int"]).is_ok(), "{tag}");
    }
    assert!(grammar("@@", Some("Other"), &[]).is_ok());
}

#[test]
fn a_grammar_names_the_struct_it_cannot_find() {
    let fields: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "F", tag: "@@", target: Some("Nowhere"), conv: Conv::None }]));
    let defs = [StructDef { name: "S", fields }];
    assert_eq!(Grammar::build("S", &defs, &[]).unwrap_err(), "unknown struct Nowhere");
    assert_eq!(Grammar::build("Missing", &[], &[]).unwrap_err(), "unknown struct Missing");
}

#[test]
fn malformed_tags_are_rejected_with_a_reason() {
    assert!(error_of("\"unterminated").starts_with("unterminated string in tag"));
    assert_eq!(error_of(""), "alternative expression cannot be empty");
    assert_eq!(error_of("()"), "alternative expression cannot be empty");
    assert_eq!(error_of("\"a\" |"), "alternative expression cannot be empty");
    assert_eq!(error_of("\"a\" )"), "unexpected input in S");
    assert_eq!(error_of("*"), "modifier without a term");
    assert_eq!(error_of("!\"a\""), "negation is not supported");
    assert_eq!(error_of("(\"a\""), "expected )");
    assert_eq!(error_of("[\"a\""), "expected ]");
    assert_eq!(error_of("{\"a\" )"), "expected }");
    assert_eq!(error_of("Unknown"), "unknown token type \"Unknown\"");
    assert!(error_of("\"a\":Unknown").starts_with("bad literal type constraint"));
    assert!(error_of("\"a\":").starts_with("bad literal type constraint"));
    assert_eq!(error_of("@@"), "S.F: @@ without a target");
}

#[test]
fn tags_are_split_into_strings_names_and_characters() {
    assert_eq!(
        lex_tag("@\"a\\\"b\" | Ident_1 ?").unwrap(),
        vec![Tk::Ch('@'), Tk::Str("a\"b".to_string()), Tk::Ch('|'), Tk::Ident("Ident_1".to_string()), Tk::Ch('?')]
    );
    assert_eq!(lex_tag("  ").unwrap(), vec![]);
    assert!(lex_tag("\"open").unwrap_err().contains("unterminated string"));
    assert!(lex_tag("\"trailing escape\\").is_err());
}

#[test]
fn quoting_follows_strconv() {
    assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(quote("\u{7}\u{8}\u{c}\n\r\t\u{b}"), "\"\\a\\b\\f\\n\\r\\t\\v\"");
    assert_eq!(quote("\u{1}\u{7f}"), "\"\\x01\\x7f\"");
    assert_eq!(quote("\u{e9}\u{20ac}"), "\"\u{e9}\u{20ac}\"");
    assert_eq!(quote("\u{ad}\u{200b}\u{feff}\u{e000}"), "\"\\u00ad\\u200b\\ufeff\\ue000\"");
    assert_eq!(quote("\u{a0}\u{2028}"), "\"\\u00a0\\u2028\"");
    assert_eq!(quote("\u{1f600}"), "\"\u{1f600}\"");
    assert_eq!(quote_rune('\''), "'\\''");
    assert_eq!(quote_rune('"'), "'\"'");
    assert_eq!(quote_rune('\n'), "'\\n'");
    assert_eq!(quote_rune('x'), "'x'");
}

#[test]
fn integers_are_read_in_base_zero_and_floats_checked_for_overflow() {
    assert_eq!(parse_int_base0("0"), Ok(0));
    assert_eq!(parse_int_base0("42"), Ok(42));
    assert_eq!(parse_int_base0("017"), Ok(15));
    assert_eq!(parse_int_base0("9223372036854775807"), Ok(i64::MAX));
    assert_eq!(parse_int_base0("9223372036854775808"), Err("strconv.ParseInt: parsing \"9223372036854775808\": value out of range".to_string()));
    assert_eq!(parse_int_base0("019"), Err("strconv.ParseInt: parsing \"019\": invalid syntax".to_string()));
    assert_eq!(parse_int_base0(""), Err("strconv.ParseInt: parsing \"\": invalid syntax".to_string()));
    assert_eq!(parse_int_base0("1x"), Err("strconv.ParseInt: parsing \"1x\": invalid syntax".to_string()));
    assert_eq!(check_float("1.5e3"), Ok(()));
    assert_eq!(check_float("1e999"), Err("strconv.ParseFloat: parsing \"1e999\": value out of range".to_string()));
    assert_eq!(check_float("1.2.3"), Err("strconv.ParseFloat: parsing \"1.2.3\": invalid syntax".to_string()));
}
