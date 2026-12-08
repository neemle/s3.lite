//! Shared harness: drives `NewS3Select` -> `Open` -> `Evaluate` over an in-memory object and decodes the AWS
//! event-stream the engine writes.
use parking_lot::Mutex;
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_s3select::internal::s3select::{as_select_error, new_object_read_seek_closer, RuntimeFault, new_s3_select, SelectRequest};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

/// What one request produced: the concatenated `Records` payloads, the `Stats` payload, an in-stream error
/// (`code`, `message`) and every message name in arrival order.
#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub records: String,
    pub stats: Option<String>,
    pub stream_error: Option<(String, String)>,
    pub request_error: Option<(String, String)>,
    /// the evaluation stopped with the panic of the reference server (no more messages follow)
    pub runtime_fault: Option<String>,
    pub messages: Vec<String>,
}

struct Mem(Cursor<Vec<u8>>);

impl Read for Mem {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(bytes)
    }
}

impl IoCloser for Mem {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

struct Collect {
    out: Arc<Mutex<Vec<u8>>>,
}

impl std::io::Write for Collect {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.out.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Builds a `SelectObjectContentRequest` body.
pub fn request(expr: &str, input: &str, output: &str) -> String {
    format!(
        "<SelectObjectContentRequest><Expression>{expr}</Expression><ExpressionType>SQL</ExpressionType>\
         <InputSerialization>{input}</InputSerialization><OutputSerialization>{output}</OutputSerialization>\
         </SelectObjectContentRequest>"
    )
}

pub const CSV_OUT: &str = "<CSV/>";

/// Splits an event stream into messages: (headers, payload). Panics on a framing error (the tests want to know).
pub fn frames(bytes: &[u8]) -> Vec<(HashMap<String, String>, Vec<u8>)> {
    let (mut out, mut i) = (Vec::new(), 0usize);
    while i + 12 <= bytes.len() {
        let total = u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
        let hl = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        out.push((headers(&bytes[i + 12..i + 12 + hl]), bytes[i + 12 + hl..i + total - 4].to_vec()));
        i += total;
    }
    assert_eq!(i, bytes.len(), "the stream ends on a message boundary");
    out
}

fn headers(hb: &[u8]) -> HashMap<String, String> {
    let (mut hd, mut j) = (HashMap::new(), 0usize);
    while j < hb.len() {
        let n = hb[j] as usize;
        let k = String::from_utf8_lossy(&hb[j + 1..j + 1 + n]).to_string();
        j += 1 + n;
        assert_eq!(hb[j], 7, "string header value type");
        let value = u16::from_be_bytes([hb[j + 1], hb[j + 2]]) as usize;
        hd.insert(k, String::from_utf8_lossy(&hb[j + 3..j + 3 + value]).to_string());
        j += 3 + value;
    }
    hd
}

fn summarize(stream: &[u8]) -> Outcome {
    let mut outcome = Outcome::default();
    for (hd, payload) in frames(stream) {
        let kind = hd.get(":event-type").or(hd.get(":error-code")).cloned().unwrap_or_default();
        outcome.messages.push(kind.clone());
        match kind.as_str() {
            "Records" => outcome.records.push_str(&String::from_utf8_lossy(&payload)),
            "Stats" => outcome.stats = Some(String::from_utf8_lossy(&payload).to_string()),
            _ if hd.get(":message-type").map(String::as_str) == Some("error") => {
                let message = hd.get(":error-message").cloned().unwrap_or_default();
                outcome.stream_error = Some((kind, message));
            }
            _ => {}
        }
    }
    outcome
}

fn object_reader(object: Vec<u8>) -> NewReader {
    let size = object.len() as i64;
    new_object_read_seek_closer(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(Mem(Cursor::new(object[off as usize..].to_vec())));
            Ok(rc)
        }),
        size,
    )
}

type NewReader = s3lite_s3select::internal::s3select::ObjectReadSeekCloser;

/// Runs one request over `object`. A rejected request (decode, validation or `Open`) is `request_error`.
pub async fn run(object: &[u8], request: &str) -> Outcome {
    match new_s3_select(&mut Cursor::new(request.as_bytes().to_vec())) {
        Ok(parsed) => run_parsed(object, &parsed).await,
        Err(error) => rejected(&error),
    }
}

