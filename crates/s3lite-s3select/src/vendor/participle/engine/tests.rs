//! The grammar compiler and the strconv texts of the engine, on small grammars of their own.
use super::build::{FieldDef, Grammar, StructDef};
use super::goquote::{check_float, parse_int_base0, quote, quote_rune};
use super::run::parse;
use super::tags::{lex_tag, Tk};
use crate::vendor::participle::lexer::Token;
use std::collections::HashSet;

/// A grammar of one struct `S` with one field `F` tagged `tag`, the field of the struct `Other` named `target` if given.
fn grammar(tag: &'static str, target: Option<&'static str>, symbols: &[&str]) -> Result<Grammar, String> {
    let fields: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "F", tag, target, conv: None }]));
    let other: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "G", tag: "\"x\"", target: None, conv: None }]));
    let defs = [StructDef { name: "S", fields }, StructDef { name: "Other", fields: other }];
    Grammar::build("S", &defs, symbols)
}

fn error_of(tag: &'static str) -> String {
    grammar(tag, None, &["Ident", "Int"]).err().unwrap_or_else(|| panic!("{tag:?} compiles"))
}

#[test]
fn a_tag_of_every_kind_of_term_compiles() {
    for tag in ["\"a\"", "\"a\" \"b\"", "\"a\" | \"b\"", "\"a\"?", "\"a\"*", "\"a\"!", "[\"a\"]", "{\"a\"}", "(\"a\" | \"b\") \"c\"", "@Ident", "@\"a\"", "@(\"a\")", "Int", "\"a\":Ident"] {
        assert!(grammar(tag, None, &["Ident", "Int"]).is_ok(), "{tag}");
    }
    assert!(grammar("@@", Some("Other"), &[]).is_ok());
}

#[test]
fn a_grammar_names_the_struct_it_cannot_find() {
    let fields: &'static [FieldDef] = Box::leak(Box::new([FieldDef { name: "F", tag: "@@", target: Some("Nowhere"), conv: None }]));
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
}

#[test]
fn tags_with_a_misplaced_modifier_capture_or_negation_or_an_unclosed_group_are_rejected() {
    assert_eq!(error_of("*"), "modifier without a term");
    assert_eq!(error_of("\"a\"+"), "unexpected input in S");
    assert_eq!(error_of("@"), "capture without a term");
    assert_eq!(error_of("@Unknown"), "unknown token type \"Unknown\"");
    assert_eq!(error_of("!\"a\""), "negation is not supported");
    assert_eq!(error_of("(\"a\""), "expected )");
    assert_eq!(error_of("[\"a\""), "expected ]");
    assert_eq!(error_of("{\"a\" )"), "expected }");
}

#[test]
fn tags_with_an_unknown_type_or_a_target_less_capture_are_rejected() {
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
    assert_eq!(lex_tag("_a1 b").unwrap(), vec![Tk::Ident("_a1".to_string()), Tk::Ident("b".to_string())]);
    assert!(lex_tag("\"open").unwrap_err().contains("unterminated string"));
    assert!(lex_tag("\"trailing escape\\").is_err());
}

#[test]
fn quoting_follows_strconv() {
    assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
    assert_eq!(quote("\u{7}\u{8}\u{c}\n\r\t\u{b}"), "\"\\a\\b\\f\\n\\r\\t\\v\"");
    assert_eq!(quote("\u{1}\u{7f}"), "\"\\x01\\x7f\"");
    assert_eq!(quote("\u{e9}\u{20ac}"), "\"\u{e9}\u{20ac}\"");
}

