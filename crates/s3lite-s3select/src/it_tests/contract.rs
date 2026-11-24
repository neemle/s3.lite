//! The S3 Select contract through the public API: request XML -> record stream, formats, SQL subset, errors.
use crate::it_tests::support::{request, run, CSV_OUT};

pub const CSV_OBJECT: &str = "id,name,score\n1,alice,10\n2,bob,20\n3,carol,30\n";
pub const CSV_IN: &str = "<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>";
pub const JSON_OUT: &str = "<JSON/>";

#[tokio::test]
async fn csv_projection_and_filter() {
    let test_request = request("select s.name from s3object s where cast(s.score as int) &gt; 15", CSV_IN, CSV_OUT);
    let output = run(CSV_OBJECT.as_bytes(), &test_request).await;
    assert_eq!(output.records, "bob\ncarol\n");
    assert_eq!(output.stream_error, None);
    assert_eq!(output.messages.last().map(String::as_str), Some("End"));
}

#[tokio::test]
async fn select_star_keeps_rows_and_drops_the_header() {
    let output = run(CSV_OBJECT.as_bytes(), &request("select * from s3object", CSV_IN, CSV_OUT)).await;
    assert_eq!(output.records, "1,alice,10\n2,bob,20\n3,carol,30\n");
}

#[tokio::test]
async fn aggregates_over_a_csv_object() {
    let test_request = request("select count(*), sum(cast(score as int)), avg(cast(score as int)) from s3object", CSV_IN, CSV_OUT);
    let output = run(CSV_OBJECT.as_bytes(), &test_request).await;
    assert_eq!(output.records, "3,60,20\n");
}

#[tokio::test]
async fn limit_stops_the_scan() {
    let output = run(CSV_OBJECT.as_bytes(), &request("select name from s3object limit 2", CSV_IN, CSV_OUT)).await;
    assert_eq!(output.records, "alice\nbob\n");
}

#[tokio::test]
async fn json_output_uses_column_names() {
    let output = run(CSV_OBJECT.as_bytes(), &request("select name, score from s3object limit 1", CSV_IN, JSON_OUT)).await;
    assert_eq!(output.records, "{\"name\":\"alice\",\"score\":\"10\"}\n");
}

#[tokio::test]
async fn json_lines_input_with_nested_paths() {
    let object = "{\"a\":{\"b\":1},\"k\":\"x\"}\n{\"a\":{\"b\":2},\"k\":\"y\"}\n";
    let test_request = request("select s.k from s3object s where s.a.b = 2", "<JSON><Type>LINES</Type></JSON>", CSV_OUT);
    assert_eq!(run(object.as_bytes(), &test_request).await.records, "y\n");
}

