//! Values of JSON documents the readers have to get right or to refuse the way the Go decoder does: every escape, numbers,
//! literals, the characters an error names, strings longer than the buffer of the decoder, what is cut.
use crate::support::{request, run, CSV_OUT};

const JSON_DOCUMENT: &str = "<JSON><Type>DOCUMENT</Type></JSON>";

fn wrapped(value: &str) -> String {
    format!("{{\"v\":{value}}}")
}

/// One group of the test documents by name; `None` for a name of another group.
fn escape_object(name: &str) -> Option<String> {
    Some(match name {
        "escapes" => wrapped("\"a\\b\\f\\r\\n\\t\\/\\\"\\\\z\""),
        "invalid escape" => wrapped("\"\\q\""),
        "hex digits of both cases" => wrapped("\"\\u00E9\\u00e9\\u00aF\""),
        "surrogate pair" => wrapped("\"\\uD83D\\uDE00\""),
        "high surrogate and an escape" => wrapped("\"\\ud800\\n\""),
        "high surrogate and a bad escape" => wrapped("\"\\ud800\\uZZZZ\""),
        "bad hex digits" => wrapped("\"\\uZZZZ\""),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn number_object(name: &str) -> Option<String> {
    Some(match name {
        "exponent with a sign" => wrapped("1e+5"),
        "exponent without a sign" => wrapped("1E5"),
        "exponent with a sign and no digit" => wrapped("1e+x"),
        "fraction without digits" => wrapped("1.x"),
        "minus without a digit" => wrapped("-x"),
        "negative number with a bad fraction" => wrapped("-1.x"),
        "high surrogate and a character" => wrapped("\"\\ud800\\u0041\""),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn literal_object(name: &str) -> Option<String> {
    Some(match name {
        "low surrogate and a character" => wrapped("\"\\udc00\\u0041\""),
        "negative number" => wrapped("-12.5"),
        "number of the first digit zero" => wrapped("0.5"),
        "literal that is cut" => "{\"v\":tru".to_string(),
        "literal with a wrong letter" => wrapped("trux"),
        "null with a wrong letter" => wrapped("nulx"),
        "false with a wrong letter" => wrapped("falsx"),
        "backspace in a string" => wrapped("\"a\u{8}b\""),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn character_object(name: &str) -> Option<String> {
    Some(match name {
        "form feed in a string" => wrapped("\"a\u{c}b\""),
        "carriage return in a string" => wrapped("\"a\rb\""),
        "tab in a string" => wrapped("\"a\tb\""),
        "vertical tab in a string" => wrapped("\"a\u{b}b\""),
        "bell in a string" => wrapped("\"a\u{7}b\""),
        "delete in a string" => wrapped("\"a\u{7f}b\""),
        "newline in a string" => wrapped("\"a\nb\""),
        "single quote for a key" => "{'v':1}".to_string(),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn separator_object(name: &str) -> Option<String> {
    Some(match name {
        "double quote after a key" => "{\"v\" \"x\"}".to_string(),
        "single quote as a value" => wrapped("'x'"),
        "double quote in a number" => wrapped("1\"2"),
        "no colon" => "{\"v\" 1}".to_string(),
        "no comma between members" => "{\"v\":1 \"w\":2}".to_string(),
        "no comma between elements" => wrapped("[1 2]"),
        "array that is cut" => wrapped("[1,"),
        "member that is cut" => "{\"v\":".to_string(),
        "key that is cut" => "{\"v\"".to_string(),
        "string that is cut" => "{\"v\":\"abc".to_string(),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn cut_object(name: &str) -> Option<String> {
    Some(match name {
        "string that ends in an escape" => "{\"v\":\"abc\\".to_string(),
        "string that is cut in a unicode escape" => "{\"v\":\"\\u00".to_string(),
        "empty array and object" => "{\"v\":[],\"w\":{}}".to_string(),
        "nested empty" => wrapped("[[],{},[{}]]"),
        "characters of three bytes" => format!("{{\"v\":\"{}\"}}", "\\u20ac".repeat(400)),
        "characters of three bytes as they are" => format!("{{\"v\":\"{}\"}}", "\u{20ac}".repeat(400)),
        "levels" => wrapped(&format!("{}1{}", "[".repeat(100), "]".repeat(100))),
        "one level too many" => wrapped(&format!("{}1{}", "[".repeat(101), "]".repeat(101))),
        _ => return None,
    })
}

/// One group of the test documents by name; `None` for a name of another group.
fn nested_object(name: &str) -> Option<String> {
    Some(match name {
        "objects one level too many" => wrapped(&format!("{}1{}", "{\"a\":".repeat(101), "}".repeat(101))),
        _ => return None,
    })
}

fn object(name: &str) -> String {
    escape_object(name)
        .or_else(|| number_object(name))
        .or_else(|| literal_object(name))
        .or_else(|| character_object(name))
        .or_else(|| separator_object(name))
        .or_else(|| cut_object(name))
        .or_else(|| nested_object(name))
        .unwrap_or_else(|| panic!("{name}"))
}

const CASES: &[(&str, &str)] = &[
    ("escapes", "\"a\u{8}\u{c}\r\n\t/\"\"\\z\"\n"),
    ("invalid escape", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("hex digits of both cases", "éé¯\n"),
    ("surrogate pair", "😀\n"),
    ("high surrogate and an escape", "\"�\n\"\n"),
    ("high surrogate and a bad escape", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("bad hex digits", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("exponent with a sign", "1e+55\n"),
    ("exponent without a sign", "100000\n"),
    ("exponent with a sign and no digit", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("fraction without digits", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("minus without a digit", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("negative number with a bad fraction", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("high surrogate and a character", "�\n"),
    ("low surrogate and a character", "\u{fffd}\n"),
    ("negative number", "-12.5\n"),
    ("number of the first digit zero", "0.5\n"),
    ("literal that is cut", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("literal with a wrong letter", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("null with a wrong letter", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("false with a wrong letter", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("backspace in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("form feed in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("carriage return in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("tab in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("vertical tab in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("bell in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("delete in a string", "a\u{7f}b\n"),
    ("newline in a string", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("single quote for a key", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("double quote after a key", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("single quote as a value", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("double quote in a number", "1\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("no colon", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("no comma between members", "1\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("no comma between elements", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("array that is cut", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("member that is cut", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("key that is cut", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("string that is cut", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("string that ends in an escape", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("string that is cut in a unicode escape", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("empty array and object", "[]\n"),
    ("nested empty", "\"[[],{},[{}]]\"\n"),
    ("characters of three bytes", "400\n"),
    ("characters of three bytes as they are", "400\n"),
    ("levels", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("one level too many", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
    ("objects one level too many", "\n|stream JSONParsingError: Encountered an error parsing the JSON file. Check the file and try again."),
];

#[tokio::test]
async fn documents_are_read_or_refused_like_the_reference() {
    let mut differing = Vec::new();
    for (name, expected) in CASES {
        let sql = if name.starts_with("characters") { "select char_length(s.v) from s3object s" } else { "select s.v from s3object s" };
        let outcome = run(object(name).as_bytes(), &request(sql, JSON_DOCUMENT, CSV_OUT)).await;
        let mut got = outcome.records.clone();
        if let Some((code, message)) = &outcome.stream_error {
            got.push_str(&format!("|stream {code}: {message}"));
        }
        if let Some((code, message)) = &outcome.request_error {
            got.push_str(&format!("|reject {code}: {message}"));
        }
        if got != *expected {
            differing.push(format!("{name}\n   want: {expected:?}\n   got : {got:?}"));
        }
    }
    assert!(differing.is_empty(), "{} documents differ:\n{}", differing.len(), differing.join("\n"));
}
