//! Objects larger than the blocks the readers split their input into (128 KiB) and than one record may be (1 MiB).
use crate::it_tests::support::{request, run, CSV_OUT};

const CSV_NONE: &str = "<CSV/>";
const JSON_LINES: &str = "<JSON><Type>LINES</Type></JSON>";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn json_lines_over_many_blocks_are_all_read() {
    let object: String = (0..30_000).map(|row| format!("{{\"id\":{row},\"pad\":\"{}\"}}\n", "x".repeat(20))).collect();
    assert!(object.len() > 3 * (128 << 10));
    let outcome = run(object.as_bytes(), &request("select count(*), max(s.id) from s3object s", JSON_LINES, CSV_OUT)).await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.records, "30000,29999\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_json_line_longer_than_the_read_buffer_is_read() {
    let object = format!("{{\"v\":\"{}\"}}\n{{\"v\":\"short\"}}\n", "x".repeat(300_000));
    let outcome = run(object.as_bytes(), &request("select char_length(s.v) from s3object s", JSON_LINES, CSV_OUT)).await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.records, "300000\n5\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_json_line_over_one_mebibyte_ends_the_stream_with_an_error() {
    let object = format!("{{\"v\":\"ok\"}}\n{{\"v\":\"{}\"}}\n{{\"v\":\"after\"}}\n", "x".repeat(1_200_000));
    let outcome = run(object.as_bytes(), &request("select s.v from s3object s", JSON_LINES, CSV_OUT)).await;
    let (code, _) = outcome.stream_error.expect("the long line is an error");
    assert_eq!(code, "OverMaxRecordSize");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_final_json_line_over_one_mebibyte_without_a_newline_is_an_error_too() {
    let object = format!("{{\"v\":\"{}\"}}", "x".repeat(1_200_000));
    let outcome = run(object.as_bytes(), &request("select s.v from s3object s", JSON_LINES, CSV_OUT)).await;
    let (code, _) = outcome.stream_error.expect("the long line is an error");
    assert_eq!(code, "OverMaxRecordSize");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn csv_over_many_blocks_is_all_read() {
    let object: String = (0..100_000).map(|row| format!("{row},name{}\n", row % 97)).collect();
    assert!(object.len() > 3 * (128 << 10));
    let outcome = run(object.as_bytes(), &request("select count(*), max(cast(s._1 as int)) from s3object s", CSV_NONE, CSV_OUT)).await;
    assert_eq!(outcome.stream_error, None);
    assert_eq!(outcome.records, "100000,99999\n");
}
