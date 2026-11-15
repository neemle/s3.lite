//! An in-process fake of the etcd v3 gRPC gateway (HTTP/1.1 + JSON, `POST /v3/...`): an ordered key space with
//! leases, ranges, prefix deletes, optional password authentication, a log of every request, and fault injection.
//! The client under test is the real `vendor::etcd` client, so the tests assert what really crosses the wire.
#![allow(dead_code)]
use base64::Engine as _;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

pub fn unb64(v: &Value) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(v.as_str().unwrap_or(""))
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub value: Vec<u8>,
    pub lease: i64,
    pub mod_revision: i64,
}

#[derive(Clone, Debug)]
pub struct Logged {
    pub path: String,
    pub body: Value,
    pub authorization: Option<String>,
}

#[derive(Default)]
pub struct State {
    pub kv: BTreeMap<Vec<u8>, Entry>,
    pub leases: BTreeMap<i64, i64>,
    pub revision: i64,
    pub next_lease: i64,
    pub log: Vec<Logged>,
    /// every call answers with this HTTP status and error message
    pub fail: Option<(u16, String)>,
    /// calls to this path answer with this HTTP status and error message
    pub fail_path: Option<(String, u16, String)>,
    /// the body of a successful range/put answer is replaced by this text
    pub garbage: Option<String>,
    /// `range` answers a different key than the one asked for
    pub wrong_key: bool,
    /// (user, password): authentication is required and every call needs the issued token
    pub auth: Option<(String, String)>,
}

pub struct Gateway {
    pub endpoint: String,
    pub state: Arc<Mutex<State>>,
}

impl Gateway {
    pub async fn start() -> Gateway {
        let state = Arc::new(Mutex::new(State {
            next_lease: 100,
            ..Default::default()
        }));
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", l.local_addr().unwrap());
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let st = st.clone();
                tokio::spawn(async move {
                    let Some((path, auth, body)) = read_request(&mut s).await else {
                        return;
                    };
                    let (status, reply) = answer(&st, &path, auth, body);
                    let msg = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = s.write_all(msg.as_bytes()).await;
                });
            }
        });
        Gateway { endpoint, state }
    }

    pub fn put(&self, key: &str, value: &str) {
        let mut st = self.state.lock();
        st.revision += 1;
        let rev = st.revision;
        st.kv.insert(
            key.as_bytes().to_vec(),
            Entry {
                value: value.as_bytes().to_vec(),
                lease: 0,
                mod_revision: rev,
            },
        );
    }

    pub fn get(&self, key: &str) -> Option<String> {
        self.state
            .lock()
            .kv
            .get(key.as_bytes())
            .map(|e| String::from_utf8_lossy(&e.value).to_string())
    }

    pub fn lease_of(&self, key: &str) -> Option<i64> {
        self.state.lock().kv.get(key.as_bytes()).map(|e| e.lease)
    }

    pub fn keys(&self) -> Vec<String> {
        self.state
            .lock()
            .kv
            .keys()
            .map(|k| String::from_utf8_lossy(k).to_string())
            .collect()
    }

    pub fn paths(&self) -> Vec<String> {
        self.state.lock().log.iter().map(|l| l.path.clone()).collect()
    }

    pub fn calls(&self, path: &str) -> Vec<Logged> {
        self.state
            .lock()
            .log
            .iter()
            .filter(|l| l.path == path)
            .cloned()
            .collect()
    }
}

async fn read_request(s: &mut tokio::net::TcpStream) -> Option<(String, Option<String>, Value)> {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = s.read(&mut tmp).await.unwrap_or(0);
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..h]).to_string();
        let header = |name: &str| {
            head.lines()
                .find(|l| l.to_ascii_lowercase().starts_with(&format!("{name}:")))
                .map(|l| l[name.len() + 1..].trim().to_string())
        };
        let cl: usize = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        if buf.len() >= h + 4 + cl {
            let path = head.split_whitespace().nth(1)?.to_string();
            let body = serde_json::from_slice(&buf[h + 4..h + 4 + cl]).unwrap_or(json!({}));
            return Some((path, header("authorization"), body));
        }
    }
}

fn error(status: u16, msg: &str) -> (String, String) {
    (
        format!("{status} Error"),
        json!({"error": msg, "code": 2, "message": msg}).to_string(),
    )
}

fn answer(st: &Mutex<State>, path: &str, auth: Option<String>, body: Value) -> (String, String) {
    let mut s = st.lock();
    s.log.push(Logged {
        path: path.to_string(),
        body: body.clone(),
        authorization: auth.clone(),
    });
    if let Some((code, msg)) = s.fail.clone() {
        return error(code, &msg);
    }
    if let Some((p, code, msg)) = s.fail_path.clone() {
        if p == path {
            return error(code, &msg);
        }
    }
    if let Some((user, pass)) = s.auth.clone() {
        if path == "/v3/auth/authenticate" {
            return if body["name"] == user && body["password"] == pass {
                ("200 OK".into(), json!({"token": "tok-1"}).to_string())
            } else {
                error(400, "etcdserver: authentication failed, invalid user ID or password")
            };
        }
        if auth.as_deref() != Some("tok-1") {
            return error(401, "etcdserver: invalid auth token");
        }
    }
    let reply = handle(&mut s, path, &body);
    match (&s.garbage, path) {
        (Some(g), "/v3/kv/range" | "/v3/kv/put") => ("200 OK".into(), g.clone()),
        _ => ("200 OK".into(), reply.to_string()),
    }
}

