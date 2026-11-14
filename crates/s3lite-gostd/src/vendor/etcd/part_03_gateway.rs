// etcd v3 client backend over the etcd gRPC-gateway (HTTP/1.1 + JSON, `POST /v3/...`).
//
// No gRPC stack (tonic / protoc) is required: reqwest (rustls) speaks to the gateway every etcd >= 3.3 server
// exposes on its client port.  Keys / values travel base64 encoded and int64 fields as JSON strings.
//   KV     /v3/kv/range  /v3/kv/put  /v3/kv/deleterange  /v3/kv/txn
//   Lease  /v3/lease/grant  /v3/lease/revoke  /v3/lease/keepalive
//   Watch  /v3/watch (server-streaming, newline delimited JSON)
//   Auth   /v3/auth/authenticate (simple token)
use anyhow::{anyhow, Result};
use base64::Engine;
use std::sync::Arc;
use std::time::Duration;
use futures::StreamExt;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::sync::mpsc;
use super::*;

const unaryTimeout: Duration = Duration::from_secs(30);

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

fn unb64(v: &Value) -> Vec<u8> {
    v.as_str().and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok()).unwrap_or_default()
}

// int64 fields are JSON strings in protojson; accept numbers too.
pub(super) fn i64v(v: &Value) -> i64 {
    match v {
        Value::String(s) => s.parse().unwrap_or(0),
        Value::Number(n) => n.as_i64().unwrap_or(0),
        _ => 0,
    }
}

fn u64v(v: &Value) -> u64 {
    match v {
        Value::String(s) => s.parse().unwrap_or(0),
        Value::Number(n) => n.as_u64().unwrap_or(0),
        _ => 0,
    }
}

// prefixEnd - the key following the last key with the given prefix ("\0" = all keys when the prefix is empty / all 0xff).
pub(super) fn prefixEnd(key: &[u8]) -> Vec<u8> {
    let mut end = key.to_vec();
    while let Some(last) = end.last_mut() {
        if *last < 0xff {
            *last += 1;
            return end;
        }
        end.pop();
    }
    vec![0]
}

/// Backend - the connection state shared by the KV / Lease / Watcher handles of one Client.
pub(super) struct Backend {
    pub(super) endpoints: Vec<String>,
    http: Option<reqwest::Client>,
    username: String,
    password: String,
    token: parking_lot::Mutex<Option<String>>,
    preferred: AtomicUsize,
}

impl Default for Backend {
    fn default() -> Self {
        Backend { endpoints: Vec::new(), http: None, username: String::new(), password: String::new(), token: Default::default(), preferred: AtomicUsize::new(0) }
    }
}

impl std::fmt::Debug for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backend").field("endpoints", &self.endpoints).finish()
    }
}

fn normalizeEndpoint(e: &str) -> String {
    let e = e.trim_end_matches('/');
    if e.contains("://") {
        e.to_string()
    } else {
        format!("http://{}", e)
    }
}

fn errFromBody(status: reqwest::StatusCode, body: &[u8]) -> anyhow::Error {
    if let Ok(v) = serde_json::from_slice::<Value>(body) {
        let msg = v.get("message").or_else(|| v.get("error")).and_then(|m| m.as_str()).unwrap_or("");
        if !msg.is_empty() {
            return if msg.starts_with("etcdserver:") { anyhow!("{}", msg) } else { anyhow!("etcdserver: {}", msg) };
        }
    }
    anyhow!("etcd gateway returned {}", status)
}

impl Backend {
    pub(super) fn new(cfg: &Config) -> Result<Backend> {
        let dial = if cfg.DialTimeout.is_zero() { Duration::from_secs(5) } else { cfg.DialTimeout };
        let mut b = reqwest::Client::builder().connect_timeout(dial).http1_only();
        if !cfg.DialKeepAliveTime.is_zero() {
            b = b.tcp_keepalive(cfg.DialKeepAliveTime);
        }
        if let Some(tls) = &cfg.TLS.0 {
            b = b.use_preconfigured_tls((**tls).clone());
        }
        Ok(Backend {
            endpoints: cfg.Endpoints.iter().map(|e| normalizeEndpoint(e)).collect(),
            http: Some(b.build().map_err(|e| anyhow!("etcdclient: {}", e))?),
            username: cfg.Username.clone(),
            password: cfg.Password.clone(),
            token: Default::default(),
            preferred: AtomicUsize::new(0),
        })
    }

