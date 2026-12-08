//! The rows of a parquet file as records: every kind of column, the annotations that make a timestamp, groups, optional and
//! repeated columns, the end of the rows, and what a file that is not parquet, is cut short or is damaged does.
use super::*;
use ::parquet::data_type::{BoolType, ByteArray, ByteArrayType, DataType, DoubleType, FloatType, Int32Type, Int64Type};
use ::parquet::file::properties::WriterProperties;
use ::parquet::file::writer::{SerializedFileWriter, SerializedRowGroupWriter};
use ::parquet::schema::parser::parse_message_type;
use serde_json::{json, Value};
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// The object of a request: the bytes of the file, closed explicitly.
struct Object {
    bytes: Cursor<Vec<u8>>,
    closed: Arc<AtomicBool>,
}

impl Read for Object {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.bytes.read(buffer)
    }
}

impl Seek for Object {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(position)
    }
}

impl crate::internal::ioutil::IoCloser for Object {
    fn close(&mut self) -> Result<()> {
        self.closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

fn open(bytes: Vec<u8>) -> Result<(Reader, Arc<AtomicBool>)> {
    let closed = Arc::new(AtomicBool::new(false));
    new_parquet_reader(Box::new(Object { bytes: Cursor::new(bytes), closed: closed.clone() })).map(|reader| (reader, closed))
}

/// Writes one column of the row group.
fn put<T: DataType>(group: &mut SerializedRowGroupWriter<'_, &mut Vec<u8>>, values: &[T::T], definitions: Option<&[i16]>, repetitions: Option<&[i16]>) {
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<T>().write_batch(values, definitions, repetitions).unwrap();
    column.close().unwrap();
}

macro_rules! parquet_file {
    ($schema:expr, |$group:ident| $columns:block) => {{
        let schema = Arc::new(parse_message_type($schema).unwrap());
        let mut buffer = Vec::new();
        let mut writer = SerializedFileWriter::new(&mut buffer, schema, Arc::new(WriterProperties::builder().build())).unwrap();
        let mut $group = writer.next_row_group().unwrap();
        $columns
        $group.close().unwrap();
        writer.close().unwrap();
        buffer
    }};
}

fn text(values: &[&str]) -> Vec<ByteArray> {
    values.iter().map(|value| ByteArray::from(*value)).collect()
}

/// Every record of the file as the JSON object the select engine sees, in the order of the schema.
fn rows(reader: &mut Reader) -> Vec<Value> {
    let mut rows = Vec::new();
    loop {
        match reader.read_into() {
            Ok(record) => {
                let mut line = Vec::new();
                record.write_json(&mut line);
                rows.push(serde_json::from_slice(&line).unwrap());
            }
            Err(error) => {
                assert!(s3lite_errkit::is_stream_end(&error), "the rows end with the end of the stream: {error:#}");
                return rows;
            }
        }
    }
}

#[test]
fn a_file_of_plain_columns_gives_a_record_per_row_with_the_value_of_each_column() {
    let bytes = parquet_file!(
        "message m { REQUIRED BOOLEAN flag; REQUIRED INT32 tiny (INT_8); REQUIRED INT32 short (INT_16); REQUIRED INT32 plain; REQUIRED INT32 ubyte (UINT_8); \
         REQUIRED INT32 ushort (UINT_16); REQUIRED INT32 uint (UINT_32); REQUIRED INT64 big; REQUIRED INT64 ubig (UINT_64); REQUIRED FLOAT single; \
         REQUIRED DOUBLE double; REQUIRED BYTE_ARRAY name (UTF8); REQUIRED BYTE_ARRAY blob; }",
        |group| {
            put::<BoolType>(&mut group, &[true, false], None, None);
            put::<Int32Type>(&mut group, &[-5, 5], None, None);
            put::<Int32Type>(&mut group, &[-300, 300], None, None);
            put::<Int32Type>(&mut group, &[7, 70_000], None, None);
            put::<Int32Type>(&mut group, &[200, 255], None, None);
            put::<Int32Type>(&mut group, &[60_000, 65_535], None, None);
            // the unsigned 32 bit values wrap like the signed ones of the reference reader
            put::<Int32Type>(&mut group, &[-1, 1], None, None);
            put::<Int64Type>(&mut group, &[1 << 40, -1], None, None);
            put::<Int64Type>(&mut group, &[-1, 2], None, None);
            put::<FloatType>(&mut group, &[1.5, -0.25], None, None);
            put::<DoubleType>(&mut group, &[f64::NAN, 2.5], None, None);
            put::<ByteArrayType>(&mut group, &text(&["alice", "bob"]), None, None);
            put::<ByteArrayType>(&mut group, &text(&["raw", "bytes"]), None, None);
        }
    );
    let (mut reader, closed) = open(bytes).unwrap();
    assert_eq!(
        rows(&mut reader),
        vec![
            json!({"flag": true, "tiny": -5, "short": -300, "plain": 7, "ubyte": 200, "ushort": 60000, "uint": -1, "big": 1099511627776_i64, "ubig": -1, "single": 1.5, "double": null, "name": "alice", "blob": "raw"}),
            json!({"flag": false, "tiny": 5, "short": 300, "plain": 70000, "ubyte": 255, "ushort": 65535, "uint": 1, "big": -1, "ubig": 2, "single": -0.25, "double": 2.5, "name": "bob", "blob": "bytes"}),
        ],
        "a number that is not finite has no JSON value"
    );
    // the same record as a line of CSV
    let (mut again, _) = open(parquet_file!("message m { REQUIRED INT32 id; REQUIRED BYTE_ARRAY name (UTF8); REQUIRED DOUBLE ratio; }", |group| {
        put::<Int32Type>(&mut group, &[7], None, None);
        put::<ByteArrayType>(&mut group, &text(&["alice"]), None, None);
        put::<DoubleType>(&mut group, &[0.5], None, None);
    }))
    .unwrap();
    let mut line = Vec::new();
    again.read_into().unwrap().write_csv(&mut line, crate::internal::s3select::sql::WriteCSVOpts { field_delimiter: ',', quote: '"', quote_escape: '"', always_quote: false }).unwrap();
    assert_eq!(String::from_utf8(line).unwrap(), "7,alice,0.5
");
    assert!(!closed.load(Ordering::SeqCst));
    reader.close().unwrap();
    assert!(closed.load(Ordering::SeqCst), "closing the reader closes the object");
    assert!(s3lite_errkit::is_stream_end(&reader.read_into().err().expect("no row is left")), "the end of the rows stays the end");
}

#[test]
fn the_annotations_of_a_column_make_a_date_or_a_timestamp_in_utc_and_nothing_else_does() {
    let bytes = parquet_file!(
        "message m { REQUIRED INT32 day (DATE); REQUIRED INT32 far_day (DATE); REQUIRED INT64 millis (TIMESTAMP_MILLIS); REQUIRED INT64 millis_utc (TIMESTAMP(MILLIS,true)); REQUIRED INT64 micros (TIMESTAMP_MICROS); \
         REQUIRED INT64 nanos (TIMESTAMP(NANOS,true)); REQUIRED INT64 micros_utc (TIMESTAMP(MICROS,true)); REQUIRED INT64 local (TIMESTAMP(NANOS,false)); \
         REQUIRED INT64 far_millis (TIMESTAMP_MILLIS); REQUIRED INT64 count; }",
        |group| {
            // 2020-01-01 and a day past the last year a timestamp has
            put::<Int32Type>(&mut group, &[18262], None, None);
            put::<Int32Type>(&mut group, &[i32::MAX], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_001_000], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_002_000], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_001_500_000], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_001_000_000_123], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_060_000_000], None, None);
            put::<Int64Type>(&mut group, &[1_577_880_001_000], None, None);
            put::<Int64Type>(&mut group, &[i64::MAX], None, None);
            put::<Int64Type>(&mut group, &[42], None, None);
        }
    );
    let (mut reader, _) = open(bytes).unwrap();
    assert_eq!(
        rows(&mut reader),
        vec![json!({
            "day": "2020T",
            "far_day": i64::from(i32::MAX),
            "millis": "2020-01-01T12:00:01Z",
            "millis_utc": "2020-01-01T12:00:02Z",
            "micros": "2020-01-01T12:00:01.5Z",
            "nanos": "2020-01-01T12:00:01.000000123Z",
            "micros_utc": "2020-01-01T12:01Z",
            "local": 1_577_880_001_000_i64,
            "far_millis": i64::MAX,
            "count": 42,
        })]
    );
}

