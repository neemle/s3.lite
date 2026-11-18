//! S3 Select end to end against what the real Go server answered (DOS-83). tests/fixtures/go_s3select_e2e/cases.json is made by
//! the differential probe (SelectObjectContent requests of every shape against the Go oracle: request validation, compressed
//! garbage of every codec, CSV / JSON options, nested JSON to CSV, HTML escaping, repeated request elements, scan ranges, ...):
//! the object, the request body and the decoded event stream (or the error response) Go produced. Each request runs through
//! `NewS3Select` + `Open` + `Evaluate` here, the way the handler runs it, and the answer has to be identical.
use base64::Engine;
use parking_lot::Mutex;
use serde_json::Value;
use s3lite_kernel::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_s3select::internal::s3select::{as_select_error, GoPanic, new_object_read_seek_closer, new_s3_select};
use std::io::{Cursor, Read};
use std::sync::Arc;

const FIXTURE: &str = include_str!("../fixtures/go_s3select_e2e/cases.json");

// S3SELECT_E2E_FIXTURE=<path>: run another dump of the probe (scripts/gen_go_s3select_e2e.sh with E2E_FILTER=0 keeps the cases that
// are racy or not ported yet; the names of the differing cases are listed at the end of the failure message)
fn fixture() -> String {
    match std::env::var("S3SELECT_E2E_FIXTURE") {
        Ok(p) => std::fs::read_to_string(p).expect("fixture file"),
        Err(_) => FIXTURE.to_string(),
    }
}

struct Mem(Cursor<Vec<u8>>);

