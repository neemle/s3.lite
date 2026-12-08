//! The options of the CSV serializations in a SelectObjectContent request: what they select and how bad values are refused.
use crate::support::{request, run, Outcome};

async fn select(object: &[u8], input: &str, output: &str, sql: &str) -> Outcome {
    run(object, &request(sql, input, output)).await
}

fn csv_in(options: &str) -> String {
    format!("<CSV>{options}</CSV>")
}

fn csv_out(options: &str) -> String {
    format!("<CSV>{options}</CSV>")
}

const ALL: &str = "select * from s3object";

#[tokio::test]
async fn file_header_info_selects_what_the_first_record_means() {
    let object = b"id,name\n1,alice\n2,bob\n";
    let use_header = select(object, &csv_in("<FileHeaderInfo>USE</FileHeaderInfo>"), &csv_out(""), "select s.name from s3object s").await;
    assert_eq!(use_header.records, "alice\nbob\n");
    let ignore = select(object, &csv_in("<FileHeaderInfo>IGNORE</FileHeaderInfo>"), &csv_out(""), "select s._2 from s3object s").await;
    assert_eq!(ignore.records, "alice\nbob\n");
    let none = select(object, &csv_in("<FileHeaderInfo>NONE</FileHeaderInfo>"), &csv_out(""), "select s._2 from s3object s").await;
    assert_eq!(none.records, "name\nalice\nbob\n");
    // not case sensitive, empty text keeps the default
    let lower = select(object, &csv_in("<FileHeaderInfo>use</FileHeaderInfo>"), &csv_out(""), "select s.id from s3object s").await;
    assert_eq!(lower.records, "1\n2\n");
    let empty = select(object, &csv_in("<FileHeaderInfo></FileHeaderInfo>"), &csv_out(""), "select s._1 from s3object s").await;
    assert_eq!(empty.records, "id\n1\n2\n");
}