#[test]
fn groups_optional_and_repeated_columns_are_read_by_their_dotted_path() {
    let bytes = parquet_file!(
        "message m { REQUIRED INT32 id; OPTIONAL group point { REQUIRED INT32 x; OPTIONAL BYTE_ARRAY label (UTF8); } OPTIONAL BYTE_ARRAY note (UTF8); \
         REPEATED INT32 tags; OPTIONAL group names (LIST) { REPEATED group list { OPTIONAL BYTE_ARRAY element (UTF8); } } }",
        |group| {
            put::<Int32Type>(&mut group, &[1, 2], None, None);
            put::<Int32Type>(&mut group, &[5], Some(&[1, 0]), None);
            put::<ByteArrayType>(&mut group, &text(&["origin"]), Some(&[2, 0]), None);
            put::<ByteArrayType>(&mut group, &text(&["hello"]), Some(&[1, 0]), None);
            put::<Int32Type>(&mut group, &[10, 20], Some(&[1, 1, 0]), Some(&[0, 1, 0]));
            put::<ByteArrayType>(&mut group, &text(&["a"]), Some(&[3, 0]), Some(&[0, 0]));
        }
    );
    let (mut reader, _) = open(bytes).unwrap();
    assert_eq!(
        rows(&mut reader),
        vec![
            json!({"id": 1, "point.x": 5, "point.label": "origin", "note": "hello", "tags": [10, 20], "names.list.element": null}),
            json!({"id": 2, "point.x": null, "point.label": null, "note": null, "tags": [], "names.list.element": null}),
        ],
        "a column inside a list is null, a missing group gives null columns, a repeated column is an array"
    );
}

