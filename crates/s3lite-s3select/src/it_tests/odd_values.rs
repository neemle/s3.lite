//! Bytes that are not text, characters of the last plane, the boolean spellings of a restore request and compressed objects
//! that cannot be read.
use crate::it_tests::sql_features::{CSV_NONE, JSON_LINES};
use crate::it_tests::support::{request, run, run_failing, CSV_OUT};
use crate::internal::s3select::{SelectRequest, SubS3Select};

const JSON_OUT: &str = "<JSON/>";

#[tokio::test]
async fn bytes_that_are_not_utf8_are_read_and_written() {
    let mut object = b"{\"v\":\"a".to_vec();
    object.push(0xff);
    object.extend_from_slice(b"b\"}\n");
    let csv = run(&object, &request("select s.v from s3object s", JSON_LINES, CSV_OUT)).await;
    assert_eq!(csv.records, "a\u{fffd}b\n");
    let json = run(&object, &request("select s.v from s3object s", JSON_LINES, JSON_OUT)).await;
    assert_eq!(json.records, "{\"v\":\"a\u{fffd}b\"}\n");
}

#[tokio::test]
async fn characters_of_the_last_plane_are_not_taken_for_bytes() {
    let object = "{\"v\":\"\u{10f000}\u{10ffff}\u{10fbff}x\"}\n";
    let csv = run(object.as_bytes(), &request("select s.v, char_length(s.v), upper(s.v) from s3object s", JSON_LINES, CSV_OUT)).await;
    assert_eq!(csv.stream_error, None);
    let json = run(object.as_bytes(), &request("select s.v from s3object s", JSON_LINES, JSON_OUT)).await;
    assert_eq!(json.stream_error, None);
    assert!(json.records.contains('x'), "{json:?}");
}

fn parse(xml: &str) -> Result<SelectRequest, String> {
    let sub: SubS3Select = quick_xml::de::from_str(xml).map_err(|error| error.to_string())?;
    SelectRequest::from_sub(sub).map_err(|error| error.to_string())
}

#[test]
fn the_spellings_of_a_boolean_in_a_restore_request() {
    let parameters = |flag: &str| {
        format!(
            "<SelectParameters><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType>\
             <InputSerialization><CSV>{flag}</CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectParameters>"
        )
    };
    for flag in ["", "<AllowQuotedRecordDelimiter/>", "<AllowQuotedRecordDelimiter></AllowQuotedRecordDelimiter>"] {
        assert!(parse(&parameters(flag)).is_ok(), "{flag}");
    }
    for text in ["", "0", "f", "F", "FALSE", "false", "False", " false ", "1", "t", "T", "TRUE", "true", "True"] {
        assert!(parse(&parameters(&format!("<AllowQuotedRecordDelimiter>{text}</AllowQuotedRecordDelimiter>"))).is_ok(), "{text:?}");
    }
    let error = parse(&parameters("<AllowQuotedRecordDelimiter>maybe</AllowQuotedRecordDelimiter>")).err().unwrap();
    assert!(error.contains("invalid syntax"), "{error}");
}

/// Runs the query over `text` read as `compression` through a source that fails after `fail_after` bytes: an error of the stream or of the request.
async fn check_failing_source(text: &[u8], compression: &str, input: &str, fail_after: usize) {
    let outcome = run_failing(text, fail_after, &request("select count(*) from s3object", input, CSV_OUT)).await;
    if compression == "ZSTD" && fail_after == 0 {
        // (the zstd reader takes a source that fails before its first byte for an empty stream)
        assert_eq!(outcome.records, "0\n", "{outcome:?}");
        return;
    }
    assert!(outcome.stream_error.is_some() || outcome.request_error.is_some(), "{compression} after {fail_after} bytes: {outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compressed_objects_that_cannot_be_read_end_with_an_error() {
    let text: String = (0..3_000).map(|row| format!("{row},name{}\n", row % 97)).collect();
    for compression in ["GZIP", "BZIP2", "ZSTD", "LZ4", "SNAPPY", "S2"] {
        let input = format!("<CompressionType>{compression}</CompressionType><CSV/>");
        // the bytes of the text are not a stream of the compression: what Open says depends on the format, and the source that fails
        // in the middle of the stream says that it did
        for fail_after in [0usize, 3, 10, 40] {
            check_failing_source(text.as_bytes(), compression, &input, fail_after).await;
        }
        let outcome = run(text.as_bytes(), &request("select count(*) from s3object", &input, CSV_OUT)).await;
        assert!(outcome.stream_error.is_some() || outcome.request_error.is_some(), "{compression}: {outcome:?}");
    }
    let outcome = run(text.as_bytes(), &request("select count(*) from s3object", CSV_NONE, CSV_OUT)).await;
    assert_eq!(outcome.records, "3000\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_snappy_stream_whose_source_fails_after_its_identifier_ends_with_an_error() {
    // the identifier chunk of a framed stream, then the failure of the source: not an error of the compression
    let mut object = b"\xff\x06\x00\x00sNaPpY".to_vec();
    object.extend_from_slice(&[0u8; 64]);
    for compression in ["S2", "SNAPPY"] {
        let input = format!("<CompressionType>{compression}</CompressionType><CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>");
        let outcome = run_failing(&object, 10, &request("select count(*) from s3object", &input, CSV_OUT)).await;
        assert!(outcome.stream_error.is_some() || outcome.request_error.is_some(), "{compression}: {outcome:?}");
    }
}