fn lease_id(body: &Value) -> i64 {
    body["ID"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0)
}

fn handle(s: &mut State, path: &str, body: &Value) -> Value {
    match path {
        "/v3/kv/put" => put(s, body),
        "/v3/kv/range" => range(s, body),
        "/v3/kv/deleterange" => delete_range(s, body),
        "/v3/lease/grant" => {
            s.next_lease += 1;
            let id = s.next_lease;
            let ttl: i64 = body["TTL"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0);
            s.leases.insert(id, ttl);
            json!({"ID": id.to_string(), "TTL": ttl.to_string()})
        }
        "/v3/lease/revoke" => {
            let id = lease_id(body);
            s.leases.remove(&id);
            s.kv.retain(|_, e| e.lease != id);
            json!({"header": {"revision": s.revision.to_string()}})
        }
        "/v3/lease/keepalive" => {
            let id = lease_id(body);
            let ttl = s.leases.get(&id).copied().unwrap_or(0);
            json!({"result": {"ID": id.to_string(), "TTL": ttl.to_string()}})
        }
        _ => json!({}),
    }
}

fn put(s: &mut State, body: &Value) -> Value {
    s.revision += 1;
    let lease: i64 = body["lease"].as_str().and_then(|t| t.parse().ok()).unwrap_or(0);
    let e = Entry {
        value: unb64(&body["value"]),
        lease,
        mod_revision: s.revision,
    };
    s.kv.insert(unb64(&body["key"]), e);
    json!({"header": {"revision": s.revision.to_string()}})
}

/// the keys selected by `key` / `range_end` (absent: exactly `key`; a single zero byte: every key from `key` on)
fn select(s: &State, body: &Value) -> Vec<Vec<u8>> {
    let key = unb64(&body["key"]);
    if body.get("range_end").is_none() {
        return s.kv.keys().filter(|k| **k == key).cloned().collect();
    }
    let end = unb64(&body["range_end"]);
    s.kv.keys()
        .filter(|k| **k >= key && (end == [0] || **k < end))
        .cloned()
        .collect()
}

fn range(s: &mut State, body: &Value) -> Value {
    let mut keys = select(s, body);
    let count = keys.len();
    if let Some(n) = body["limit"].as_str().and_then(|t| t.parse::<usize>().ok()) {
        keys.truncate(n);
    }
    if body["count_only"] == true {
        return json!({"header": {"revision": s.revision.to_string()}, "count": count.to_string()});
    }
    let wrong = s.wrong_key;
    let kvs: Vec<Value> = keys
        .iter()
        .map(|k| {
            let e = &s.kv[k];
            let shown = if wrong { b"/other".to_vec() } else { k.clone() };
            let value = if body["keys_only"] == true {
                String::new()
            } else {
                b64(&e.value)
            };
            let (lease, rev) = (e.lease.to_string(), e.mod_revision.to_string());
            json!({"key": b64(&shown), "value": value, "lease": lease, "mod_revision": rev})
        })
        .collect();
    let mut r = json!({"header": {"revision": s.revision.to_string()}, "count": count.to_string()});
    if !kvs.is_empty() {
        r["kvs"] = Value::Array(kvs);
    }
    r
}

fn delete_range(s: &mut State, body: &Value) -> Value {
    let keys = select(s, body);
    for k in &keys {
        s.kv.remove(k);
    }
    s.revision += 1;
    json!({"header": {"revision": s.revision.to_string()}, "deleted": keys.len().to_string()})
}

/// One request seen by the operator webhook: method, request target, `Authorization` header.
pub type Seen = (String, String, Option<String>);

/// A bare HTTP/1.1 server for the operator webhook: answers every request with the configured status and body and
/// remembers the requests.
pub struct Webhook {
    pub endpoint: String,
    pub requests: Arc<Mutex<Vec<Seen>>>,
    pub reply: Arc<Mutex<(u16, String)>>,
}

impl Webhook {
    pub async fn start() -> Webhook {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/webhook?x=1", l.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let reply = Arc::new(Mutex::new((200u16, String::new())));
        let (rq, rp) = (requests.clone(), reply.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let (rq, rp) = (rq.clone(), rp.clone());
                tokio::spawn(async move { serve_webhook(&mut s, &rq, &rp).await });
            }
        });
        Webhook {
            endpoint,
            requests,
            reply,
        }
    }

    pub fn set_reply(&self, status: u16, body: &str) {
        *self.reply.lock() = (status, body.to_string());
    }
}

async fn serve_webhook(s: &mut tokio::net::TcpStream, rq: &Mutex<Vec<Seen>>, rp: &Mutex<(u16, String)>) {
    let mut buf = vec![0u8; 8192];
    let n = s.read(&mut buf).await.unwrap_or(0);
    let head = String::from_utf8_lossy(&buf[..n]).to_string();
    let mut first = head.lines().next().unwrap_or("").split_whitespace();
    let (method, target) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let auth = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
        .map(|l| l[14..].trim().to_string());
    rq.lock().push((method, target, auth));
    let (status, body) = rp.lock().clone();
    let msg = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.write_all(msg.as_bytes()).await;
}
