use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};

use super::{RecordReader, as_select_error, csv, json as json_records, sql};
use crate::internal::ioutil::IoCloser;
use crate::prelude::Result;

pub(super) struct Input {
    bytes: Cursor<Vec<u8>>,
    closes: Arc<AtomicUsize>,
}

impl Read for Input {
    fn read(&mut self, dst: &mut [u8]) -> std::io::Result<usize> {
        self.bytes.read(dst)
    }
}

impl Seek for Input {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(position)
    }
}

impl IoCloser for Input {
    fn close(&mut self) -> Result<()> {
        self.closes.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

pub(super) fn input(bytes: &[u8]) -> (Box<Input>, Arc<AtomicUsize>) {
    let closes = Arc::new(AtomicUsize::new(0));
    (
        Box::new(Input {
            bytes: Cursor::new(bytes.to_vec()),
            closes: closes.clone(),
        }),
        closes,
    )
}

fn read_json(record: &dyn sql::Record) -> Value {
    let mut bytes = Vec::new();
    record.write_json(&mut bytes);
    serde_json::from_slice(&bytes).unwrap()
}

pub(super) fn next(reader: &mut dyn RecordReader) -> Value {
    read_json(reader.read_into().unwrap().as_ref())
}

#[test]
fn csv_headers_and_custom_record_delimiters_name_each_field() {
    let (source, closes) = input(b"sku,quantity;#ignored;A-1,8;B-4,2;");
    let args = csv::ReaderArgs {
        file_header_info: csv::FileHeaderInfo::Use,
        record_delimiter: ";".into(),
        ..Default::default()
    };
    let mut reader: Box<dyn RecordReader> = Box::new(csv::new_reader(source, &args).unwrap());
    assert_eq!(next(reader.as_mut()), json!({"sku":"A-1", "quantity":"8"}));
    assert_eq!(next(reader.as_mut()), json!({"sku":"B-4", "quantity":"2"}));
    let end = reader.read_into().err().expect("the CSV ends after two rows");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    reader.close().unwrap();
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn ignoring_csv_headers_leaves_positional_column_names() {
    let (source, _) = input(b"sku,quantity\nB-4,2\n");
    let args = csv::ReaderArgs {
        file_header_info: csv::FileHeaderInfo::Ignore,
        ..Default::default()
    };
    let mut reader = csv::new_reader(source, &args).unwrap();
    assert_eq!(next(&mut reader), json!({"_1":"B-4", "_2":"2"}));
    reader.close().unwrap();
}

#[test]
fn invalid_text_encoding_in_a_csv_header_or_first_row_is_refused() {
    for header in [csv::FileHeaderInfo::Use, csv::FileHeaderInfo::None] {
        let (source, _) = input(b"sku,\xff\nA-1,8\n");
        let args = csv::ReaderArgs {
            file_header_info: header,
            ..Default::default()
        };
        let error = csv::new_reader(source, &args)
            .err()
            .expect("CSV encoding is verified before reading");
        let (code, _, _) = as_select_error(&error).unwrap();
        assert_eq!(code, "InvalidTextEncoding");
    }
}

#[test]
fn json_documents_keep_object_fields_and_wrap_scalar_values() {
    let (source, closes) = input(br#"{"sku":"B-4","inStock":true} false "#);
    let mut reader: Box<dyn RecordReader> = Box::new(json_records::new_reader(source));
    assert_eq!(next(reader.as_mut()), json!({"sku":"B-4","inStock":true}));
    assert_eq!(next(reader.as_mut()), json!({"_1":false}));
    let end = reader
        .read_into()
        .err()
        .expect("the JSON document ends after two values");
    assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    reader.close().unwrap();
    reader.close().unwrap();
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn malformed_json_documents_surface_a_typed_reader_error() {
    let (source, _) = input(b"{\"sku\":\"B-4\"}\n{unused: 2}");
    let mut reader = json_records::new_reader(source);
    assert_eq!(next(&mut reader), json!({"sku":"B-4"}));
    let second = reader.read_into();
    let error = match second {
        Err(error) => error,
        Ok(_) => reader
            .read_into()
            .err()
            .expect("a partially decoded object is followed by the error"),
    };
    let (code, _, _) = as_select_error(&error).unwrap();
    assert_eq!(code, "JSONParsingError");
    reader.close().unwrap();
}

#[test]
fn json_lines_keep_the_record_before_an_oversized_line() {
    let mut bytes = b"{\"sku\":\"A-1\"}\n{\"sku\":\"".to_vec();
    bytes.extend(std::iter::repeat_n(b'x', 1 << 20));
    bytes.extend_from_slice(b"\"}\n{\"sku\":\"B-2\"}\n");
    let (source, closes) = input(&bytes);
    let mut reader = json_records::new_p_reader(source);
    assert_eq!(next(&mut reader), json!({"sku":"A-1"}));
    let error = reader.read_into().err().expect("the second line exceeds the row limit");
    assert_eq!(as_select_error(&error).unwrap().0, "OverMaxRecordSize");
    reader.close().unwrap();
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn json_lines_surface_parse_errors_after_the_prior_complete_row() {
    let (source, _) = input(b"{\"sku\":\"A-1\"}\n{broken: true}\n");
    let mut reader = json_records::new_p_reader(source);
    assert_eq!(next(&mut reader), json!({"sku":"A-1"}));
    let error = match reader.read_into() {
        Err(error) => error,
        Ok(_) => reader.read_into().err().unwrap(),
    };
    assert_eq!(as_select_error(&error).unwrap().0, "JSONParsingError");
    reader.close().unwrap();
}

#[test]
fn a_csv_header_must_produce_a_record() {
    let args = csv::ReaderArgs {
        file_header_info: csv::FileHeaderInfo::Use,
        ..Default::default()
    };
    for bytes in [b"".as_slice(), b"# only a comment\n"] {
        let (source, _) = input(bytes);
        let error = csv::new_reader(source, &args).err().expect("USE requires a header row");
        assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
    }
    let (source, _) = input(b"b,a\n");
    let invalid = csv::ReaderArgs {
        field_delimiter: '\0',
        ..args
    };
    let error = csv::new_reader(source, &invalid)
        .err()
        .expect("the parser rejects a NUL delimiter");
    assert_eq!(as_select_error(&error).unwrap().0, "CSVParsingError");
}

#[test]
fn empty_csv_and_json_lines_close_after_reporting_the_end_of_input() {
    let (csv_source, csv_closes) = input(b"");
    let (json_source, json_closes) = input(b"");
    let readers: [Box<dyn RecordReader>; 2] = [
        Box::new(csv::new_reader(csv_source, &csv::ReaderArgs::default()).unwrap()),
        Box::new(json_records::new_p_reader(json_source)),
    ];
    for mut reader in readers {
        let error = reader.read_into().err().expect("an empty input contains no records");
        assert!(s3lite_errkit::is_stream_end(&error), "{error:#}");
        reader.close().unwrap();
    }
    assert_eq!(csv_closes.load(Ordering::Relaxed), 1);
    assert_eq!(json_closes.load(Ordering::Relaxed), 1);
}

#[test]
fn a_csv_worker_reports_invalid_dialect_when_there_is_no_header_to_validate() {
    let (source, _) = input(b"a,b\nc,d\n");
    let args = csv::ReaderArgs {
        field_delimiter: '\0',
        ..Default::default()
    };
    let mut reader = csv::new_reader(source, &args).unwrap();
    let error = reader.read_into().err().expect("the worker must reject the delimiter");
    assert_eq!(as_select_error(&error).unwrap().0, "CSVParsingError");
    reader.close().unwrap();
}

#[test]
fn csv_and_json_lines_read_all_rows_when_input_crosses_a_split_boundary() {
    let padding = "x".repeat(512 << 10);
    let (source, _) = input(format!("a,{padding}\nb,tail\n").as_bytes());
    let mut reader = csv::new_reader(source, &csv::ReaderArgs::default()).unwrap();
    assert_eq!(next(&mut reader), json!({"_1":"a","_2":padding}));
    assert_eq!(next(&mut reader), json!({"_1":"b","_2":"tail"}));
    reader.close().unwrap();

    let (source, _) = input(format!("{{\"value\":\"{padding}\"}}\n{{\"value\":\"tail\"}}\n").as_bytes());
    let mut reader = json_records::new_p_reader(source);
    assert_eq!(next(&mut reader), json!({"value":padding}));
    assert_eq!(next(&mut reader), json!({"value":"tail"}));
    reader.close().unwrap();
}

#[test]
fn closing_parallel_readers_early_abandons_unread_rows() {
    let (csv_source, csv_closes) = input(&b"a,1\nb,2\n".repeat(20_000));
    let (json_source, json_closes) = input(&b"{\"a\":1}\n{\"b\":2}\n".repeat(10_000));
    let readers: [Box<dyn RecordReader>; 2] = [
        Box::new(csv::new_reader(csv_source, &csv::ReaderArgs::default()).unwrap()),
        Box::new(json_records::new_p_reader(json_source)),
    ];
    for mut reader in readers {
        reader.read_into().unwrap();
        reader.close().unwrap();
        let end = reader.read_into().err().unwrap();
        assert!(s3lite_errkit::is_stream_end(&end), "{end:#}");
    }
    assert_eq!(csv_closes.load(Ordering::Relaxed), 1);
    assert_eq!(json_closes.load(Ordering::Relaxed), 1);
}

pub(super) struct ObjectReadFailure;

impl Read for ObjectReadFailure {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::ConnectionReset,
            "object response interrupted",
        ))
    }
}

impl IoCloser for ObjectReadFailure {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[test]
fn json_lines_report_a_read_failure_instead_of_returning_end_of_input() {
    let mut reader = json_records::new_p_reader(Box::new(ObjectReadFailure));
    let error = reader.read_into().err().unwrap();
    let source = s3lite_errkit::find::<_, std::io::Error>(&error).unwrap();
    assert_eq!(source.kind(), std::io::ErrorKind::ConnectionReset);
    reader.close().unwrap();
}

#[test]
fn json_lines_deliver_a_large_final_record_even_without_a_line_ending() {
    let payload = "x".repeat(150 << 10);
    let object = format!("{{\"data\":\"{payload}\"}}");
    let (source, _) = input(object.as_bytes());
    let mut reader = json_records::new_p_reader(source);
    assert_eq!(next(&mut reader), json!({"data":payload}));
    assert!(s3lite_errkit::is_stream_end(&reader.read_into().err().unwrap()));
    reader.close().unwrap();
}

#[test]
fn closing_a_document_reader_drains_buffered_records() {
    let (source, closes) = input(b"{\"sku\":\"A-1\"} {\"sku\":\"C-3\"} {\"sku\":\"B-4\"}");
    let mut reader = json_records::new_reader(source);
    assert_eq!(next(&mut reader), json!({"sku":"A-1"}));
    reader.close().unwrap();
    assert!(s3lite_errkit::is_stream_end(&reader.read_into().err().unwrap()));
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}

#[test]
fn a_closed_document_input_returns_eof_without_reading_the_object_again() {
    let (source, closes) = input(b"data that is still unread");
    let reader = json_records::SyncReadCloser {
        rc: parking_lot::Mutex::new(Some(source)),
    };
    reader.close().unwrap();
    assert_eq!(reader.read_into(&mut [0; 8]).unwrap(), 0);
    assert_eq!(closes.load(Ordering::Relaxed), 1);
}
