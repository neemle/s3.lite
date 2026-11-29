//! The Parquet input of a request: the server switch, the scan ranges the format does not have, and the reader a file gives.
use super::read_closer::stats_of;
use super::select_request::open_parquet_if;
use super::ReadSeekCloser;
use crate::internal::ioutil::IoCloser;
use ::parquet::data_type::{ByteArray, ByteArrayType, Int32Type};
use ::parquet::file::properties::WriterProperties;
use ::parquet::file::writer::SerializedFileWriter;
use ::parquet::schema::parser::parse_message_type;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;

struct Object(Cursor<Vec<u8>>);

impl Read for Object {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Seek for Object {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.0.seek(position)
    }
}

impl IoCloser for Object {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

fn object(bytes: Vec<u8>) -> Box<dyn ReadSeekCloser> {
    Box::new(Object(Cursor::new(bytes)))
}

/// A file of two rows: (1, "alice") and (2, "bob").
fn file() -> Vec<u8> {
    let schema = Arc::new(parse_message_type("message m { REQUIRED INT32 id; REQUIRED BYTE_ARRAY name (UTF8); }").unwrap());
    let mut buffer = Vec::new();
    let mut writer = SerializedFileWriter::new(&mut buffer, schema, Arc::new(WriterProperties::builder().build())).unwrap();
    let mut group = writer.next_row_group().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<Int32Type>().write_batch(&[1, 2], None, None).unwrap();
    column.close().unwrap();
    let mut column = group.next_column().unwrap().unwrap();
    column.typed::<ByteArrayType>().write_batch(&[ByteArray::from("alice"), ByteArray::from("bob")], None, None).unwrap();
    column.close().unwrap();
    group.close().unwrap();
    writer.close().unwrap();
    buffer
}

#[test]
fn the_format_is_refused_when_the_server_has_it_off_and_a_range_is_refused_when_it_is_on() {
    let off = open_parquet_if(false, object(file()), 0, -1).err().expect("the switch is off");
    assert_eq!(off.to_string(), "parquet format parsing not enabled on server");
    for (offset, length) in [(5, -1), (0, 10), (-3, -1)] {
        let refused = open_parquet_if(true, object(file()), offset, length).err().expect("a scan range of a Parquet file");
        assert_eq!(refused.to_string(), "parquet format does not support offsets", "offset {offset}, length {length}");
    }
}

#[test]
fn a_parquet_file_is_read_record_by_record_and_a_file_that_is_not_one_is_refused() {
    let mut reader = open_parquet_if(true, object(file()), 0, -1).unwrap();
    let mut seen = Vec::new();
    for _ in 0..2 {
        let mut line = Vec::new();
        reader.read_into().unwrap().write_json(&mut line);
        seen.push(String::from_utf8(line).unwrap());
    }
    assert_eq!(seen, vec!["{\"id\":1,\"name\":\"alice\"}\n", "{\"id\":2,\"name\":\"bob\"}\n"]);
    assert!(s3lite_errkit::is_stream_end(&reader.read_into().err().expect("no third row")));
    reader.close().unwrap();

    let junk = open_parquet_if(true, object(b"not a parquet file".to_vec()), 0, -1).err().expect("not parquet");
    assert!(junk.to_string().contains("Error parsing Parquet file"), "{junk:#}");
}

#[test]
fn the_statistics_of_an_input_that_does_not_count_its_bytes_are_unknown() {
    assert_eq!(stats_of(&None), (-1, -1));
}

#[test]
fn a_request_for_a_parquet_input_opens_the_file_when_the_server_has_the_format_on_and_is_refused_when_it_has_not() {
    let xml = concat!(
        "<SelectObjectContentRequest><Expression>select * from s3object</Expression><ExpressionType>SQL</ExpressionType>",
        "<InputSerialization><Parquet/></InputSerialization>",
        "<OutputSerialization><CSV/></OutputSerialization></SelectObjectContentRequest>",
    );
    let request = crate::internal::s3select::new_s3_select(&mut xml.as_bytes()).unwrap();
    assert!(request.open_with(object(file()), true).is_ok());
    let refused = request.open_with(object(file()), false).err().expect("the format is off");
    assert_eq!(refused.to_string(), "parquet format parsing not enabled on server");
}