#[test]
fn the_value_of_a_field_is_its_json_value_and_what_has_none_is_null() {
    use ::parquet::data_type::Decimal;
    use ::parquet::record::Field;
    assert_eq!(convert(&Field::Bool(true), Meaning::Plain), json!(true));
    assert_eq!(convert(&Field::Byte(-3), Meaning::Plain), json!(-3));
    assert_eq!(convert(&Field::UByte(250), Meaning::Plain), json!(250));
    assert_eq!(convert(&Field::UShort(65_000), Meaning::Plain), json!(65_000));
    assert_eq!(convert(&Field::ULong(u64::MAX), Meaning::Plain), json!(-1), "an unsigned 64 bit value wraps like the reference reader's");
    assert_eq!(convert(&Field::Float(0.5), Meaning::Plain), json!(0.5));
    assert_eq!(convert(&Field::Double(f64::INFINITY), Meaning::Plain), Value::Null);
    assert_eq!(convert(&Field::Str("text".to_string()), Meaning::Plain), json!("text"));
    assert_eq!(convert(&Field::Bytes(ByteArray::from("bin")), Meaning::Plain), json!("bin"));
    assert_eq!(convert(&Field::Decimal(Decimal::from_i32(12345, 9, 2)), Meaning::Plain), json!("\u{0}\u{0}09"), "the bytes of a decimal as text");
    assert_eq!(convert(&Field::Date(18262), Meaning::Date), json!("2020T"));
    assert_eq!(convert(&Field::Date(18262), Meaning::Plain), json!(18262));
    assert_eq!(convert(&Field::TimestampMillis(1_577_880_001_000), Meaning::Timestamp(Unit::Millis)), json!("2020-01-01T12:00:01Z"));
    assert_eq!(convert(&Field::TimestampMicros(1_000), Meaning::Plain), json!(1_000));
    assert_eq!(convert(&Field::Null, Meaning::Plain), Value::Null);
}

