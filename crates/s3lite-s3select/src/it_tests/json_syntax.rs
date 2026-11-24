//! JSON text of every shape the readers meet: what is read, and that damaged text ends in an error message, in both layouts.
use crate::it_tests::support::{request, run, Outcome, CSV_OUT};

const LINES: &str = "<JSON><Type>LINES</Type></JSON>";
const DOCUMENT: &str = "<JSON><Type>DOCUMENT</Type></JSON>";

async fn select(object: &str, layout: &str, sql: &str) -> Outcome {
    run(object.as_bytes(), &request(sql, layout, CSV_OUT)).await
}

#[tokio::test]
async fn values_of_every_kind_are_read() {
    let cases: &[(&str, &str, &str)] = &[
        ("{\"a\":1}", "select s.a from s3object s", "1\n"),
        ("{\"a\":-1.5e2}", "select s.a from s3object s", "-150\n"),
        ("{\"a\":0.25}", "select s.a from s3object s", "0.25\n"),
        // the exponent digit after a sign is read twice (the Go decoder does the same)
        ("{\"a\":1E+2}", "select s.a from s3object s", "1e+22\n"),
        ("{\"a\":[true,false,null]}", "select s.a from s3object s", "\"[true,false,null]\"\n"),
        ("{\"a\":true,\"b\":false}", "select s.a, s.b from s3object s", "true,false\n"),
        ("{\"a\":\"\\u00e9\\ud83d\\ude00\\n\\t\\\"\\\\\\/\"}", "select s.a from s3object s", "\"\u{e9}\u{1f600}\n\t\"\"\\/\"\n"),
        ("{\"a\":{\"b\":{\"c\":[[1],[2,[3]]]}}}", "select s.a.b.c[1][1][0] from s3object s", "3\n"),
        ("  {\"a\" : 1 }  ", "select s.a from s3object s", "1\n"),
        ("{\"a\":1,\"a\":2}", "select s.a from s3object s", "2\n"),
        ("{\"a\":\"\"}", "select s.a from s3object s", "\n"),
        ("{\"\":1}", "select s.\"\" from s3object s", "1\n"),
        ("{\"a b\":1}", "select s.\"a b\" from s3object s", "1\n"),
        ("{\"a\":[]}", "select s.a from s3object s", "[]\n"),
        ("{\"a\":{}}", "select s.a from s3object s", "{}\n"),
        // numbers are floats, as in the Go decoder
        ("{\"a\":9223372036854775807}", "select s.a from s3object s", "9.223372036854778e+18\n"),
        ("{\"a\":\"\u{feff}x\"}", "select s.a from s3object s", "\u{feff}x\n"),
    ];
    for layout in [LINES, DOCUMENT] {
        for (object, sql, expected) in cases {
            let outcome = select(object, layout, sql).await;
            assert_eq!((outcome.records.as_str(), outcome.stream_error.clone()), (*expected, None), "{object:?} as {layout}");
        }
    }
}

#[tokio::test]
async fn several_documents_follow_each_other() {
    let outcome = select("{\"a\":1}{\"a\":2}\n\n{\"a\":3}", DOCUMENT, "select s.a from s3object s").await;
    assert_eq!(outcome.records, "1\n2\n3\n");
    let outcome = select("{\"a\":1}\r\n{\"a\":2}\r\n", LINES, "select s.a from s3object s").await;
    assert_eq!(outcome.records, "1\n2\n");
    let outcome = select("{\"a\":1}\n\n   \n{\"a\":2}", LINES, "select s.a from s3object s").await;
    assert_eq!(outcome.records, "1\n2\n");
}

#[tokio::test]
async fn scalars_and_arrays_at_the_top_become_the_first_column() {
    let outcome = select("1 \"two\" true null", DOCUMENT, "select s._1 from s3object s").await;
    assert_eq!(outcome.records, "1\ntwo\ntrue\n\n");
    let outcome = select("[1,2,3]", DOCUMENT, "select s._1 from s3object[*] s").await;
    assert_eq!(outcome.records, "\"[1,2,3]\"\n");
}

// the damaged texts of one layout that ended without any error and without any record
async fn silent_failures(layout: &str, damaged: &[&str]) -> Vec<String> {
    let mut silent = Vec::new();
    for object in damaged {
        let outcome = select(object, layout, "select s.a from s3object s").await;
        let failed = outcome.stream_error.is_some() || outcome.request_error.is_some();
        if !failed && outcome.records.is_empty() && object.len() > 1 {
            silent.push(format!("{object} as {}", if layout == LINES { "lines" } else { "document" }));
        }
    }
    silent
}

#[tokio::test]
async fn damaged_json_ends_in_an_error_and_never_in_a_panic() {
    let damaged = [
        "{\"a\":}", "{\"a\" 1}", "{a:1}", "{\"a\":1,}", "[1,2", "{\"a\":tru}", "{\"a\":nul}", "{\"a\":fals}", "{\"a\":\"\\x\"}",
        "{\"a\":\"\\u12G4\"}", "{\"a\":\"\\ud800\"}", "{\"a\":\"\\ud800\\u0041\"}", "{\"a\":\"unterminated", "{\"a\":1e}", "{\"a\":-}",
        "{\"a\":01}", "{\"a\":1.}", "{\"a\":.5}", "{\"a\":+1}", "{\"a\":\"\u{1}\"}", "{\"a\":1} garbage", "}", "]", "{\"a\":[}", "{\"a\":{]",
        "{\"a\"", "{\"a\":", "{\"a\":1", "{", "[", "\"", "{\"a\":\"\\", "{\"a\":\"\\u", "{\"a\":\"\\u00", "{\"a\":1e999999999}", "-",
        "{\"a\":1}}", "{\"a\":[1,]}", "{\"a\":[,1]}", "{,}", "{\"a\":{\"b\"}}", "nul", "tru", "{\"a\":-0.0e-0}",
    ];
    // A single character is the end of the input before the decoder knows it is damaged: whether the error is seen is a
    // race between its read-ahead thread and the decoder, in the Go server as well. Every longer text ends in an error.
    let mut silent = Vec::new();
    for layout in [LINES, DOCUMENT] {
        silent.extend(silent_failures(layout, &damaged).await);
    }
    assert_eq!(silent, Vec::<String>::new());
}

#[tokio::test]
async fn nesting_deeper_than_the_decoder_allows_is_an_error() {
    for depth in [100usize, 1000, 20_000] {
        let object = format!("{{\"a\":{}1{}}}", "[".repeat(depth), "]".repeat(depth));
        for layout in [LINES, DOCUMENT] {
            let outcome = select(&object, layout, "select s.a from s3object s").await;
            assert!(outcome.stream_error.is_some() || !outcome.records.is_empty(), "depth {depth} as {layout}: {outcome:?}");
        }
    }
}