impl Read for Mem {
    fn read(&mut self, p: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(p)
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
    let mut o = String::new();
    for c in text.chars() {
        match c {
            '"' => o.push_str("&#34;"),
            '\'' => o.push_str("&#39;"),
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '\t' => o.push_str("&#x9;"),
            '\n' => o.push_str("&#xA;"),
            '\r' => o.push_str("&#xD;"),
            c => o.push(c),
        }
    }
    o
}

fn err_result(status: i32, code: &str, message: &str) -> Value {
    serde_json::json!([status.to_string(), code, xml_escape(message)])
}

// the event stream as the probe normalises it: Records payloads joined, Stats without white space, error events, the rest by name
fn events(bytes: &[u8]) -> Value {
    let (mut out, mut rec, mut i) = (Vec::<Value>::new(), Vec::<u8>::new(), 0usize);
    let flush = |out: &mut Vec<Value>, rec: &mut Vec<u8>| {
        if !rec.is_empty() {
            out.push(serde_json::json!(["Records", String::from_utf8_lossy(rec)]));
            rec.clear();
        }
    };
    while i + 12 <= bytes.len() {
        let total = u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
        let hl = u32::from_be_bytes(bytes[i + 4..i + 8].try_into().unwrap()) as usize;
        let hb = &bytes[i + 12..i + 12 + hl];
        let payload = &bytes[i + 12 + hl..i + total - 4];
        let mut hd = std::collections::HashMap::<String, String>::new();
        let mut j = 0;
        while j < hb.len() {
            let n = hb[j] as usize;
            let k = String::from_utf8_lossy(&hb[j + 1..j + 1 + n]).to_string();
            j += 1 + n;
            assert_eq!(hb[j], 7, "string header");
            let l = u16::from_be_bytes([hb[j + 1], hb[j + 2]]) as usize;
            hd.insert(k, String::from_utf8_lossy(&hb[j + 3..j + 3 + l]).to_string());
            j += 3 + l;
        }
        let mt = hd.get(":message-type").cloned().unwrap_or_default();
        let et = hd.get(":event-type").or(hd.get(":error-code")).cloned().unwrap_or_default();
        let name = format!("{mt}/{et}");
        if name.ends_with("/Records") {
            rec.extend_from_slice(payload);
        } else if name.ends_with("/Cont") || name.ends_with("/Progress") {
            // keep-alives are timer driven and may arrive between two Records messages on a slow machine
        } else {
            flush(&mut out, &mut rec);
            if name.ends_with("/Stats") {
                let t: String = String::from_utf8_lossy(payload).chars().filter(|c| !c.is_whitespace()).collect();
                out.push(serde_json::json!(["Stats", t]));
            } else if name.starts_with("error/") {
                out.push(serde_json::json!(["Error", hd.get(":error-code"), hd.get(":error-message")]));
            } else {
                out.push(serde_json::json!([name, String::from_utf8_lossy(payload)]));
            }
        }
        i += total;
    }
    flush(&mut out, &mut rec);
    Value::Array(out)
}

async fn run(object: Vec<u8>, request: &[u8]) -> Value {
    if request.is_empty() {
        // the handler refuses an empty body before it decodes anything
        return err_result(400, "EmptyRequestBody", "Request body cannot be empty.");
    }
    let parsed = match new_s3_select(&mut Cursor::new(request.to_vec())) {
        Ok(s) => s,
        Err(e) => {
            return match as_select_error(&e) {
                Some((code, message, status)) => err_result(status, &code, &message),
                // toAPIError: an *xml.SyntaxError is MalformedXML, any other error InternalError with its text
                None if s3lite_errkit::find::<_, s3lite_xmlio::SyntaxError>(&e).is_some() => err_result(
                    400,
                    "MalformedXML",
                    &format!("The XML you provided was not well-formed or did not validate against our published schema. ({e})"),
                ),
                None => err_result(500, "InternalError", &format!("We encountered an internal error, please try again.: cause({e})")),
            };
        }
    };
    let size = object.len() as i64;
    let rsc = new_object_read_seek_closer(
        Box::new(move |off: i64| {
            let rc: Box<dyn IoReadCloser + Send> = Box::new(Mem(Cursor::new(object[off as usize..].to_vec())));
            Ok(rc)
        }),
        size,
    );
    let mut sel = match parsed.open(Box::new(rsc)) {
        Ok(sel) => sel,
        Err(e) => {
            return match as_select_error(&e) {
                Some((code, message, status)) => err_result(status, &code, &message),
                None => err_result(500, "InternalError", &format!("We encountered an internal error, please try again.: cause({e})")),
            };
        }
    };
    let out = Arc::new(Mutex::new(Vec::new()));
    let w: Arc<Mutex<Box<dyn std::io::Write + Send>>> = Arc::new(Mutex::new(Box::new(Collect { out: out.clone() })));
    let r = sel.evaluate(w).await;
    let _ = sel.close();
    if let Err(e) = r {
        assert!(s3lite_errkit::find::<_, GoPanic>(&e).is_some());
        return err_result(500, "InternalError", "We encountered an internal error, please try again.");
    }
    let body = out.lock().clone();
    serde_json::json!(["200", events(&body)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn select_requests_match_go() {
    let fx: Value = serde_json::from_str(&fixture()).unwrap();
    let b64 = base64::engine::general_purpose::STANDARD;
    let objects: std::collections::HashMap<String, Vec<u8>> =
        fx["objects"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), b64.decode(v.as_str().unwrap()).unwrap())).collect();
    let cases = fx["cases"].as_array().unwrap();
    assert!(cases.len() > 900 || std::env::var("S3SELECT_E2E_FIXTURE").is_ok(), "{} cases", cases.len());
    let mut bad = Vec::new();
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let request = b64.decode(c["req"].as_str().unwrap()).unwrap();
        let got = run(objects[c["key"].as_str().unwrap()].clone(), &request).await;
        if got != c["go"] {
            bad.push(format!("{}\n   go  : {}\n   rust: {}", name, c["go"].to_string().chars().take(4000).collect::<String>(), got.to_string().chars().take(4000).collect::<String>()));
        }
    }
    if let Ok(p) = std::env::var("S3SELECT_E2E_DIFFS") {
        std::fs::write(p, bad.join("\n")).expect("diff file");
    }
    let names: Vec<&str> = bad.iter().map(|b| b.lines().next().unwrap_or("")).collect();
    assert!(bad.is_empty(), "{} of {} requests differ from Go ({}):\n{}", bad.len(), cases.len(), names.join(" "), bad.iter().take(25).map(|b| b.chars().take(700).collect::<String>()).collect::<Vec<_>>().join("\n"));
}