#[test]
fn quoting_rewrites_the_unprintable_and_quotes_runes() {
    assert_eq!(quote("\u{ad}\u{200b}\u{feff}\u{e000}"), "\"\\u00ad\\u200b\\ufeff\\ue000\"");
    assert_eq!(quote("\u{a0}\u{2028}"), "\"\\u00a0\\u2028\"");
    assert_eq!(quote("\u{80}\u{9f}"), "\"\\u0080\\u009f\"");
    assert_eq!(quote("\u{1f600}"), "\"\u{1f600}\"");
    assert_eq!(quote_rune('\''), "'\\''");
    assert_eq!(quote_rune('"'), "'\"'");
    assert_eq!(quote_rune('\n'), "'\\n'");
    assert_eq!(quote_rune('x'), "'x'");
}

#[test]
fn integers_are_read_in_base_zero() {
    assert_eq!(parse_int_base0("0"), Ok(0));
    assert_eq!(parse_int_base0("42"), Ok(42));
    assert_eq!(parse_int_base0("017"), Ok(15));
    assert_eq!(parse_int_base0("9223372036854775807"), Ok(i64::MAX));
}

#[test]
fn integers_out_of_range_or_malformed_are_errors_and_floats_are_checked() {
    assert_eq!(parse_int_base0("9223372036854775808"), Err("strconv.ParseInt: parsing \"9223372036854775808\": value out of range".to_string()));
    assert_eq!(parse_int_base0("019"), Err("strconv.ParseInt: parsing \"019\": invalid syntax".to_string()));
    assert_eq!(parse_int_base0(""), Err("strconv.ParseInt: parsing \"\": invalid syntax".to_string()));
    assert_eq!(parse_int_base0("1x"), Err("strconv.ParseInt: parsing \"1x\": invalid syntax".to_string()));
    assert_eq!(check_float("1.5e3"), Ok(()));
    assert_eq!(check_float("1e999"), Err("strconv.ParseFloat: parsing \"1e999\": value out of range".to_string()));
    assert_eq!(check_float("1.2.3"), Err("strconv.ParseFloat: parsing \"1.2.3\": invalid syntax".to_string()));
}

/// The tokens of `(type, text)` pairs on one line, and the end of the input.
fn tokens(words: &[(&str, &str)]) -> Vec<Token> {
    let mut out: Vec<Token> =
        words.iter().enumerate().map(|(i, (type_, value))| Token { type_: type_.to_string(), value: value.to_string(), line: 1, column: i + 1 }).collect();
    out.push(Token { type_: "EOF".to_string(), value: String::new(), line: 1, column: words.len() + 1 });
    out
}

fn parsed(tag: &'static str, words: &[(&str, &str)]) -> Result<(), String> {
    let grammar = grammar(tag, None, &["Ident", "Int"]).expect("the tag compiles");
    parse(&grammar, &tokens(words), &HashSet::new())
}

#[test]
fn a_literal_with_a_token_type_matches_only_tokens_of_that_type() {
    assert_eq!(parsed("\"a\":Ident", &[("Ident", "a")]), Ok(()));
    assert_eq!(parsed("\"a\":Ident", &[("Int", "a")]), Err("1:1: unexpected token \"a\"".to_string()));
}

#[test]
fn keyword_literals_match_the_unicode_case_variants_recognized_by_the_lexer() {
    use crate::vendor::participle::lexer::Definition;

    let lexer = Definition::new(r"(?i)(?P<Ident>LIKE|MISSING)");
    let insensitive = HashSet::from(["Ident".to_string()]);
    for (literal, input) in [("\"LIKE\"", "LI\u{212a}E"), ("\"MISSING\"", "MIS\u{17f}ING")] {
        let grammar = grammar(literal, None, &["Ident"]).unwrap();
        let tokens = lexer.lex(input).unwrap();
        assert_eq!(parse(&grammar, &tokens, &insensitive), Ok(()));
    }
}

#[test]
fn a_group_that_must_not_be_empty_is_named_by_its_content() {
    assert_eq!(parsed("(\"a\"*)!", &[]), Err("1:1: sub-expression \"a\"*! cannot be empty".to_string()));
    assert_eq!(parsed("(\"a\" | \"b\")!", &[]), Err("1:1: sub-expression \"a\" | \"b\"! cannot be empty".to_string()));
}