#[tokio::test]
async fn record_and_field_delimiters_may_be_other_characters() {
    let object = b"a;b|c;d|";
    let outcome = select(object, &csv_in("<RecordDelimiter>|</RecordDelimiter><FieldDelimiter>;</FieldDelimiter>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a,b\nc,d\n");
    let outcome = select(b"a,b||c,d||", &csv_in("<RecordDelimiter>||</RecordDelimiter>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a,b\nc,d\n");
    let outcome = select(b"a,b\r\nc,d\r\n", &csv_in("<RecordDelimiter>&#13;&#10;</RecordDelimiter>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a,b\nc,d\n");
    // a delimiter that is also a piece of the data of the line before it
    let outcome = select(b"a|b||c||", &csv_in("<RecordDelimiter>||</RecordDelimiter>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a|b\nc\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_two_character_record_delimiter_across_many_blocks() {
    let object: String = (0..60_000).map(|row| format!("{row},x||")).collect();
    let outcome = select(object.as_bytes(), &csv_in("<RecordDelimiter>||</RecordDelimiter>"), &csv_out(""), "select count(*), max(cast(s._1 as int)) from s3object s").await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.records, "60000,59999\n");
    let single: String = (0..60_000).map(|row| format!("{row},x;")).collect();
    let outcome = select(single.as_bytes(), &csv_in("<RecordDelimiter>;</RecordDelimiter>"), &csv_out(""), "select count(*) from s3object s").await;
    assert_eq!(outcome.records, "60000\n");
}

#[tokio::test]
async fn quote_and_escape_characters_of_the_input() {
    let outcome = select(b"'a,b','c''d'\n", &csv_in("<QuoteCharacter>'</QuoteCharacter><QuoteEscapeCharacter>'</QuoteEscapeCharacter>"), &csv_out(""), "select s._1, s._2 from s3object s").await;
    assert_eq!(outcome.records, "\"a,b\",c'd\n");
    let outcome = select(b"'x\\'y',z\n", &csv_in("<QuoteCharacter>'</QuoteCharacter><QuoteEscapeCharacter>\\</QuoteEscapeCharacter>"), &csv_out(""), "select s._1 from s3object s").await;
    assert_eq!(outcome.records, "x'y\n");
    // an empty QuoteCharacter turns quoting off
    let outcome = select(b"\"a\",b\n", &csv_in("<QuoteCharacter></QuoteCharacter>"), &csv_out(""), "select s._1 from s3object s").await;
    assert_eq!(outcome.records, "\"\"\"a\"\"\"\n");
}

#[tokio::test]
async fn comments_are_skipped() {
    let outcome = select(b"#note\na,b\n;other\nc,d\n", &csv_in("<Comments>#</Comments>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a,b\n;other\nc,d\n");
    let outcome = select(b"#note\na,b\n;other\nc,d\n", &csv_in("<Comments>;</Comments>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "#note\na,b\nc,d\n");
}

#[tokio::test]
async fn quoted_record_delimiters_can_be_allowed() {
    let outcome = select(b"\"a\nb\",c\n", &csv_in("<AllowQuotedRecordDelimiter>TRUE</AllowQuotedRecordDelimiter>"), &csv_out(""), "select s._1 from s3object s").await;
    assert_eq!(outcome.records, "\"a\nb\"\n");
    let outcome = select(b"a,b\n", &csv_in("<AllowQuotedRecordDelimiter></AllowQuotedRecordDelimiter>"), &csv_out(""), ALL).await;
    assert_eq!(outcome.records, "a,b\n");
}

#[tokio::test]
async fn options_of_the_output() {
    let object = b"a,b c,\"d\"\"e\"\n";
    let quoted = select(object, &csv_in(""), &csv_out("<QuoteFields>ALWAYS</QuoteFields>"), ALL).await;
    assert_eq!(quoted.records, "\"a\",\"b c\",\"d\"\"e\"\n");
    let as_needed = select(object, &csv_in(""), &csv_out("<QuoteFields>asneeded</QuoteFields>"), ALL).await;
    assert_eq!(as_needed.records, "a,b c,\"d\"\"e\"\n");
    let delimiters = select(object, &csv_in(""), &csv_out("<FieldDelimiter>\t</FieldDelimiter><RecordDelimiter>&#13;&#10;</RecordDelimiter>"), ALL).await;
    assert_eq!(delimiters.records, "a\tb c\t\"d\"\"e\"\r\n");
    let quote = select(object, &csv_in(""), &csv_out("<QuoteCharacter>'</QuoteCharacter><QuoteEscapeCharacter>\\</QuoteEscapeCharacter><QuoteFields>ALWAYS</QuoteFields>"), ALL).await;
    assert_eq!(quote.records, "'a','b c','d\"e'\n");
    let escaped = select(b"it's\n", &csv_in(""), &csv_out("<QuoteCharacter>'</QuoteCharacter><QuoteEscapeCharacter>\\</QuoteEscapeCharacter>"), ALL).await;
    assert_eq!(escaped.records, "'it\\'s'\n");
}

#[tokio::test]
async fn an_empty_output_field_delimiter_fails_the_way_the_reference_server_does() {
    let outcome = select(b"a,b
", &csv_in(""), &csv_out("<FieldDelimiter></FieldDelimiter>"), ALL).await;
    assert!(outcome.records.is_empty(), "{outcome:?}");
    assert_eq!(outcome.runtime_fault.as_deref(), Some("runtime error: index out of range [0] with length 0"));
}

#[tokio::test]
async fn bad_option_values_refuse_the_request() {
    let input_cases = [
        ("<FileHeaderInfo>bogus</FileHeaderInfo>", "unsupported FileHeaderInfo"),
        ("<QuoteCharacter>ab</QuoteCharacter>", "unsupported QuoteCharacter 'ab'"),
        ("<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>", "unsupported QuoteEscapeCharacter 'ab'"),
        ("<AllowQuotedRecordDelimiter>maybe</AllowQuotedRecordDelimiter>", "invalid syntax"),
        ("<Bogus>1</Bogus>", "unrecognized option"),
    ];
    for (options, fragment) in input_cases {
        let outcome = select(b"a\n", &csv_in(options), &csv_out(""), ALL).await;
        let (code, message) = outcome.request_error.unwrap_or_else(|| panic!("{options} is accepted"));
        assert_eq!(code, "MalformedXML", "{options}");
        assert!(message.contains(fragment), "{options}: {message}");
    }
    let output_cases = [
        ("<QuoteCharacter>ab</QuoteCharacter>", "unsupported QuoteCharacter 'ab'"),
        ("<QuoteEscapeCharacter>ab</QuoteEscapeCharacter>", "unsupported QuoteCharacter 'ab'"),
        ("<Bogus>1</Bogus>", "unrecognized option"),
    ];
    for (options, fragment) in output_cases {
        let outcome = select(b"a\n", &csv_in(""), &csv_out(options), ALL).await;
        let (code, message) = outcome.request_error.unwrap_or_else(|| panic!("{options} is accepted"));
        assert_eq!(code, "MalformedXML", "{options}");
        assert!(message.contains(fragment), "{options}: {message}");
    }
}

#[tokio::test]
async fn text_that_is_not_utf8_is_refused() {
    let outcome = select(b"a,b\n\xff\xfe,c\n", &csv_in(""), &csv_out(""), ALL).await;
    let (code, message) = outcome.request_error.or(outcome.stream_error).expect("an error");
    assert_eq!(code, "InvalidTextEncoding");
    assert_eq!(message, "UTF-8 encoding is required.");
}
