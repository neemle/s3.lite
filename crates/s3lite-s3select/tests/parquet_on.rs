//! Parquet input with the server switch on (`S3LITE_API_SELECT_PARQUET=on`). The engine reads the switch once per
//! process, so these tests have their own test binary: the `it` binary pins the switch-off behaviour.
#[path = "it/support.rs"]
#[allow(dead_code)] // the shared harness serves several test binaries, each uses part of it
mod support;

use parquet::data_type::{ByteArray, ByteArrayType, Int32Type};
use parquet::file::{properties::WriterProperties, writer::SerializedFileWriter};
use parquet::schema::parser::parse_message_type;
use s3lite_testkit::catch_panic;
use std::sync::{Arc, Once};
use support::{request, run, CSV_OUT};

fn switch_on() {
    static ONCE: Once = Once::new();
    // FIXME: Audit that the environment access only happens in single-threaded code.
    ONCE.call_once(|| unsafe { std::env::set_var("S3LITE_API_SELECT_PARQUET", "on") });
}

fn parquet_object() -> Vec<u8> {
    let text = "message m { REQUIRED INT32 id; REQUIRED BYTE_ARRAY name (UTF8); }";
    let schema = Arc::new(parse_message_type(text).unwrap());
    let mut buffer = Vec::new();
    let mut w = SerializedFileWriter::new(&mut buffer, schema, Arc::new(WriterProperties::builder().build())).unwrap();
    let mut rg = w.next_row_group().unwrap();
    let mut col = rg.next_column().unwrap().unwrap();
    col.typed::<Int32Type>().write_batch(&[1, 2, 3], None, None).unwrap();
    col.close().unwrap();
    let mut col = rg.next_column().unwrap().unwrap();
    let names: Vec<ByteArray> = ["alice", "bob", "carol"].iter().map(|name| ByteArray::from(*name)).collect();
    col.typed::<ByteArrayType>().write_batch(&names, None, None).unwrap();
    col.close().unwrap();
    rg.close().unwrap();
    w.close().unwrap();
    buffer
}

fn req(sql: &str) -> String {
    request(sql, "<Parquet/>", CSV_OUT)
}

#[tokio::test]
async fn parquet_rows_are_filtered_and_projected() {
    switch_on();
    let output = run(&parquet_object(), &req("select s.name from s3object s where s.id > 1")).await;
    assert_eq!(output.records, "bob\ncarol\n");
    assert_eq!(output.stream_error, None);
}

#[tokio::test]
async fn parquet_aggregates() {
    switch_on();
    let output = run(&parquet_object(), &req("select count(*), sum(s.id) from s3object s")).await;
    assert_eq!(output.records, "3,6\n");
}

#[tokio::test]
async fn parquet_scan_ranges_are_rejected() {
    switch_on();
    let replace = req("select * from s3object").replace(
        "</SelectObjectContentRequest>",
        "<ScanRange><Start>1</Start></ScanRange></SelectObjectContentRequest>",
    );
    let output = run(&parquet_object(), &replace).await;
    assert!(output.request_error.is_some(), "{output:?}");
}

#[tokio::test]
async fn a_truncated_parquet_file_is_rejected_with_the_parsing_error() {
    switch_on();
    let good = parquet_object();
    let output = run(&good[..good.len() - 9], &req("select * from s3object")).await;
    let (code, message) = output.request_error.expect("the footer is gone");
    assert_eq!(code, "ParquetParsingError");
    assert!(message.starts_with("Error parsing Parquet file"), "{message}");
}

#[test]
fn damaged_parquet_never_panics() {
    switch_on();
    let good = parquet_object();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut cases: Vec<(String, Vec<u8>)> = vec![("empty".into(), vec![]), ("magic only".into(), b"PAR1PAR1".to_vec())];
    for cut in [4, 8, good.len() / 2, good.len() - 8, good.len() - 1] {
        cases.push((format!("cut at {cut}"), good[..cut].to_vec()));
    }
    for at in (0..good.len()).step_by(7) {
        let mut test_good = good.clone();
        test_good[at] ^= 0xff;
        cases.push((format!("flip {at}"), test_good));
    }
    for (label, object) in cases {
        let panic_result = catch_panic(|| rt.block_on(run(&object, &req("select * from s3object"))));
        assert!(panic_result.is_ok(), "{label}: panicked: {:?}", panic_result.err());
    }
}

#[tokio::test]
async fn a_scan_range_with_only_an_end_is_rejected_too() {
    switch_on();
    let replace = req("select * from s3object").replace("</SelectObjectContentRequest>", "<ScanRange><End>10</End></ScanRange></SelectObjectContentRequest>");
    let output = run(&parquet_object(), &replace).await;
    assert!(output.request_error.is_some(), "{output:?}");
}

/// Overwrites the byte `at` of the file with each of a few values and adds the message of the request error (if any) to `messages`.
async fn collect_damage_messages(good: &[u8], at: usize, messages: &mut std::collections::BTreeSet<String>) {
    for value in [0x00u8, 0xff, 0x80, 0x01, 0x7f] {
        let mut object = good.to_vec();
        object[at] = value;
        let outcome = run(&object, &req("select * from s3object")).await;
        if let Some((_, message)) = outcome.request_error {
            messages.insert(message);
        }
    }
}

#[tokio::test]
async fn a_page_that_cannot_be_decoded_is_an_error_of_the_request() {
    switch_on();
    let good = parquet_object();
    let mut messages = std::collections::BTreeSet::new();
    for at in 0..good.len() {
        collect_damage_messages(&good, at, &mut messages).await;
    }
    // the decoder panics on some of the files (it indexes into pages it has not checked): the request is refused like any other damaged file
    assert_eq!(messages.len(), 1, "{messages:?}");
}
