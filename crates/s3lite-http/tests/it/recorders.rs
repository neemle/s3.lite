//! `RequestRecorder` / `ResponseStats`: what the trace and audit code reads sizes, status and (optionally) bodies from.
//! The wrapper that feeds `ResponseStats` from a `net/http` shim writer lives with the legacy bridge in `s3lite-services`
//! (tests/legacy_http/recorders.rs).
use s3lite_http::internal::http as xhttp;
use std::io::{Cursor, Read};

fn request_recorder(data: &[u8]) -> xhttp::RequestRecorder {
    xhttp::NewRequestRecorder(Box::new(Cursor::new(data.to_vec())))
}

#[test]
fn request_recorder_counts_every_byte_read_and_passes_them_through() {
    let mut rr = request_recorder(b"0123456789");
    let mut buf = [0u8; 4];
    assert_eq!(rr.read(&mut buf).unwrap(), 4);
    assert_eq!(&buf, b"0123");
    assert_eq!(rr.Size(), 4);
    let mut rest = Vec::new();
    rr.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"456789");
    assert_eq!(rr.Size(), 10);
    assert_eq!(rr.Stats().Size(), 10, "the shared stats see the same count");
}

#[test]
fn request_body_is_a_placeholder_unless_logging_was_switched_on() {
    let mut rr = request_recorder(b"secret payload");
    rr.Stats().SetLogBody(false);
    let mut sink = Vec::new();
    rr.read_to_end(&mut sink).unwrap();
    assert_eq!(rr.Data(), xhttp::blobBody.to_vec());
    assert_eq!(sink, b"secret payload", "recording never alters the stream");
}

#[test]
fn request_body_is_kept_when_logging_is_on_and_only_from_that_point() {
    let mut rr = request_recorder(b"abcdef");
    let mut buf = [0u8; 2];
    rr.read_exact(&mut buf).unwrap();
    rr.Stats().SetLogBody(true);
    let mut rest = Vec::new();
    rr.read_to_end(&mut rest).unwrap();
    assert_eq!(rr.Data(), b"cdef".to_vec());
    assert_eq!(rr.Size(), 6);
}

#[test]
fn request_recorder_close_is_a_no_op() {
    let mut rr = request_recorder(b"x");
    rr.Close().unwrap();
    let mut b = [0u8; 1];
    assert_eq!(rr.read(&mut b).unwrap(), 1, "the wrapped reader is not closed");
}

/// The statistics of a response whose writer reported `code`, the `(name, value)` header fields and `chunks` of body.
fn stats_of(code: u16, fields: &[(&str, &str)], chunks: &[&[u8]]) -> xhttp::ResponseStats {
    let st = xhttp::ResponseStats::new();
    st.note_header(code, fields.iter().map(|(k, v)| (*k, v.to_string())));
    for c in chunks {
        st.note_write(c, c.len());
    }
    st
}

#[test]
fn stats_record_the_status_once_and_count_the_bytes() {
    let st = xhttp::ResponseStats::new();
    assert_eq!((st.StatusCode(), st.headers_logged()), (200, false));
    st.note_header(404, [("X-A", "b".to_string())]);
    st.note_header(500, [("X-B", "c".to_string())]);
    st.note_write(b"hello", 5);
    st.note_write(b" world", 6);
    assert_eq!((st.StatusCode(), st.headers_logged(), st.Size()), (404, true, 11));
}

#[test]
fn header_size_counts_the_status_line_and_every_header_line() {
    let st = stats_of(200, &[("X-A", "b")], &[]);
    // "200 OK\n" + "X-A: b\n"
    assert_eq!(st.HeaderSize(), "200 OK\n".len() + "X-A: b\n".len());
}

#[test]
fn bodies_are_hidden_unless_the_flags_ask_for_them() {
    let st = stats_of(200, &[], &[b"ok body"]);
    assert_eq!(st.Body(&http::HeaderMap::new()), xhttp::blobBody.to_vec());
}

#[test]
fn error_bodies_are_kept_on_request_but_success_bodies_are_not() {
    let ok = xhttp::ResponseStats::new();
    ok.SetLogErrBody(true);
    ok.note_header(200, []);
    ok.note_write(b"fine", 4);
    assert_eq!(ok.Body(&http::HeaderMap::new()), xhttp::blobBody.to_vec());

    let bad = xhttp::ResponseStats::new();
    bad.SetLogErrBody(true);
    bad.note_header(503, []);
    bad.note_write(b"<Error/>", 8);
    assert_eq!(bad.Body(&http::HeaderMap::new()), b"<Error/>".to_vec());
}

#[test]
fn log_all_body_keeps_every_response_body() {
    let st = xhttp::ResponseStats::new();
    st.SetLogAllBody(true);
    st.note_header(200, []);
    st.note_write(b"all of it", 9);
    assert_eq!(st.Body(&http::HeaderMap::new()), b"all of it".to_vec());
}

fn gzip_header() -> http::HeaderMap {
    let mut h = http::HeaderMap::new();
    h.insert(http::header::CONTENT_ENCODING, "gzip".parse().unwrap());
    h
}

#[test]
fn a_gzip_body_is_logged_decompressed() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(b"plain text of the answer").unwrap();
    let packed = gz.finish().unwrap();
    let st = xhttp::ResponseStats::new();
    st.SetLogAllBody(true);
    st.note_header(200, []);
    st.note_write(&packed, packed.len());
    assert_eq!(st.Body(&gzip_header()), b"plain text of the answer".to_vec());
}

#[test]
fn a_large_gzip_body_is_replaced_by_a_marker() {
    let st = xhttp::ResponseStats::new();
    st.SetLogAllBody(true);
    st.note_header(200, []);
    let big = vec![7u8; (1 << 20) + 1];
    st.note_write(&big, big.len());
    assert_eq!(st.Body(&gzip_header()), xhttp::gzippedBody.to_vec());
}

#[test]
fn recording_stops_for_responses_above_ten_mebibytes() {
    let st = xhttp::ResponseStats::new();
    st.SetLogAllBody(true);
    st.note_header(200, []);
    let chunk = vec![1u8; 4 << 20];
    for _ in 0..3 {
        st.note_write(&chunk, chunk.len());
    }
    assert_eq!(st.Body(&http::HeaderMap::new()), xhttp::blobBody.to_vec(), "past the limit the body log is dropped");
    assert_eq!(st.Size(), 12 << 20);
}

#[test]
fn ttfb_is_zero_before_the_first_write_and_set_after() {
    let st = xhttp::ResponseStats::new();
    assert_eq!(st.TTFB(), std::time::Duration::ZERO);
    st.note_header(200, []);
    st.note_write(b"x", 1);
    assert!(st.TTFB() < std::time::Duration::from_secs(5));
}

#[test]
fn a_reply_built_as_a_value_reports_its_numbers() {
    let st = xhttp::ResponseStats::recorded(s3lite_time::Timestamp::now(), 206, std::time::Duration::from_millis(3), 40, 99);
    assert_eq!((st.StatusCode(), st.HeaderSize(), st.Size()), (206, 40, 99));
    assert_eq!(st.TTFB(), std::time::Duration::from_millis(3));
}
