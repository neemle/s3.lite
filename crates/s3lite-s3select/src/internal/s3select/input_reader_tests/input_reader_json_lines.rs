use super::*;

pub(in super::super) struct ObjectReadFailure;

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