#[test]
fn a_file_that_is_not_parquet_or_cannot_be_read_is_the_parsing_error_of_the_request() {
    for bytes in [b"this is not a parquet file".to_vec(), Vec::new(), b"PAR1PAR1".to_vec()] {
        let error = open(bytes).err().expect("not a parquet file");
        assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");
    }
    // a file cut short loses its footer
    let whole = parquet_file!("message m { REQUIRED INT32 id; }", |group| {
        put::<Int32Type>(&mut group, &[1, 2, 3], None, None);
    });
    let error = open(whole[..whole.len() - 9].to_vec()).err().expect("no footer");
    assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");

    // an object that cannot be positioned or read
    struct Broken {
        position_fails: bool,
    }
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("the object cannot be read"))
        }
    }
    impl Seek for Broken {
        fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
            if self.position_fails { Err(std::io::Error::other("the object cannot be positioned")) } else { Ok(0) }
        }
    }
    impl crate::internal::ioutil::IoCloser for Broken {
        fn close(&mut self) -> Result<()> {
            Ok(())
        }
    }
    for (position_fails, cause) in [(true, "positioned"), (false, "read")] {
        let error = new_parquet_reader(Box::new(Broken { position_fails })).err().expect("the object fails");
        assert!(error.to_string().contains("Error parsing Parquet file") && format!("{error:#}").contains(cause), "{error:#}");
    }
}


/// The file `damaged_files_..` damages: three rows of an integer and a text column.
fn small_file() -> Vec<u8> {
    parquet_file!("message m { REQUIRED INT32 id; REQUIRED BYTE_ARRAY name (UTF8); }", |group| {
        put::<Int32Type>(&mut group, &[1, 2, 3], None, None);
        put::<ByteArrayType>(&mut group, &text(&["alice", "bob", "carol"]), None, None);
    })
}

#[test]
fn a_damaged_file_never_panics_it_is_the_parsing_error_of_the_request_or_ends_the_rows_with_it() {
    let good = small_file();
    let (mut whole, _) = open(good.clone()).unwrap();
    assert_eq!(rows(&mut whole).len(), 3);

    // the decoder of the crate panics on some damaged pages and some damaged footers: the reader answers with an error
    let (mut panicked, mut cut_short, mut failed_later, mut intact) = (0, 0, 0, 0);
    for at in 0..good.len() {
        for value in [0x00u8, 0xff, 0x80, 0x01, 0x7f] {
            let mut damaged = good.clone();
            damaged[at] = value;
            match open(damaged) {
                Err(error) => {
                    assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");
                    if format!("{error:#}").contains("damaged file") {
                        panicked += 1;
                    } else {
                        cut_short += 1;
                    }
                }
                Ok((mut reader, _)) => loop {
                    match reader.read_into() {
                        Ok(_) => {}
                        Err(error) if s3lite_errkit::is_stream_end(&error) => {
                            intact += 1;
                            break;
                        }
                        Err(error) => {
                            assert!(error.to_string().contains("Error parsing Parquet file"), "{error:#}");
                            failed_later += 1;
                            break;
                        }
                    }
                },
            }
        }
    }
    assert!(panicked > 0 && cut_short > 0 && failed_later > 0 && intact > 0, "{panicked} {cut_short} {failed_later} {intact}");
}