#[tokio::test]
async fn json_document_input_reads_concatenated_documents() {
    let object = "{\"v\":1} {\"v\":2}
{\"v\":3}";
    let test_request = request("select sum(s.v) from s3object s", "<JSON><Type>DOCUMENT</Type></JSON>", CSV_OUT);
    assert_eq!(run(object.as_bytes(), &test_request).await.records, "6
");
}

#[tokio::test]
async fn csv_quoting_survives_the_round_trip() {
    let object = "a,b\n\"x,1\",\"he said \"\"hi\"\"\"\n";
    let output = run(object.as_bytes(), &request("select * from s3object", CSV_IN, CSV_OUT)).await;
    assert_eq!(output.records, "\"x,1\",\"he said \"\"hi\"\"\"\n");
}

#[tokio::test]
async fn stats_event_counts_the_scanned_bytes() {
    let output = run(CSV_OBJECT.as_bytes(), &request("select * from s3object", CSV_IN, CSV_OUT)).await;
    let stats = output.stats.expect("a Stats message ends every successful request");
    assert!(stats.contains(&format!("<BytesScanned>{}</BytesScanned>", CSV_OBJECT.len())), "{stats}");
    assert!(stats.contains("<BytesReturned>"), "{stats}");
}

#[tokio::test]
async fn gzip_compressed_input() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(CSV_OBJECT.as_bytes()).unwrap();
    let input = "<CompressionType>GZIP</CompressionType><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>";
    let test_request = request("select name from s3object limit 1", input, CSV_OUT);
    assert_eq!(run(&gz.finish().unwrap(), &test_request).await.records, "alice\n");
}

#[tokio::test]
async fn a_runtime_type_error_ends_the_stream_with_an_error_event() {
    let test_request = request("select cast(name as int) from s3object", CSV_IN, CSV_OUT);
    let output = run(CSV_OBJECT.as_bytes(), &test_request).await;
    let (code, message) = output.stream_error.expect("the bad cast is reported in the stream");
    assert_eq!((code.as_str(), message.as_str()), ("InternalError", "Error casting: could not parse as int"));
    assert!(output.stats.is_none(), "no Stats after an error");
}

#[tokio::test]
async fn bad_sql_is_rejected_before_any_byte_is_read() {
    let output = run(CSV_OBJECT.as_bytes(), &request("selec * from s3object", CSV_IN, CSV_OUT)).await;
    let (code, _) = output.request_error.expect("rejected");
    assert_eq!(code, "ParseSelectFailure");
    assert!(output.messages.is_empty());
}

#[tokio::test]
async fn empty_and_malformed_request_bodies_are_rejected() {
    for body in ["", "<SelectObjectContentRequest>", "not xml"] {
        let output = run(CSV_OBJECT.as_bytes(), body).await;
        assert!(output.request_error.is_some(), "{body:?} must be rejected");
    }
}

#[tokio::test]
async fn expression_type_must_be_sql() {
    let replace = request("select * from s3object", CSV_IN, CSV_OUT).replace("<ExpressionType>SQL", "<ExpressionType>XPATH");
    let output = run(CSV_OBJECT.as_bytes(), &replace).await;
    assert_eq!(output.request_error.map(|error| error.0).as_deref(), Some("InvalidExpressionType"));
}

#[tokio::test]
async fn custom_csv_delimiters_on_input_and_output() {
    let input = "<CSV><FileHeaderInfo>USE</FileHeaderInfo><FieldDelimiter>|</FieldDelimiter></CSV>";
    let select_output = "<CSV><FieldDelimiter>;</FieldDelimiter></CSV>";
    let test_output = run(b"a|b\n1|2\n3|4\n", &request("select * from s3object", input, select_output)).await;
    assert_eq!(test_output.records, "1;2\n3;4\n");
}

#[tokio::test]
async fn header_info_ignore_and_none_decide_what_a_header_row_is() {
    let by_pos = "select s._2 from s3object s";
    let ignore = request(by_pos, "<CSV><FileHeaderInfo>IGNORE</FileHeaderInfo></CSV>", CSV_OUT);
    assert_eq!(run(CSV_OBJECT.as_bytes(), &ignore).await.records, "alice\nbob\ncarol\n");
    let none = request(by_pos, "<CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV>", CSV_OUT);
    assert_eq!(run(CSV_OBJECT.as_bytes(), &none).await.records, "name\nalice\nbob\ncarol\n");
}

#[tokio::test]
async fn quote_fields_always_and_json_record_delimiter() {
    let always = request("select * from s3object limit 1", CSV_IN, "<CSV><QuoteFields>ALWAYS</QuoteFields></CSV>");
    assert_eq!(run(CSV_OBJECT.as_bytes(), &always).await.records, "\"1\",\"alice\",\"10\"\n");
    let json = request("select id from s3object limit 2", CSV_IN, "<JSON><RecordDelimiter>,</RecordDelimiter></JSON>");
    assert_eq!(run(CSV_OBJECT.as_bytes(), &json).await.records, "{\"id\":\"1\"},{\"id\":\"2\"},");
}

#[tokio::test]
async fn like_between_and_in_predicates() {
    let run_q = |sql: &'static str| async move { run(CSV_OBJECT.as_bytes(), &request(sql, CSV_IN, CSV_OUT)).await.records };
    assert_eq!(run_q("select id from s3object where name like 'a%'").await, "1\n");
    assert_eq!(run_q("select id from s3object where cast(score as int) between 15 and 25").await, "2\n");
    assert_eq!(run_q("select name from s3object where id in ('1', '3')").await, "alice\ncarol\n");
    assert_eq!(run_q("select name from s3object where name like '_o_' or name = 'carol'").await, "bob\ncarol\n");
}

#[tokio::test]
async fn min_max_and_string_functions() {
    let run_q = |sql: &'static str| async move { run(CSV_OBJECT.as_bytes(), &request(sql, CSV_IN, CSV_OUT)).await.records };
    assert_eq!(run_q("select min(cast(score as int)), max(cast(score as int)) from s3object").await, "10,30\n");
    let sql = "select upper(name), char_length(name), substring(name from 2 for 2) from s3object limit 1";
    assert_eq!(run_q(sql).await, "ALICE,5,li\n");
}

#[tokio::test]
async fn utcnow_is_the_current_time_in_rfc3339() {
    let output = run(CSV_OBJECT.as_bytes(), &request("select utcnow() from s3object limit 1", CSV_IN, CSV_OUT)).await;
    let trim_end = output.records.trim_end();
    assert!(trim_end.len() >= 20 && trim_end.ends_with('Z') && trim_end.as_bytes()[4] == b'-' && trim_end.as_bytes()[10] == b'T', "{trim_end:?}");
}

#[tokio::test]
async fn statements_the_engine_does_not_implement_are_rejected_up_front() {
    let queries = [
        "select to_timestamp('2020-01-02T03:04:05Z') from s3object",
        "select date_add(day, 1, to_timestamp('2020-01-31T00:00:00Z')) from s3object",
    ];
    for query in queries {
        let output = run(CSV_OBJECT.as_bytes(), &request(query, CSV_IN, CSV_OUT)).await;
        let (code, message) = output.request_error.unwrap_or_else(|| panic!("{query} must be rejected"));
        assert_eq!((code.as_str(), message.as_str()), ("InvalidQuery", "Function is not yet implemented"));
    }
}

#[tokio::test]
async fn one_scan_range_start_skips_to_the_record_at_that_offset() {
    let object = "1,a\n2,b\n3,c\n4,d\n";
    let range = "<ScanRange><Start>8</Start></ScanRange></SelectObjectContentRequest>";
    let replace = request("select * from s3object", "<CSV><FileHeaderInfo>NONE</FileHeaderInfo></CSV>", CSV_OUT)
        .replace("</SelectObjectContentRequest>", range);
    assert_eq!(run(object.as_bytes(), &replace).await.records, "3,c\n4,d\n");
}