    fn client(&self) -> Result<&reqwest::Client> {
        self.http.as_ref().ok_or_else(|| anyhow!("etcdclient: client has no connection"))
    }

    async fn authenticate(&self, base: &str) -> Result<()> {
        if self.username.is_empty() {
            return Ok(());
        }
        let r = self
            .client()?
            .post(format!("{}/v3/auth/authenticate", base))
            .json(&json!({"name": self.username, "password": self.password}))
            .timeout(unaryTimeout)
            .send()
            .await?;
        let status = r.status();
        let body = r.bytes().await?;
        if !status.is_success() {
            return Err(errFromBody(status, &body));
        }
        let v: Value = serde_json::from_slice(&body)?;
        *self.token.lock() = v.get("token").and_then(|t| t.as_str()).map(|s| s.to_string());
        Ok(())
    }

    // send - POST to the first reachable endpoint; returns the response of that endpoint.
    // Connection failures move on to the next endpoint; HTTP errors are final.
    async fn send(&self, path: &str, body: &Value, streaming: bool) -> Result<reqwest::Response> {
        let n = self.endpoints.len();
        if n == 0 {
            return Err(anyhow!("etcdclient: no available endpoints"));
        }
        let start = self.preferred.load(Ordering::Relaxed) % n;
        let mut last: Option<anyhow::Error> = None;
        for k in 0..n {
            let idx = (start + k) % n;
            let base = &self.endpoints[idx];
            let mut reauthed = false;
            loop {
                if !self.username.is_empty() && self.token.lock().is_none() {
                    if let Err(e) = self.authenticate(base).await {
                        last = Some(e);
                        break;
                    }
                }
                let mut rb = self.client()?.post(format!("{}{}", base, path)).json(body);
                if !streaming {
                    rb = rb.timeout(unaryTimeout);
                }
                if let Some(t) = self.token.lock().clone() {
                    rb = rb.header("Authorization", t);
                }
                match rb.send().await {
                    Ok(resp) => {
                        let status = resp.status();
                        if status.is_success() {
                            self.preferred.store(idx, Ordering::Relaxed);
                            return Ok(resp);
                        }
                        let bytes = resp.bytes().await.unwrap_or_default();
                        let err = errFromBody(status, &bytes);
                        // expired / revoked auth token: authenticate again, once
                        if !self.username.is_empty() && !reauthed && err.to_string().contains("invalid auth token") {
                            reauthed = true;
                            *self.token.lock() = None;
                            continue;
                        }
                        if status == reqwest::StatusCode::SERVICE_UNAVAILABLE || status == reqwest::StatusCode::BAD_GATEWAY {
                            last = Some(err);
                            break; // try the next endpoint
                        }
                        return Err(err);
                    }
                    Err(e) => {
                        last = Some(anyhow!("etcdclient: {}", e));
                        break;
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| anyhow!("etcdclient: no available endpoints")))
    }

    pub(super) async fn call(&self, path: &str, body: &Value) -> Result<Value> {
        let resp = self.send(path, body, false).await?;
        let bytes = resp.bytes().await.map_err(|e| anyhow!("etcdclient: {}", e))?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    // probe - is any endpoint reachable at all?  Any HTTP answer counts, only connection failures do not.
    pub(super) async fn probe(&self) -> Result<()> {
        let mut last = None;
        for base in &self.endpoints {
            match self.client()?.post(format!("{}/v3/maintenance/status", base)).json(&json!({})).timeout(unaryTimeout).send().await {
                Ok(_) => return Ok(()),
                Err(e) => last = Some(e),
            }
        }
        let _ = last;
        Err(anyhow!("context deadline exceeded"))
    }
}

// ---------------------------------------------------------------------------------------------
// JSON <-> typed structs
// ---------------------------------------------------------------------------------------------

pub(super) fn parseHeader(v: &Value) -> ResponseHeader {
    let h = v.get("header").unwrap_or(&Value::Null);
    ResponseHeader { ClusterId: u64v(&h["cluster_id"]), MemberId: u64v(&h["member_id"]), Revision: i64v(&h["revision"]), RaftTerm: u64v(&h["raft_term"]) }
}

pub(super) fn parseKV(v: &Value, ns: &str) -> mvccpb::KeyValue {
    let mut key = unb64(&v["key"]);
    if !ns.is_empty() && key.starts_with(ns.as_bytes()) {
        key.drain(..ns.len());
    }
    mvccpb::KeyValue {
        Key: key,
        CreateRevision: i64v(&v["create_revision"]),
        ModRevision: i64v(&v["mod_revision"]),
        Version: i64v(&v["version"]),
        Value: unb64(&v["value"]),
        Lease: i64v(&v["lease"]),
    }
}

fn parseKVs(v: &Value, ns: &str) -> Vec<mvccpb::KeyValue> {
    v.as_array().map(|a| a.iter().map(|k| parseKV(k, ns)).collect()).unwrap_or_default()
}

// Range / DeleteRange / Watch key range: sets "key" and "range_end" for the options.
fn applyRange(req: &mut serde_json::Map<String, Value>, ns: &str, key: &str, ops: &[OpOption]) {
    let full = format!("{}{}", ns, key);
    req.insert("key".into(), json!(b64(full.as_bytes())));
    for o in ops {
        match &o.0 {
            OpKind::Prefix => {
                req.insert("range_end".into(), json!(b64(&prefixEnd(full.as_bytes()))));
            }
            OpKind::FromKey => {
                // inside a namespace "all keys >= key" ends at the end of the namespace
                let end = if ns.is_empty() { vec![0] } else { prefixEnd(ns.as_bytes()) };
                req.insert("range_end".into(), json!(b64(&end)));
            }
            OpKind::Range(end) => {
                req.insert("range_end".into(), json!(b64(format!("{}{}", ns, end).as_bytes())));
            }
            _ => {}
        }
    }
}

fn sortNames(t: SortTarget, o: SortOrder) -> (&'static str, &'static str) {
    (
        match t {
            SortTarget::SortByKey => "KEY",
            SortTarget::SortByVersion => "VERSION",
            SortTarget::SortByCreateRevision => "CREATE",
            SortTarget::SortByModRevision => "MOD",
            SortTarget::SortByValue => "VALUE",
        },
        match o {
            SortOrder::SortNone => "NONE",
            SortOrder::SortAscend => "ASCEND",
            SortOrder::SortDescend => "DESCEND",
        },
    )
}

impl Client {
    fn nsKV(&self) -> &str {
        &self.KV.prefix
    }

    fn backend(&self) -> &Backend {
        &self.KV.inner
    }

    pub(super) async fn getImpl(&self, key: &str, opts: Vec<OpOption>) -> Result<GetResponse> {
        let ns = self.nsKV();
        let mut req = serde_json::Map::new();
        applyRange(&mut req, ns, key, &opts);
        for o in &opts {
            match &o.0 {
                OpKind::KeysOnly => {
                    req.insert("keys_only".into(), json!(true));
                }
                OpKind::CountOnly => {
                    req.insert("count_only".into(), json!(true));
                }
                OpKind::Limit(n) => {
                    req.insert("limit".into(), json!(n.to_string()));
                }
                OpKind::Rev(r) => {
                    req.insert("revision".into(), json!(r.to_string()));
                }
                OpKind::SortTarget(t, ord) => {
                    let (t, ord) = sortNames(*t, *ord);
                    req.insert("sort_target".into(), json!(t));
                    req.insert("sort_order".into(), json!(ord));
                }
                _ => {}
            }
        }
        let v = self.backend().call("/v3/kv/range", &Value::Object(req)).await?;
        Ok(GetResponse { Header: parseHeader(&v), Kvs: parseKVs(&v["kvs"], ns), More: v["more"].as_bool().unwrap_or(false), Count: i64v(&v["count"]) })
    }

    pub(super) async fn putImpl(&self, key: &str, val: &str, opts: Vec<OpOption>) -> Result<PutResponse> {
        let ns = self.nsKV();
        let mut req = serde_json::Map::new();
        req.insert("key".into(), json!(b64(format!("{}{}", ns, key).as_bytes())));
        req.insert("value".into(), json!(b64(val.as_bytes())));
        for o in &opts {
            match &o.0 {
                OpKind::Lease(id) => {
                    req.insert("lease".into(), json!(id.to_string()));
                }
                OpKind::PrevKV => {
                    req.insert("prev_kv".into(), json!(true));
                }
                OpKind::IgnoreValue => {
                    req.insert("ignore_value".into(), json!(true));
                }
                OpKind::IgnoreLease => {
                    req.insert("ignore_lease".into(), json!(true));
                }
                _ => {}
            }
        }
        let v = self.backend().call("/v3/kv/put", &Value::Object(req)).await?;
        Ok(PutResponse { Header: parseHeader(&v), PrevKv: v.get("prev_kv").map(|k| parseKV(k, ns)) })
    }

    pub(super) async fn deleteImpl(&self, key: &str, opts: Vec<OpOption>) -> Result<DeleteResponse> {
        let ns = self.nsKV();
        let mut req = serde_json::Map::new();
        applyRange(&mut req, ns, key, &opts);
        if opts.iter().any(|o| o.0 == OpKind::PrevKV) {
            req.insert("prev_kv".into(), json!(true));
        }
        let v = self.backend().call("/v3/kv/deleterange", &Value::Object(req)).await?;
        Ok(DeleteResponse { Header: parseHeader(&v), Deleted: i64v(&v["deleted"]), PrevKvs: parseKVs(&v["prev_kvs"], ns) })
    }

    pub(super) async fn grantImpl(&self, ttl: i64) -> Result<LeaseGrantResponse> {
        let v = self.Lease.inner.call("/v3/lease/grant", &json!({"TTL": ttl.to_string()})).await?;
        Ok(LeaseGrantResponse { ID: i64v(&v["ID"]), TTL: i64v(&v["TTL"]), Error: v["error"].as_str().unwrap_or("").to_string() })
    }

    pub(super) async fn revokeImpl(&self, id: LeaseID) -> Result<LeaseRevokeResponse> {
        let v = self.Lease.inner.call("/v3/lease/revoke", &json!({"ID": id.to_string()})).await?;
        Ok(LeaseRevokeResponse { Header: parseHeader(&v) })
    }

    pub(super) async fn keepAliveOnceImpl(&self, id: LeaseID) -> Result<LeaseKeepAliveResponse> {
        let v = self.Lease.inner.call("/v3/lease/keepalive", &json!({"ID": id.to_string()})).await?;
        let r = v.get("result").unwrap_or(&v);
        let ttl = i64v(&r["TTL"]);
        if ttl <= 0 {
            return Err(anyhow!("etcdserver: requested lease not found"));
        }
        Ok(LeaseKeepAliveResponse { ID: i64v(&r["ID"]), TTL: ttl })
    }

    pub(super) fn keepAliveImpl(&self, id: LeaseID) -> mpsc::Receiver<LeaseKeepAliveResponse> {
        let (tx, rx) = mpsc::channel(16);
        let c = self.clone();
        tokio::spawn(async move {
            loop {
                let r = match c.keepAliveOnceImpl(id).await {
                    Ok(r) => r,
                    Err(_) => return, // lease gone / etcd unreachable: the channel closes
                };
                let wait = Duration::from_secs((r.TTL / 3).max(1) as u64);
                if tx.send(r).await.is_err() {
                    return;
                }
                tokio::time::sleep(wait).await;
            }
        });
        rx
    }

    pub(super) fn watchImpl(&self, key: &str, opts: Vec<OpOption>) -> WatchChan {
        let (tx, rx) = mpsc::channel::<WatchResponse>(64);
        let be = self.Watcher.inner.clone();
        let ns = self.Watcher.prefix.clone();
        let mut create = serde_json::Map::new();
        applyRange(&mut create, &ns, key, &opts);
        for o in &opts {
            match &o.0 {
                OpKind::Rev(r) => {
                    create.insert("start_revision".into(), json!(r.to_string()));
                }
                OpKind::PrevKV => {
                    create.insert("prev_kv".into(), json!(true));
                }
                OpKind::ProgressNotify => {
                    create.insert("progress_notify".into(), json!(true));
                }
                OpKind::KeysOnly => {
                    // WithKeysOnly on a watch: NOPUT filter would drop events, Go only strips values
                }
                _ => {}
            }
        }
        let keysOnly = opts.iter().any(|o| o.0 == OpKind::KeysOnly);
        let body = json!({"create_request": Value::Object(create)});
        tokio::spawn(async move {
            let resp = match be.send("/v3/watch", &body, true).await {
                Ok(r) => r,
                Err(e) => {
                    let _ = tx.send(WatchResponse { err: Some(e.to_string()), Canceled: true, ..Default::default() }).await;
                    return;
                }
            };
            let mut stream = resp.bytes_stream();
            let mut buf: Vec<u8> = Vec::new();
            while let Some(chunk) = stream.next().await {
                let chunk = match chunk {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(WatchResponse { err: Some(format!("etcdclient: watch stream: {}", e)), Canceled: true, ..Default::default() }).await;
                        return;
                    }
                };
                buf.extend_from_slice(&chunk);
                while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                    let line: Vec<u8> = buf.drain(..=pos).collect();
                    let line = &line[..line.len() - 1];
                    if line.iter().all(|b| b.is_ascii_whitespace()) {
                        continue;
                    }
                    let wr = match parseWatchLine(line, &ns, keysOnly) {
                        Ok(w) => w,
                        Err(e) => WatchResponse { err: Some(e.to_string()), Canceled: true, ..Default::default() },
                    };
                    let stop = wr.Canceled || wr.err.is_some();
                    if tx.send(wr).await.is_err() || stop {
                        return; // receiver dropped (watch cancelled) or server cancelled the watch
                    }
                }
            }
        });
        rx
    }
}

pub(super) fn parseWatchLine(line: &[u8], ns: &str, keysOnly: bool) -> Result<WatchResponse> {
    let v: Value = serde_json::from_slice(line)?;
    if let Some(e) = v.get("error") {
        let msg = e.get("message").and_then(|m| m.as_str()).unwrap_or("watch error");
        return Ok(WatchResponse { err: Some(format!("etcdserver: {}", msg)), Canceled: true, ..Default::default() });
    }
    let r = v.get("result").unwrap_or(&v);
    let mut events = Vec::new();
    for e in r["events"].as_array().cloned().unwrap_or_default() {
        let mut kv = parseKV(&e["kv"], ns);
        if keysOnly {
            kv.Value.clear();
        }
        events.push(Event {
            // protojson omits the zero enum value: no "type" means PUT
            Type: if e["type"].as_str() == Some("DELETE") { EventTypeDelete } else { EventTypePut },
            Kv: kv,
            PrevKv: e.get("prev_kv").map(|k| parseKV(k, ns)),
        });
    }
    Ok(WatchResponse {
        Header: parseHeader(r),
        Events: events,
        CompactRevision: i64v(&r["compact_revision"]),
        Canceled: r["canceled"].as_bool().unwrap_or(false),
        Created: r["created"].as_bool().unwrap_or(false),
        err: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn prefixEndEdges() {
        assert_eq!(prefixEnd(b"/skydns/"), b"/skydns0".to_vec());
        assert_eq!(prefixEnd(b"a\xff"), b"b".to_vec());
        assert_eq!(prefixEnd(b""), vec![0]);
        assert_eq!(prefixEnd(b"\xff"), vec![0]);
    }

    #[test]
    fn watchLines() {
        let put = format!(r#"{{"result":{{"header":{{"revision":"7"}},"events":[{{"kv":{{"key":"{}","create_revision":"5","mod_revision":"5","value":"{}"}}}}]}}}}"#, b64(b"/ns/k"), b64(b"v"));
        let w = parseWatchLine(put.as_bytes(), "/ns", false).unwrap();
        assert_eq!(w.Header.Revision, 7);
        assert_eq!(w.Events[0].Type, EventTypePut);
        assert_eq!(w.Events[0].Kv.Key, b"/k".to_vec()); // namespace stripped
        assert!(w.Events[0].IsCreate());
        let del = format!(r#"{{"result":{{"events":[{{"type":"DELETE","kv":{{"key":"{}"}}}}]}}}}"#, b64(b"/k"));
        assert_eq!(parseWatchLine(del.as_bytes(), "", false).unwrap().Events[0].Type, EventTypeDelete);
        let e = parseWatchLine(br#"{"error":{"message":"boom"}}"#, "", false).unwrap();
        assert!(e.Err().unwrap().to_string().contains("boom"));
    }

    // Minimal mock of the etcd gateway: answers by request path; "/v3/watch" streams two lines.
    async fn mockGateway(seen: Arc<parking_lot::Mutex<Vec<(String, String)>>>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = match l.accept().await {
                    Ok(x) => x,
                    Err(_) => return,
                };
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let (path, body) = loop {
                        let n = match s.read(&mut tmp).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(h) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..h]).to_string();
                            let cl: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                            if buf.len() >= h + 4 + cl {
                                let path = head.split_whitespace().nth(1).unwrap().to_string();
                                break (path, String::from_utf8_lossy(&buf[h + 4..h + 4 + cl]).to_string());
                            }
                        }
                    };
                    seen.lock().push((path.clone(), body));
                    let (status, reply) = match path.as_str() {
                        "/v3/kv/range" => ("200 OK", format!(r#"{{"header":{{"revision":"9"}},"kvs":[{{"key":"{}","create_revision":"2","mod_revision":"3","version":"2","value":"{}"}}],"count":"1"}}"#, b64(b"/pfx/a"), b64(b"hello"))),
                        "/v3/kv/put" => ("200 OK", r#"{"header":{"revision":"10"}}"#.to_string()),
                        "/v3/kv/deleterange" => ("200 OK", r#"{"header":{"revision":"11"},"deleted":"1"}"#.to_string()),
                        "/v3/lease/grant" => ("200 OK", r#"{"ID":"1234","TTL":"60"}"#.to_string()),
                        "/v3/lease/keepalive" => ("200 OK", r#"{"result":{"ID":"1234","TTL":"60"}}"#.to_string()),
                        "/v3/watch" => {
                            let line = format!("{{\"result\":{{\"created\":true,\"events\":[]}}}}\n{{\"result\":{{\"events\":[{{\"kv\":{{\"key\":\"{}\",\"create_revision\":\"4\",\"mod_revision\":\"4\"}}}}]}}}}\n", b64(b"/pfx/w"));
                            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n", line.len(), line).as_bytes()).await;
                            return;
                        }
                        _ => ("404 Not Found", r#"{"error":"nope","code":5,"message":"not found"}"#.to_string()),
                    };
                    let _ = s.write_all(format!("HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", status, reply.len(), reply).as_bytes()).await;
                });
            }
        });
        format!("http://{}", addr)
    }

    #[tokio::test]
    async fn kvLeaseWatchAgainstGatewayMock() {
        let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let ep = mockGateway(seen.clone()).await;
        let mut c = New(Config { Endpoints: vec![ep], DialTimeout: Duration::from_secs(2), ..Default::default() }).await.unwrap();
        c.KV = namespace::NewKV(c.KV, "/pfx");
        c.Watcher = namespace::NewWatcher(c.Watcher, "/pfx");

        let g = c.Get(&(), "/a", [WithPrefix()]).await.unwrap();
        assert_eq!(g.Kvs.len(), 1);
        assert_eq!(g.Kvs[0].Key, b"/a".to_vec());
        assert_eq!(g.Kvs[0].Value, b"hello".to_vec());
        assert_eq!(g.Header.Revision, 9);
        let p = c.Put(&(), "/a", "v", WithLease(1234)).await.unwrap();
        assert_eq!(p.Header.Revision, 10);
        assert_eq!(c.Delete(&(), "/a", WithPrefix()).await.unwrap().Deleted, 1);
        let lease = c.Grant(&(), 60).await.unwrap();
        assert_eq!((lease.ID, lease.TTL), (1234, 60));
        assert_eq!(c.KeepAliveOnce(&(), 1234).await.unwrap().TTL, 60);

        let mut w = c.Watch(&(), "/w", WithPrefix());
        assert!(w.recv().await.unwrap().Created);
        let ev = w.recv().await.unwrap();
        assert_eq!(ev.Events[0].Kv.Key, b"/w".to_vec());
        assert!(ev.Events[0].IsCreate());

        let reqs = seen.lock().clone();
        let range = reqs.iter().find(|r| r.0 == "/v3/kv/range").unwrap();
        let body: Value = serde_json::from_str(&range.1).unwrap();
        assert_eq!(unb64(&body["key"]), b"/pfx/a".to_vec());
        assert_eq!(unb64(&body["range_end"]), b"/pfx/b".to_vec());
        let put: Value = serde_json::from_str(&reqs.iter().find(|r| r.0 == "/v3/kv/put").unwrap().1).unwrap();
        assert_eq!(put["lease"], "1234");
        assert_eq!(unb64(&put["value"]), b"v".to_vec());

        // unreachable endpoint -> Go's context deadline error text
        let e = New(Config { Endpoints: vec!["http://127.0.0.1:1".to_string()], DialTimeout: Duration::from_millis(300), ..Default::default() }).await.unwrap_err();
        assert_eq!(e.to_string(), "context deadline exceeded");
    }
}
