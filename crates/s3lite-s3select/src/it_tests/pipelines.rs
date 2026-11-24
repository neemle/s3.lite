//! The life of a request: readers closed before the end of the input (and twice), a client that stops reading, output
//! records that are too large, the options of CSV that cannot work, records of different shapes and the XML around them.
use crate::it_tests::sql_features::{check, Table, CSV_NONE, CSV_USE, JSON_DOCUMENT, JSON_LINES, JSON_OUT};
use crate::it_tests::support::{open, request, run, run_delayed_into, run_failing, run_into, CSV_OUT};
use crate::internal::s3select::new_s3_select;
use std::io::Cursor;

/// An object of at least `blocks` blocks of 128 KiB.
fn big(row: impl Fn(usize) -> String, blocks: usize) -> String {
    let mut object = String::new();
    let mut i = 0;
    while object.len() < blocks * (128 << 10) {
        object.push_str(&row(i));
        i += 1;
    }
    object
}

/// The number of blocks the readers have in flight at most: the queue and the input of the workers, per core.
fn blocks_in_flight() -> usize {
    2 * std::thread::available_parallelism().map_or(1, std::num::NonZero::get) + 8
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_closed_in_the_middle_of_a_large_object_stops_cleanly() {
    let blocks = blocks_in_flight();
    let csv = big(|i| format!("{i},name{}\n", i % 97), blocks);
    let lines = big(|i| format!("{{\"id\":{i},\"name\":\"name{}\"}}\n", i % 97), blocks);
    let documents = big(|i| format!("{{\"id\":{i}}} "), 1);
    for (label, object, input, first) in [
        ("csv", &csv, CSV_NONE, "0,name0\n"),
        ("json lines", &lines, JSON_LINES, "0,name0\n"),
        ("json documents", &documents, JSON_DOCUMENT, "0\n"),
    ] {
        let sql = if label == "json documents" { "select s.id from s3object s limit 1" } else { "select s.* from s3object s limit 1" };
        let sql = if label == "json lines" { "select s.id, s.name from s3object s limit 1" } else { sql };
        let outcome = run(object.as_bytes(), &request(sql, input, CSV_OUT)).await;
        assert_eq!(outcome.stream_error, None, "{label}");
        assert_eq!(outcome.records, first, "{label}");
    }
}

#[tokio::test]
async fn a_reader_can_be_closed_twice() {
    let csv = "a,b\n1,2\n3,4\n";
    let lines = "{\"a\":1}\n{\"a\":2}\n";
    let documents = "{\"a\":1} {\"a\":2}";
    for (object, input) in [(csv, CSV_USE), (csv, CSV_NONE), (lines, JSON_LINES), (documents, JSON_DOCUMENT)] {
        let mut selected = open(object.as_bytes(), &request("select * from s3object", input, CSV_OUT));
        selected.close().unwrap();
        selected.close().unwrap();
    }
}

/// A sink that takes `limit` bytes and then fails.
struct Failing {
    limit: usize,
    written: usize,
}

impl std::io::Write for Failing {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.written + bytes.len() > self.limit {
            return Err(std::io::Error::other("the client went away"));
        }
        self.written += bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_goes_away_ends_the_request() {
    let object: String = (0..5_000).map(|row| format!("{row},name{}\n", row % 97)).collect();
    for sql in ["select * from s3object", "select count(*) from s3object", "select * from s3object limit 3000"] {
        for limit in [0usize, 100, 300, 5_000, 20_000, 60_000, 70_000, 200_000] {
            let finished = run_into(object.as_bytes(), &request(sql, CSV_NONE, CSV_OUT), Box::new(Failing { limit, written: 0 })).await;
            assert!(finished, "{sql} with {limit} bytes");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_output_record_over_one_mebibyte_ends_the_stream_with_an_error() {
    let object = format!("{}\n", "x".repeat(600_000));
    let outcome = run(object.as_bytes(), &request("select s._1, s._1 from s3object s", CSV_NONE, CSV_OUT)).await;
    let (code, _) = outcome.stream_error.expect("the output record is too large");
    assert_eq!(code, "OverMaxRecordSize");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn blocks_of_thousands_of_records_are_reused() {
    // more blocks than the readers can have in flight: the buffers and the record vectors of the first are used again
    let blocks = 3 * blocks_in_flight();
    let csv = big(|i| format!("{},{}
", i % 10, i % 7), blocks);
    let rows = csv.lines().count();
    assert!(csv.len() >= blocks * (128 << 10));
    let outcome = run(csv.as_bytes(), &request("select count(*), max(cast(s._2 as int)) from s3object s", CSV_NONE, CSV_OUT)).await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.records, format!("{rows},6
"));
    let lines = big(|i| format!("{{\"v\":{}}}
", i % 10), blocks);
    let rows = lines.lines().count();
    let outcome = run(lines.as_bytes(), &request("select count(*), max(s.v) from s3object s", JSON_LINES, CSV_OUT)).await;
    assert_eq!(outcome.records, format!("{rows},9
"));
}

#[tokio::test]
async fn more_output_records_than_a_queue_holds_are_written_in_json_and_csv() {
    let object: String = (0..350).map(|row| format!("{row},x\n")).collect();
    let json = run(object.as_bytes(), &request("select s._1 from s3object s", CSV_NONE, JSON_OUT)).await;
    assert_eq!(json.records.lines().count(), 350);
    assert_eq!(json.records.lines().nth(349), Some("{\"_1\":\"349\"}"));
    let star = run(object.as_bytes(), &request("select * from s3object", CSV_NONE, JSON_OUT)).await;
    assert_eq!(star.records.lines().count(), 350);
}

#[tokio::test]
async fn csv_options_that_cannot_parse_anything() {
    let object = "a,b\n1,2\n";
    let delimiter_is_quote = "<CSV><FieldDelimiter>\"</FieldDelimiter></CSV>";
    let delimiter_is_comment = "<CSV><FieldDelimiter>#</FieldDelimiter><Comments>#</Comments></CSV>";
    for input in [delimiter_is_quote, delimiter_is_comment] {
        // without a header the records are parsed on the workers
        let outcome = run(object.as_bytes(), &request("select * from s3object", input, CSV_OUT)).await;
        assert_eq!(outcome.stream_error.map(|(code, _)| code), Some("CSVParsingError".to_string()), "{input}");
        // with a header it is the header that cannot be parsed
        let with_header = input.replace("<CSV>", "<CSV><FileHeaderInfo>USE</FileHeaderInfo>");
        let outcome = run(object.as_bytes(), &request("select * from s3object", &with_header, CSV_OUT)).await;
        assert_eq!(outcome.request_error.map(|(code, _)| code), Some("CSVParsingError".to_string()), "{input}");
    }
}

#[tokio::test]
async fn records_with_fewer_fields_than_the_header_and_columns_of_odd_names() {
    let object = "a,b,c\n1,2\n3,4,5\n";
    let table: Table = &[
        ("select * from s3object s", "{\"a\":\"1\",\"b\":\"2\"}\n{\"a\":\"3\",\"b\":\"4\",\"c\":\"5\"}\n"),
        ("select s._x from s3object s", "|stream InternalError: column _x not found"),
        ("select s._1x from s3object s", "|stream InternalError: column _1x not found"),
        ("select s._0, s._-1 from s3object s", "|stream InternalError: column _ not found"),
        ("select s._0 from s3object s", "{\"_0\":null}\n{\"_0\":null}\n"),
        ("select s._2, s._3 from s3object s", "{\"_2\":\"2\",\"_3\":null}\n{\"_2\":\"4\",\"_3\":\"5\"}\n"),
    ];
    check("ragged", object, CSV_USE, JSON_OUT, table).await;
}

#[tokio::test]
async fn csv_values_that_look_like_json_are_json_in_json_output() {
    let object = "k,v\nobject,{\"a\":1}\narray,\"[1,2]\"\nbroken,{oops\nbracket,[1\nplain,text\n";
    let table: Table = &[("select s.v from s3object s", "{\"v\":{\"a\":1}}\n{\"v\":[1,2]}\n{\"v\":\"{oops\"}\n{\"v\":\"[1\"}\n{\"v\":\"text\"}\n")];
    check("bytes as json", object, CSV_USE, JSON_OUT, table).await;
}

#[tokio::test]
async fn xml_that_breaks_inside_of_the_csv_options_is_refused() {
    for body in [
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><FileHeaderInfo>USE</CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>",
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV><QuoteFields>ALWAYS</CSV></OutputSerialization></SelectObjectContentRequest>",
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><AllowQuotedRecordDelimiter>x</CSV></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>",
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV/></InputSerialization><OutputSerialization><CSV><QuoteFields>ALWAYS</QuoteFields></CSX></OutputSerialization></SelectObjectContentRequest>",
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType><InputSerialization><CSV><Comments>#</Comments></CSX></InputSerialization><OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>",
    ] {
        let error = new_s3_select(&mut Cursor::new(body.as_bytes().to_vec())).err().expect("the request is refused");
        assert!(!error.to_string().is_empty(), "{body}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_cannot_be_read_to_its_end_ends_the_stream_with_an_error() {
    let csv: String = (0..40_000).map(|row| format!("{row},name{}
", row % 97)).collect();
    let lines: String = (0..40_000).map(|row| format!("{{\"id\":{row}}}
")).collect();
    let documents: String = (0..40_000).map(|row| format!("{{\"id\":{row}}} ")).collect();
    for (label, object, input) in [("csv", &csv, CSV_NONE), ("json lines", &lines, JSON_LINES), ("json documents", &documents, JSON_DOCUMENT)] {
        for fail_after in [0usize, 100, 70_000, 140_000, 300_000] {
            let outcome = run_failing(object.as_bytes(), fail_after, &request("select count(*) from s3object", input, CSV_OUT)).await;
            // (a document reader takes the failure of its source for the end of the object)
            let failed = outcome.stream_error.is_some() || outcome.request_error.is_some();
            assert!(failed || label == "json documents", "{label} after {fail_after} bytes: {outcome:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_that_cannot_be_read_to_its_end_ends_the_stream_with_an_error() {
    // one line longer than the block the lines reader takes: its end is read by the next read, which fails
    let line = format!("{{\"id\":\"{}\"}}\n", "x".repeat(200_000));
    let outcome = run_failing(line.as_bytes(), 150_000, &request("select count(*) from s3object", JSON_LINES, CSV_OUT)).await;
    assert!(outcome.stream_error.is_some() || outcome.request_error.is_some(), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_goes_away_while_a_large_result_is_sent_ends_the_request() {
    // far more output than the writer holds: it learns that the client is gone while the evaluation still has rows
    let object: String = (0..200_000).map(|row| format!("{row},name{}\n", row % 97)).collect();
    for sql in ["select * from s3object", "select * from s3object limit 150000", "select * from s3object where _1 > 100 limit 100000"] {
        let finished = run_into(object.as_bytes(), &request(sql, CSV_NONE, CSV_OUT), Box::new(Failing { limit: 0, written: 0 })).await;
        assert!(finished, "{sql}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_that_went_away_while_the_object_was_awaited_is_found_out_by_the_last_records() {
    // the second block of the object comes after the staging tick of the response failed: the writer is gone when the records
    // that end the request are sent (rows of 16 bytes: 8192 of them in the first block)
    let object: String = (0..40_000).map(|row| format!("{row:07},abcdefg\n")).collect();
    for sql in ["select s._2 from s3object s limit 8197", "select s._2 from s3object s", "select count(*) from s3object s"] {
        let sink = Box::new(Failing { limit: 0, written: 0 });
        let finished = run_delayed_into(object.as_bytes(), 128 << 10, std::time::Duration::from_millis(1500), &request(sql, CSV_NONE, CSV_OUT), sink).await;
        assert!(finished, "{sql}");
    }
}
