//! `RequestRecorder` / `ResponseStats`: what the trace and audit code reads sizes, status and (optionally) bodies from.
use s3lite_http::internal::http as xhttp;
use std::io::{Cursor, Read};

fn request_recorder(data: &[u8]) -> xhttp::RequestRecorder {
    xhttp::new_request_recorder(Box::new(Cursor::new(data.to_vec())))
}

#[test]
fn request_recorder_counts_every_byte_read_and_passes_them_through() {
    let mut rr = request_recorder(b"0123456789");
    let mut buffer = [0u8; 4];
    assert_eq!(rr.read(&mut buffer).unwrap(), 4);
    assert_eq!(&buffer, b"0123");
    assert_eq!(rr.size(), 4);
    let mut rest = Vec::new();
    rr.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"456789");
    assert_eq!(rr.size(), 10);
    assert_eq!(rr.stats().size(), 10, "the shared stats see the same count");
}

#[test]
fn request_body_is_a_placeholder_unless_logging_was_switched_on() {
    let mut rr = request_recorder(b"secret payload");
    rr.stats().set_log_body(false);
    let mut sink = Vec::new();
    rr.read_to_end(&mut sink).unwrap();
    assert_eq!(rr.data(), xhttp::BLOB_BODY.to_vec());
    assert_eq!(sink, b"secret payload", "recording never alters the stream");
}

#[test]
fn request_body_is_kept_when_logging_is_on_and_only_from_that_point() {
    let mut rr = request_recorder(b"abcdef");
    let mut buffer = [0u8; 2];
    rr.read_exact(&mut buffer).unwrap();
    rr.stats().set_log_body(true);
    let mut rest = Vec::new();
    rr.read_to_end(&mut rest).unwrap();
    assert_eq!(rr.data(), b"cdef".to_vec());
    assert_eq!(rr.size(), 6);
}

#[test]
fn request_recorder_close_is_a_no_op() {
    let mut rr = request_recorder(b"x");
    rr.close().unwrap();
    let mut buf = [0u8; 1];
    assert_eq!(rr.read(&mut buf).unwrap(), 1, "the wrapped reader is not closed");
}

/// The statistics of a response whose writer reported `code`, the `(name, value)` header fields and `chunks` of body.
fn stats_of(code: u16, fields: &[(&str, &str)], chunks: &[&[u8]]) -> xhttp::ResponseStats {
    let state = xhttp::ResponseStats::new();
    state.note_header(code, fields.iter().map(|(k, note_header)| (*k, note_header.to_string())));
    for chunk in chunks {
        state.note_write(chunk, chunk.len());
    }
    state
}

#[test]
fn stats_record_the_status_once_and_count_the_bytes() {
    let state = xhttp::ResponseStats::new();
    assert_eq!((state.status_code(), state.headers_logged()), (200, false));
    state.note_header(404, [("X-A", "b".to_string())]);
    state.note_header(500, [("X-B", "c".to_string())]);
    state.note_write(b"hello", 5);
    state.note_write(b" world", 6);
    assert_eq!((state.status_code(), state.headers_logged(), state.size()), (404, true, 11));
}

#[test]
fn header_size_counts_the_status_line_and_every_header_line() {
    let state = stats_of(200, &[("X-A", "b")], &[]);
    // "200 OK\n" + "X-A: b\n"
    assert_eq!(state.header_size(), "200 OK\n".len() + "X-A: b\n".len());
}

#[test]
fn bodies_are_hidden_unless_the_flags_ask_for_them() {
    let state = stats_of(200, &[], &[b"ok body"]);
    assert_eq!(state.body(&http::HeaderMap::new()), xhttp::BLOB_BODY.to_vec());
}

#[test]
fn error_bodies_are_kept_on_request_but_success_bodies_are_not() {
    let ok = xhttp::ResponseStats::new();
    ok.set_log_err_body(true);
    ok.note_header(200, []);
    ok.note_write(b"fine", 4);
    assert_eq!(ok.body(&http::HeaderMap::new()), xhttp::BLOB_BODY.to_vec());

    let bad = xhttp::ResponseStats::new();
    bad.set_log_err_body(true);
    bad.note_header(503, []);
    bad.note_write(b"<Error/>", 8);
    assert_eq!(bad.body(&http::HeaderMap::new()), b"<Error/>".to_vec());
}

#[test]
fn log_all_body_keeps_every_response_body() {
    let state = xhttp::ResponseStats::new();
    state.set_log_all_body(true);
    state.note_header(200, []);
    state.note_write(b"all of it", 9);
    assert_eq!(state.body(&http::HeaderMap::new()), b"all of it".to_vec());
}

fn gzip_header() -> http::HeaderMap {
    let mut dir = http::HeaderMap::new();
    dir.insert(http::header::CONTENT_ENCODING, "gzip".parse().unwrap());
    dir
}

#[test]
fn a_gzip_body_is_logged_decompressed() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(b"plain text of the answer").unwrap();
    let packed = gz.finish().unwrap();
    let state = xhttp::ResponseStats::new();
    state.set_log_all_body(true);
    state.note_header(200, []);
    state.note_write(&packed, packed.len());
    assert_eq!(state.body(&gzip_header()), b"plain text of the answer".to_vec());
}

#[test]
fn a_large_gzip_body_is_replaced_by_a_marker() {
    let state = xhttp::ResponseStats::new();
    state.set_log_all_body(true);
    state.note_header(200, []);
    let big = vec![7u8; (1 << 20) + 1];
    state.note_write(&big, big.len());
    assert_eq!(state.body(&gzip_header()), xhttp::GZIPPED_BODY.to_vec());
}

#[test]
fn recording_stops_for_responses_above_ten_mebibytes() {
    let state = xhttp::ResponseStats::new();
    state.set_log_all_body(true);
    state.note_header(200, []);
    let chunk = vec![1u8; 4 << 20];
    for _ in 0..3 {
        state.note_write(&chunk, chunk.len());
    }
    assert_eq!(state.body(&http::HeaderMap::new()), xhttp::BLOB_BODY.to_vec(), "past the limit the body log is dropped");
    assert_eq!(state.size(), 12 << 20);
}

#[test]
fn ttfb_is_zero_before_the_first_write_and_set_after() {
    let state = xhttp::ResponseStats::new();
    assert_eq!(state.ttfb(), std::time::Duration::ZERO);
    state.note_header(200, []);
    state.note_write(b"x", 1);
    assert!(state.ttfb() < std::time::Duration::from_secs(5));
}

#[test]
fn a_reply_built_as_a_value_reports_its_numbers() {
    let state = xhttp::ResponseStats::recorded(s3lite_time::Timestamp::now(), 206, std::time::Duration::from_millis(3), 40, 99);
    assert_eq!((state.status_code(), state.header_size(), state.size()), (206, 40, 99));
    assert_eq!(state.ttfb(), std::time::Duration::from_millis(3));
}
