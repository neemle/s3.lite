//! S3 Select end to end against what the real Go server answered (DOS-83). tests/fixtures/reference_s3select_e2e/cases.json is made by
//! the differential probe (SelectObjectContent requests of every shape against the Go oracle: request validation, compressed
//! garbage of every codec, CSV / JSON options, nested JSON to CSV, HTML escaping, repeated request elements, scan ranges, ...):
//! the object, the request body and the decoded event stream (or the error response) Go produced. Each request runs through
//! `NewS3Select` + `Open` + `Evaluate` here, the way the handler runs it, and the answer has to be identical.
use base64::Engine;
use parking_lot::Mutex;
use serde_json::Value;
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_s3select::internal::s3select::{as_select_error, RuntimeFault, new_object_read_seek_closer, new_s3_select, S3Select, SelectRequest};
use std::io::{Cursor, Read};
use std::sync::Arc;

const FIXTURE: &str = include_str!("../fixtures/reference_s3select_e2e/cases.json");

// S3SELECT_E2E_FIXTURE=<path>: run another dump of the probe (scripts/gen_go_s3select_e2e.sh with E2E_FILTER=0 keeps the cases that
// are racy or not ported yet; the names of the differing cases are listed at the end of the failure message)
fn fixture() -> String {
    match std::env::var("S3SELECT_E2E_FIXTURE") {
        Ok(part) => std::fs::read_to_string(part).expect("fixture file"),
        Err(_) => FIXTURE.to_string(),
    }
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

// the XML escaping of an error response body (encoding/xml EscapeText)
fn xml_escape(text: &str) -> String {
    let mut test_text = String::new();
    for value in text.chars() {
        match value {
            '"' => test_text.push_str("&#34;"),
            '\'' => test_text.push_str("&#39;"),
            '&' => test_text.push_str("&amp;"),
            '<' => test_text.push_str("&lt;"),
            '>' => test_text.push_str("&gt;"),
            '\t' => test_text.push_str("&#x9;"),
            '\n' => test_text.push_str("&#xA;"),
            '\r' => test_text.push_str("&#xD;"),
            value => test_text.push(value),
        }
    }
    test_text
}

fn err_result(status: i32, code: &str, message: &str) -> Value {
    serde_json::json!([status.to_string(), code, xml_escape(message)])
}

// the event stream as the probe normalises it: Records payloads joined, Stats without white space, error events, the rest by name
#[derive(Default)]
struct EventStream {
    out: Vec<Value>,
    rec: Vec<u8>,
}

impl EventStream {
    fn flush(&mut self) {
        if !self.rec.is_empty() {
            self.out.push(serde_json::json!(["Records", String::from_utf8_lossy(&self.rec)]));
            self.rec.clear();
        }
    }

    fn push_message(&mut self, headers: &std::collections::HashMap<String, String>, payload: &[u8]) {
        let message_type = headers.get(":message-type").cloned().unwrap_or_default();
        let event_type = headers.get(":event-type").or(headers.get(":error-code")).cloned().unwrap_or_default();
        let name = format!("{message_type}/{event_type}");
        if name.ends_with("/Records") {
            self.rec.extend_from_slice(payload);
        } else if name.ends_with("/Cont") || name.ends_with("/Progress") {
            // keep-alives are timer driven and may arrive between two Records messages on a slow machine
        } else {
            self.flush();
            self.push_other(&name, headers, payload);
        }
    }

    fn push_other(&mut self, name: &str, headers: &std::collections::HashMap<String, String>, payload: &[u8]) {
        if name.ends_with("/Stats") {
            let chars: String = String::from_utf8_lossy(payload).chars().filter(|char| !char.is_whitespace()).collect();
            self.out.push(serde_json::json!(["Stats", chars]));
        } else if name.starts_with("error/") {
            self.out.push(serde_json::json!(["Error", headers.get(":error-code"), headers.get(":error-message")]));
        } else {
            self.out.push(serde_json::json!([name, String::from_utf8_lossy(payload)]));
        }
    }
}

// the string headers of one event message
fn event_headers(header_bytes: &[u8]) -> std::collections::HashMap<String, String> {
    let mut headers = std::collections::HashMap::<String, String>::new();
    let mut pos = 0;
    while pos < header_bytes.len() {
        let name_len = header_bytes[pos] as usize;
        let name = String::from_utf8_lossy(&header_bytes[pos + 1..pos + 1 + name_len]).to_string();
        pos += 1 + name_len;
        assert_eq!(header_bytes[pos], 7, "string header");
        let value = u16::from_be_bytes([header_bytes[pos + 1], header_bytes[pos + 2]]) as usize;
        headers.insert(name, String::from_utf8_lossy(&header_bytes[pos + 3..pos + 3 + value]).to_string());
        pos += 3 + value;
    }
    headers
}

fn events(bytes: &[u8]) -> Value {
    let mut stream = EventStream::default();
    let mut offset = 0usize;
    while offset + 12 <= bytes.len() {
        let total = u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        let header_len = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let header_bytes = &bytes[offset + 12..offset + 12 + header_len];
        let payload = &bytes[offset + 12 + header_len..offset + total - 4];
        stream.push_message(&event_headers(header_bytes), payload);
        offset += total;
    }
    stream.flush();
    Value::Array(stream.out)
}

fn internal_error_result(error: &anyhow::Error) -> Value {
    err_result(500, "InternalError", &format!("We encountered an internal error, please try again.: cause({error})"))
}

fn parse_error_result(error: &anyhow::Error) -> Value {
    match as_select_error(error) {
        Some((code, message, status)) => err_result(status, &code, &message),
        // toAPIError: an *xml.SyntaxError is MalformedXML, any other error InternalError with its text
        None if s3lite_errkit::find::<_, s3lite_xmlio::SyntaxError>(error).is_some() => err_result(
            400,
            "MalformedXML",
            &format!("The XML you provided was not well-formed or did not validate against our published schema. ({error})"),
        ),
        None => internal_error_result(error),
    }
}

fn open_error_result(error: &anyhow::Error) -> Value {
    match as_select_error(error) {
        Some((code, message, status)) => err_result(status, &code, &message),
        None => internal_error_result(error),
    }
}

fn open_select(parsed: SelectRequest, object: Vec<u8>) -> Result<S3Select, Value> {
    let size = object.len() as i64;
    let rsc = new_object_read_seek_closer(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(Mem(Cursor::new(object[off as usize..].to_vec())));
            Ok(rc)
        }),
        size,
    );
    parsed.open(Box::new(rsc)).map_err(|error| open_error_result(&error))
}

