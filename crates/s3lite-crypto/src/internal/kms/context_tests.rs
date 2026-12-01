//! The KMS context: a map that marshals to canonical, Go-HTML-safe JSON.
use super::*;

fn text(context: &Context) -> String {
    String::from_utf8(context.marshal_text().expect("marshalling a context never fails")).expect("the JSON is utf-8")
}

fn escaped(value: &str) -> String {
    let mut buffer = Vec::new();
    escape_string_json(&mut buffer, value);
    String::from_utf8(buffer).expect("the escape writes utf-8")
}

#[test]
fn a_context_is_a_map_that_can_be_built_both_ways() {
    let from_array = Context::from([("bucket".to_string(), "bucket/object".to_string())]);
    let from_map = Context::from(HashMap::from([("bucket".to_string(), "bucket/object".to_string())]));
    assert_eq!(from_array, from_map);
    assert_eq!(from_array.0.len(), 1);

    let mut context = Context::default();
    assert!(context.is_empty(), "the default context holds nothing");
    context.insert("a".to_string(), "1".to_string());
    assert_eq!(context.get("a").expect("the entry just inserted"), "1");
    assert_eq!(context.len(), 1);
    assert_eq!(Context::from(HashMap::from([("a".to_string(), "1".to_string())])), context);
}

#[test]
fn the_canonical_form_sorts_the_keys_and_writes_one_object() {
    assert_eq!(text(&Context::default()), "{}", "an empty context is an empty object");
    assert_eq!(text(&Context::from([("bucket".to_string(), "b".to_string())])), r#"{"bucket":"b"}"#);

    let mut context = Context::default();
    context.insert("z".to_string(), "last".to_string());
    context.insert("a".to_string(), "first".to_string());
    context.insert("m".to_string(), "middle".to_string());
    assert_eq!(text(&context), r#"{"a":"first","m":"middle","z":"last"}"#, "the keys are sorted, whatever the insertion order");

    // The sort order is the un-escaped key: '&' sorts before 'a' both escaped and unescaped.
    let mut escaped_keys = Context::default();
    escaped_keys.insert("&amp".to_string(), "amp".to_string());
    escaped_keys.insert("a".to_string(), "letter".to_string());
    assert_eq!(text(&escaped_keys), r#"{"\u0026amp":"amp","a":"letter"}"#);
}

#[test]
fn the_canonical_form_is_stable_for_the_same_context() {
    let mut context = Context::default();
    for (key, value) in [("bucket", "one"), ("object", "two"), ("x", "three")] {
        context.insert(key.to_string(), value.to_string());
    }
    let first = text(&context);
    for _ in 0..3 {
        assert_eq!(text(&context), first, "the same context always marshals to the same bytes");
    }
    assert_ne!(text(&context), text(&Context::from([("bucket".to_string(), "one".to_string())])), "another context marshals differently");
}

#[test]
fn the_escape_keeps_the_json_html_safe() {
    assert_eq!(escaped("plain/ascii"), "plain/ascii", "safe ASCII is written as it is");
    assert_eq!(escaped("a\"b"), "a\\\"b", "a quote is escaped with a backslash");
    assert_eq!(escaped("a\\b"), "a\\\\b", "a backslash is escaped by another backslash");
    assert_eq!(escaped("a\nb\rct"), "a\\nb\\rct", "the control characters with a short escape keep it");
    assert_eq!(escaped("a\u{1}b"), "a\\u0001b", "a control character becomes a hex escape");
    assert_eq!(escaped("a\u{0}b"), "a\\u0000b");
    assert_eq!(escaped("a&b<c>d"), "a\\u0026b\\u003cc\\u003ed", "the HTML metacharacters are escaped");
    assert_eq!(escaped("a\u{2028}b\u{2029}c"), "a\\u2028b\\u2029c", "the JavaScript line separators are escaped");
    assert_eq!(escaped("caf\u{e9} \u{7f}"), "caf\u{e9} \u{7f}", "non-ASCII and DEL are not escaped");
    assert_eq!(escaped(""), "", "nothing to escape");
    assert_eq!(escaped("&"), "\\u0026", "an escape at both ends leaves nothing pending");
    assert_eq!(escaped("&&"), "\\u0026\\u0026");
}

#[test]
fn a_context_survives_serde() {
    let context = Context::from([("bucket".to_string(), "bucket/object".to_string()), ("v".to_string(), "1".to_string())]);
    let json = serde_json::to_string(&context).expect("a context serializes");
    let back: Context = serde_json::from_str(&json).expect("the same JSON parses back");
    assert_eq!(back, context);
}
#[test]
fn a_tab_keeps_its_short_escape() {
    assert_eq!(escaped("a\tb"), "a\\tb", "the tab is one of the three characters with a short escape");
}
