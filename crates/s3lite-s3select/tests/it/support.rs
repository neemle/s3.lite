//! Shared harness: drives `NewS3Select` -> `Open` -> `Evaluate` over an in-memory object and decodes the AWS
//! event-stream the engine writes.
use parking_lot::Mutex;
use s3lite_gostd::vendor::net_http::{Header, ResponseWriter};
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_s3select::internal::s3select::{AsSelectError, NewObjectReadSeekCloser, NewS3Select};
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

pub const CSV_OBJECT: &str = "id,name,score\n1,alice,10\n2,bob,20\n3,carol,30\n";

/// What one request produced: the concatenated `Records` payloads, the `Stats` payload, an in-stream error
/// (`code`, `message`) and every message name in arrival order.
#[derive(Debug, Default, Clone)]
pub struct Outcome {
    pub records: String,
    pub stats: Option<String>,
    pub stream_error: Option<(String, String)>,
    pub request_error: Option<(String, String)>,
    pub messages: Vec<String>,
}

struct Mem(Cursor<Vec<u8>>);

impl Read for Mem {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(p)
    }
}

impl IoCloser for Mem {
    fn Close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

struct Collect {
    hdr: Header,
    out: Arc<Mutex<Vec<u8>>>,
}

impl ResponseWriter for Collect {
    fn Header(&mut self) -> &mut Header {
        &mut self.hdr
    }

    fn Write(&mut self, b: &[u8]) -> anyhow::Result<usize> {
        self.out.lock().extend_from_slice(b);
        Ok(b.len())
    }

    fn WriteHeader(&mut self, _statusCode: i32) {}
}

/// Builds a `SelectObjectContentRequest` body.
pub fn request(expr: &str, input: &str, output: &str) -> String {
    format!(
        "<SelectObjectContentRequest><Expression>{expr}</Expression><ExpressionType>SQL</ExpressionType>\
         <InputSerialization>{input}</InputSerialization><OutputSerialization>{output}</OutputSerialization>\
         </SelectObjectContentRequest>"
    )
}

pub const CSV_IN: &str = "<CSV><FileHeaderInfo>USE</FileHeaderInfo></CSV>";
pub const CSV_OUT: &str = "<CSV/>";
pub const JSON_OUT: &str = "<JSON/>";

/// Splits an event stream into messages: (headers, payload). Panics on a framing error (the tests want to know).
pub fn frames(b: &[u8]) -> Vec<(HashMap<String, String>, Vec<u8>)> {
    let (mut out, mut i) = (Vec::new(), 0usize);
    while i + 12 <= b.len() {
        let total = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
        let hl = u32::from_be_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        out.push((headers(&b[i + 12..i + 12 + hl]), b[i + 12 + hl..i + total - 4].to_vec()));
        i += total;
    }
    assert_eq!(i, b.len(), "the stream ends on a message boundary");
    out
}

fn headers(hb: &[u8]) -> HashMap<String, String> {
    let (mut hd, mut j) = (HashMap::new(), 0usize);
    while j < hb.len() {
        let n = hb[j] as usize;
        let k = String::from_utf8_lossy(&hb[j + 1..j + 1 + n]).to_string();
        j += 1 + n;
        assert_eq!(hb[j], 7, "string header value type");
        let l = u16::from_be_bytes([hb[j + 1], hb[j + 2]]) as usize;
        hd.insert(k, String::from_utf8_lossy(&hb[j + 3..j + 3 + l]).to_string());
        j += 3 + l;
    }
    hd
}

fn summarize(stream: &[u8]) -> Outcome {
    let mut o = Outcome::default();
    for (hd, payload) in frames(stream) {
        let kind = hd.get(":event-type").or(hd.get(":error-code")).cloned().unwrap_or_default();
        o.messages.push(kind.clone());
        match kind.as_str() {
            "Records" => o.records.push_str(&String::from_utf8_lossy(&payload)),
            "Stats" => o.stats = Some(String::from_utf8_lossy(&payload).to_string()),
            _ if hd.get(":message-type").map(String::as_str) == Some("error") => {
                let msg = hd.get(":error-message").cloned().unwrap_or_default();
                o.stream_error = Some((kind, msg));
            }
            _ => {}
        }
    }
    o
}

fn object_reader(object: Vec<u8>) -> NewReader {
    let size = object.len() as i64;
    NewObjectReadSeekCloser(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(Mem(Cursor::new(object[off as usize..].to_vec())));
            Ok(rc)
        }),
        size,
    )
}

type NewReader = s3lite_s3select::internal::s3select::ObjectReadSeekCloser;

/// Runs one request over `object`. A rejected request (decode, validation or `Open`) is `request_error`.
pub async fn run(object: &[u8], req: &str) -> Outcome {
    let mut sel = match NewS3Select(&mut Cursor::new(req.as_bytes().to_vec())) {
        Ok(s) => s,
        Err(e) => return rejected(&e),
    };
    if let Err(e) = sel.Open(Box::new(object_reader(object.to_vec()))) {
        return rejected(&e);
    }
    let out = Arc::new(Mutex::new(Vec::new()));
    let collect = Collect { hdr: Header::new(), out: out.clone() };
    let w: Arc<Mutex<Box<dyn ResponseWriter>>> = Arc::new(Mutex::new(Box::new(collect)));
    let r = sel.Evaluate(w).await;
    let _ = sel.Close();
    assert!(r.is_ok(), "Evaluate reports errors in the stream, not as Err: {:?}", r.err());
    let bytes = out.lock().clone();
    summarize(&bytes)
}

fn rejected(e: &anyhow::Error) -> Outcome {
    let (code, msg) = match AsSelectError(e) {
        Some((code, msg, _)) => (code, msg),
        None => ("?".to_string(), e.to_string()),
    };
    Outcome { request_error: Some((code, msg)), ..Outcome::default() }
}