async fn evaluate_select(mut select: S3Select) -> Value {
    let out = Arc::new(Mutex::new(Vec::new()));
    let sink: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(Box::new(Collect { out: out.clone() })));
    let evaluate = select.evaluate(sink).await;
    let _ = select.close();
    if let Err(error) = evaluate {
        assert!(s3lite_errkit::find::<_, RuntimeFault>(&error).is_some());
        return err_result(500, "InternalError", "We encountered an internal error, please try again.");
    }
    let body = out.lock().clone();
    serde_json::json!(["200", events(&body)])
}

async fn run(object: Vec<u8>, request: &[u8]) -> Value {
    if request.is_empty() {
        // the handler refuses an empty body before it decodes anything
        return err_result(400, "EmptyRequestBody", "Request body cannot be empty.");
    }
    let parsed = match new_s3_select(&mut Cursor::new(request.to_vec())) {
        Ok(text) => text,
        Err(error) => return parse_error_result(&error),
    };
    match open_select(parsed, object) {
        Ok(select) => evaluate_select(select).await,
        Err(result) => result,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_requests_match_the_reference() {
    let fx: Value = serde_json::from_str(&fixture()).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD;
    let objects: std::collections::HashMap<String, Vec<u8>> =
        fx["objects"].as_object().unwrap().iter().map(|(k, object)| (k.clone(), b64.decode(object.as_str().unwrap()).unwrap())).collect();
    let cases = fx["cases"].as_array().unwrap();
    assert!(cases.len() > 900 || std::env::var("S3SELECT_E2E_FIXTURE").is_ok(), "{} cases", cases.len());
    let mut bad = Vec::new();
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let request = b64.decode(case["req"].as_str().unwrap()).unwrap();
        let got = run(objects[case["key"].as_str().unwrap()].clone(), &request).await;
        if got != case["go"] {
            bad.push(format!("{}\n   go  : {}\n   rust: {}", name, case["go"].to_string().chars().take(4000).collect::<String>(), got.to_string().chars().take(4000).collect::<String>()));
        }
    }
    if let Ok(test_var) = std::env::var("S3SELECT_E2E_DIFFS") {
        std::fs::write(test_var, bad.join("\n")).expect("diff file");
    }
    let names: Vec<&str> = bad.iter().map(|item| item.lines().next().unwrap_or("")).collect();
    assert!(bad.is_empty(), "{} of {} requests differ from Go ({}):\n{}", bad.len(), cases.len(), names.join(" "), bad.iter().take(25).map(|item| item.chars().take(700).collect::<String>()).collect::<Vec<_>>().join("\n"));
}
