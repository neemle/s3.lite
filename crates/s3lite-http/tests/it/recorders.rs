//! `RequestRecorder` / `ResponseRecorder`: the pass-through wrappers the trace and audit code reads sizes, status
//! and (optionally) bodies from.
use s3lite_gostd::vendor::net_http as nh;
use s3lite_gostd::vendor::net_http::ResponseWriter as _;
use s3lite_http::internal::http as xhttp;
use std::io::{Cursor, Read};
use std::sync::Arc;

/// What a [`FakeWriter`] was asked to do (shared, because the recorder owns the writer).
#[derive(Default)]
pub struct Seen {
    pub status: Option<i32>,
    pub body: Vec<u8>,
    pub flushes: usize,
}

pub struct FakeWriter {
    header: nh::Header,
    seen: Arc<parking_lot::Mutex<Seen>>,
}

pub fn fake_writer() -> (Box<dyn nh::ResponseWriter>, Arc<parking_lot::Mutex<Seen>>) {
    let seen = Arc::new(parking_lot::Mutex::new(Seen::default()));
    (Box::new(FakeWriter { header: nh::Header::new(), seen: seen.clone() }), seen)
}

impl nh::ResponseWriter for FakeWriter {
    fn Header(&mut self) -> &mut nh::Header {
        &mut self.header
    }
    fn Write(&mut self, b: &[u8]) -> anyhow::Result<usize> {
        self.seen.lock().body.extend_from_slice(b);
        Ok(b.len())
    }
    fn WriteHeader(&mut self, code: i32) {
        self.seen.lock().status = Some(code);
    }
    fn as_flusher(&mut self) -> Option<&mut dyn nh::Flusher> {
        Some(self)
    }
}

impl nh::Flusher for FakeWriter {
    fn Flush(&mut self) {
        self.seen.lock().flushes += 1;
    }
}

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

#[test]
fn response_recorder_forwards_status_and_body_and_counts_bytes() {
    let (w, seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Header().Set("X-Test", "1");
    rr.WriteHeader(201);
    assert_eq!(rr.Write(b"hello").unwrap(), 5);
    assert_eq!(rr.Write(b" world").unwrap(), 6);
    assert_eq!(rr.StatusCode(), 201);
    assert_eq!(rr.Size(), 11);
    let s = seen.lock();
    assert_eq!(s.status, Some(201));
    assert_eq!(s.body, b"hello world");
}

#[test]
fn a_write_without_write_header_sends_200_first() {
    let (w, seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Write(b"x").unwrap();
    assert_eq!(rr.StatusCode(), 200);
    assert_eq!(seen.lock().status, Some(200));
}

#[test]
fn the_status_is_recorded_once_the_second_write_header_is_ignored() {
    let (w, seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.WriteHeader(404);
    rr.WriteHeader(500);
    assert_eq!(rr.StatusCode(), 404);
    assert_eq!(seen.lock().status, Some(404));
}

#[test]
fn header_size_counts_the_status_line_and_every_header_line() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Header().Set("X-A", "b");
    rr.WriteHeader(200);
    // "200 OK\n" + "X-A: b\n"
    assert_eq!(rr.HeaderSize(), "200 OK\n".len() + "X-A: b\n".len());
}

#[test]
fn bodies_are_hidden_unless_the_flags_ask_for_them() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.WriteHeader(200);
    rr.Write(b"ok body").unwrap();
    assert_eq!(rr.Body(), xhttp::blobBody.to_vec());
}

#[test]
fn error_bodies_are_kept_on_request_but_success_bodies_are_not() {
    let (w, _seen) = fake_writer();
    let mut ok = xhttp::NewResponseRecorder(w);
    ok.SetLogErrBody(true);
    ok.WriteHeader(200);
    ok.Write(b"fine").unwrap();
    assert_eq!(ok.Body(), xhttp::blobBody.to_vec());

    let (w, _seen) = fake_writer();
    let mut bad = xhttp::NewResponseRecorder(w);
    bad.SetLogErrBody(true);
    bad.WriteHeader(503);
    bad.Write(b"<Error/>").unwrap();
    assert_eq!(bad.Body(), b"<Error/>".to_vec());
}

#[test]
fn log_all_body_keeps_every_response_body() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.SetLogAllBody(true);
    rr.WriteHeader(200);
    rr.Write(b"all of it").unwrap();
    assert_eq!(rr.Body(), b"all of it".to_vec());
}

#[test]
fn a_gzip_body_is_logged_decompressed() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(b"plain text of the answer").unwrap();
    let packed = gz.finish().unwrap();
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Header().Set("Content-Encoding", "gzip");
    rr.SetLogAllBody(true);
    rr.WriteHeader(200);
    rr.Write(&packed).unwrap();
    assert_eq!(rr.Body(), b"plain text of the answer".to_vec());
}

#[test]
fn a_large_gzip_body_is_replaced_by_a_marker() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Header().Set("Content-Encoding", "gzip");
    rr.SetLogAllBody(true);
    rr.WriteHeader(200);
    rr.Write(&vec![7u8; (1 << 20) + 1]).unwrap();
    assert_eq!(rr.Body(), xhttp::gzippedBody.to_vec());
}

#[test]
fn recording_stops_for_responses_above_ten_mebibytes() {
    let (w, seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.SetLogAllBody(true);
    rr.WriteHeader(200);
    let chunk = vec![1u8; 4 << 20];
    for _ in 0..3 {
        rr.Write(&chunk).unwrap();
    }
    assert_eq!(rr.Body(), xhttp::blobBody.to_vec(), "past the limit the body log is dropped");
    assert_eq!(rr.Size(), 12 << 20);
    assert_eq!(seen.lock().body.len(), 12 << 20, "the client still gets everything");
}

#[test]
fn flush_reaches_a_flushing_writer() {
    let (w, seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    rr.Flush();
    rr.Flush();
    assert_eq!(seen.lock().flushes, 2);
}

#[test]
fn ttfb_is_zero_before_the_first_write_and_set_after() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    assert_eq!(rr.TTFB(), std::time::Duration::ZERO);
    rr.WriteHeader(200);
    rr.Write(b"x").unwrap();
    assert!(rr.TTFB() < std::time::Duration::from_secs(5));
}

#[test]
fn hijack_on_a_writer_without_the_capability_is_an_error() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    let e = rr.Hijack().err().expect("hijack must fail");
    assert!(e.to_string().contains("does not support hijacking"), "{e}");
}

#[test]
fn read_from_is_not_implemented_so_io_copy_falls_back_to_write() {
    let (w, _seen) = fake_writer();
    let mut rr = xhttp::NewResponseRecorder(w);
    let e = rr.ReadFrom(&mut Cursor::new(b"abc".to_vec())).unwrap_err();
    assert!(e.to_string().contains("not implemented"), "{e}");
}