/// Runs a parsed request over `object`.
pub async fn run_parsed(object: &[u8], request: &SelectRequest) -> Outcome {
    let mut sel = match request.open(Box::new(object_reader(object.to_vec()))) {
        Ok(sel) => sel,
        Err(error) => return rejected(&error),
    };
    let out = Arc::new(Mutex::new(Vec::new()));
    let w: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(Box::new(Collect { out: out.clone() })));
    let result = sel.evaluate(w).await;
    let _ = sel.close();
    let panic = result.err().map(|error| {
        assert!(s3lite_errkit::find::<_, RuntimeFault>(&error).is_some(), "Evaluate reports errors in the stream, not as Err: {error}");
        error.to_string()
    });
    let bytes = out.lock().clone();
    Outcome { runtime_fault: panic, ..summarize(&bytes) }
}

fn rejected(error: &anyhow::Error) -> Outcome {
    let (code, message) = match as_select_error(error) {
        Some((code, message, _)) => (code, message),
        None => ("?".to_string(), error.to_string()),
    };
    Outcome { request_error: Some((code, message)), ..Outcome::default() }
}

/// Opens a request over `object` (the request must be accepted).
pub fn open(object: &[u8], request: &str) -> s3lite_s3select::internal::s3select::S3Select {
    let parsed = new_s3_select(&mut Cursor::new(request.as_bytes().to_vec())).expect("the request is accepted");
    parsed.open(Box::new(object_reader(object.to_vec()))).expect("the object is opened")
}

/// Runs a request over `object`, the stream going to `sink`: whether the evaluation ended without a panic of the reference
/// server.
pub async fn run_into(object: &[u8], request: &str, sink: Box<dyn std::io::Write + Send>) -> bool {
    let mut sel = open(object, request);
    let w: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(sink));
    let result = sel.evaluate(w).await;
    let _ = sel.close();
    result.is_ok()
}

struct FailAfter {
    inner: Cursor<Vec<u8>>,
    limit: usize,
}

impl Read for FailAfter {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let position = self.inner.position() as usize;
        if position >= self.limit {
            return Err(std::io::Error::other("the object could not be read"));
        }
        let take = buffer.len().min(self.limit - position);
        self.inner.read(&mut buffer[..take])
    }
}

impl IoCloser for FailAfter {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Runs a request over an object that cannot be read after its first `fail_after` bytes.
pub async fn run_failing(object: &[u8], fail_after: usize, request: &str) -> Outcome {
    let parsed = new_s3_select(&mut Cursor::new(request.as_bytes().to_vec())).expect("the request is accepted");
    let data = object.to_vec();
    let size = data.len() as i64;
    let reader = new_object_read_seek_closer(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(FailAfter { inner: Cursor::new(data[off as usize..].to_vec()), limit: fail_after });
            Ok(rc)
        }),
        size,
    );
    let mut sel = match parsed.open(Box::new(reader)) {
        Ok(sel) => sel,
        Err(error) => return rejected(&error),
    };
    let out = Arc::new(Mutex::new(Vec::new()));
    let w: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(Box::new(Collect { out: out.clone() })));
    let _ = sel.evaluate(w).await;
    let _ = sel.close();
    let bytes = out.lock().clone();
    summarize(&bytes)
}

/// An object whose reads wait once, when they reach `at`.
struct Delayed {
    inner: Cursor<Vec<u8>>,
    at: usize,
    delay: Option<std::time::Duration>,
}

impl Read for Delayed {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.inner.position() as usize >= self.at
            && let Some(delay) = self.delay.take()
        {
            std::thread::sleep(delay);
        }
        self.inner.read(buffer)
    }
}

impl IoCloser for Delayed {
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Runs a request over an object whose reading waits `delay` once it reached the byte `at`, the stream going to `sink`:
/// whether the evaluation ended without a panic of the reference server.
pub async fn run_delayed_into(object: &[u8], at: usize, delay: std::time::Duration, request: &str, sink: Box<dyn std::io::Write + Send>) -> bool {
    let parsed = new_s3_select(&mut Cursor::new(request.as_bytes().to_vec())).expect("the request is accepted");
    let data = object.to_vec();
    let size = data.len() as i64;
    let reader = new_object_read_seek_closer(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(Delayed { inner: Cursor::new(data[off as usize..].to_vec()), at, delay: Some(delay) });
            Ok(rc)
        }),
        size,
    );
    let mut sel = parsed.open(Box::new(reader)).expect("the object is opened");
    let w: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(sink));
    let result = sel.evaluate(w).await;
    let _ = sel.close();
    result.is_ok()
}
