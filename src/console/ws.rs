//! `/ws/objectManager`: RFC 6455 server side (text frames only) streaming object listings to the Angular app.
use super::backend::{BackendError, ListReq, ObjectEntry};
use super::iam_port::{Access, Identity};
use super::http::{self, Req, Resp};
use super::router::ConsoleApp;
use base64::Engine;
use hyper_util::rt::TokioIo;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_FRAME: u64 = 1 << 20;
const CHUNK: usize = 100;
const WS_LIST_LIMIT: usize = 100_000;

const OP_CONT: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

fn accept_key(key: &str) -> String {
    let digest = Sha1::digest(format!("{}{}", key, WS_GUID).as_bytes());
    base64::engine::general_purpose::STANDARD.encode(digest)
}

fn header<'a>(req: &'a Req, name: &str) -> &'a str {
    req.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

fn handshake_key(req: &Req) -> Option<String> {
    let upgrade = header(req, "upgrade").eq_ignore_ascii_case("websocket");
    let conn = header(req, "connection").to_ascii_lowercase().contains("upgrade");
    let key = header(req, "sec-websocket-key");
    if upgrade && conn && !key.is_empty() { Some(key.to_string()) } else { None }
}

/// same_origin refuses cross-site socket requests (no Origin header means a non-browser client).
fn same_origin(req: &Req) -> bool {
    let origin = header(req, "origin");
    if origin.is_empty() {
        return true;
    }
    let host = header(req, "host");
    origin.split("://").nth(1).map(|h| h == host).unwrap_or(false)
}

fn switching_protocols(accept: &str) -> Resp {
    let mut resp = http::empty(101);
    http::set_header(&mut resp, "Upgrade", "websocket");
    http::set_header(&mut resp, "Connection", "Upgrade");
    http::set_header(&mut resp, "Sec-WebSocket-Accept", accept);
    resp
}

/// upgrade performs the handshake and serves the socket in a background task.
pub async fn upgrade(app: Arc<ConsoleApp>, mut req: Req) -> Resp {
    if let Err(e) = app.authorize(req.headers()) {
        return http::api_error(&e);
    }
    let key = match handshake_key(&req) {
        Some(k) if same_origin(&req) => k,
        _ => return http::text(400, "bad websocket handshake"),
    };
    let token = http::session_token(req.headers()).unwrap_or_default();
    let on_upgrade = hyper::upgrade::on(&mut req);
    tokio::spawn(async move {
        if let Ok(up) = on_upgrade.await {
            let _ = serve_socket(&app, &token, TokioIo::new(up)).await;
        }
    });
    switching_protocols(&accept_key(&key))
}

// ---- frame codec ----

async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<(bool, u8, Vec<u8>)> {
    let mut head = [0u8; 2];
    r.read_exact(&mut head).await?;
    let (fin, opcode, masked) = (head[0] & 0x80 != 0, head[0] & 0x0F, head[1] & 0x80 != 0);
    let len = match head[1] & 0x7F {
        126 => r.read_u16().await? as u64,
        127 => r.read_u64().await?,
        n => n as u64,
    };
    if len > MAX_FRAME {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut mask = [0u8; 4];
    if masked {
        r.read_exact(&mut mask).await?;
    }
    let mut payload = vec![0u8; len as usize];
    r.read_exact(&mut payload).await?;
    if masked {
        payload.iter_mut().enumerate().for_each(|(i, b)| *b ^= mask[i % 4]);
    }
    Ok((fin, opcode, payload))
}

async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, opcode: u8, payload: &[u8]) -> std::io::Result<()> {
    let mut out = vec![0x80 | opcode];
    match payload.len() {
        n if n < 126 => out.push(n as u8),
        n if n <= u16::MAX as usize => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    w.write_all(&out).await?;
    w.flush().await
}

enum Msg {
    Text(String),
    Ping(Vec<u8>),
    Close,
    Ignore,
}

async fn read_message<R: AsyncRead + Unpin>(r: &mut R) -> std::io::Result<Msg> {
    let mut text: Vec<u8> = Vec::new();
    loop {
        let (fin, op, payload) = read_frame(r).await?;
        match op {
            OP_CLOSE => return Ok(Msg::Close),
            OP_PING => return Ok(Msg::Ping(payload)),
            OP_PONG => return Ok(Msg::Ignore),
            OP_TEXT | OP_CONT => text.extend_from_slice(&payload),
            _ => return Ok(Msg::Ignore),
        }
        if fin {
            return Ok(Msg::Text(String::from_utf8_lossy(&text).into_owned()));
        }
    }
}

// ---- object manager protocol ----

async fn send_json<W: AsyncWrite + Unpin>(w: &mut W, v: &Value) -> std::io::Result<()> {
    write_frame(w, OP_TEXT, v.to_string().as_bytes()).await
}

fn item_json(e: &ObjectEntry) -> Value {
    json!({
        "name": e.name, "last_modified": e.last_modified, "size": e.size,
        "version_id": e.version_id, "delete_flag": e.is_delete_marker, "is_latest": e.is_latest,
    })
}

fn error_json(rid: i64, e: &BackendError) -> Value {
    json!({ "request_id": rid, "error": { "Code": e.status, "APIError": { "message": e.message, "detailedMessage": e.detail } } })
}

async fn send_listing<W: AsyncWrite + Unpin>(app: &ConsoleApp, w: &mut W, rid: i64, bucket: &str, prefix: &str) -> std::io::Result<()> {
    let req = ListReq { bucket: bucket.to_string(), prefix: prefix.to_string(), recursive: false, versions: false, limit: WS_LIST_LIMIT };
    let items = match app.backend.list_objects(&req).await {
        Ok(i) => i,
        Err(e) => return send_json(w, &error_json(rid, &e)).await,
    };
    for chunk in items.chunks(CHUNK) {
        let data: Vec<Value> = chunk.iter().map(item_json).collect();
        send_json(w, &json!({ "request_id": rid, "data": data, "prefix": prefix, "bucketName": bucket })).await?;
    }
    send_json(w, &json!({ "request_id": rid, "request_end": true })).await
}

/// objects_mode answers a `mode: objects` request: authorizes the listing, then streams it.
async fn objects_mode<W: AsyncWrite + Unpin>(app: &ConsoleApp, who: &Identity, w: &mut W, v: &Value) -> std::io::Result<()> {
    let rid = v.get("request_id").and_then(Value::as_i64).unwrap_or(0);
    let field = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (bucket, prefix) = (field("bucket_name"), field("prefix"));
    if let Err(e) = super::authz::require(app, who, &Access::s3("s3:ListBucket", &bucket, &prefix)).await {
        return send_json(w, &error_json(rid, &e)).await;
    }
    send_listing(app, w, rid, &bucket, &prefix).await
}

async fn handle_text<W: AsyncWrite + Unpin>(app: &ConsoleApp, token: &str, w: &mut W, text: &str) -> std::io::Result<()> {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(_) => return Ok(()),
    };
    let rid = v.get("request_id").and_then(Value::as_i64).unwrap_or(0);
    let who = match app.sessions.identity(token) {
        Some(who) => who,
        None => return send_json(w, &error_json(rid, &BackendError::unauthorized("session expired"))).await,
    };
    match v.get("mode").and_then(Value::as_str).unwrap_or("") {
        "objects" => objects_mode(app, &who, w, &v).await,
        _ => Ok(()),
    }
}

async fn serve_socket<S: AsyncRead + AsyncWrite + Unpin>(app: &ConsoleApp, token: &str, mut io: S) -> std::io::Result<()> {
    loop {
        match read_message(&mut io).await? {
            Msg::Text(t) => handle_text(app, token, &mut io, &t).await?,
            Msg::Ping(p) => write_frame(&mut io, OP_PONG, &p).await?,
            Msg::Close => return write_frame(&mut io, OP_CLOSE, &[]).await,
            Msg::Ignore => {}
        }
    }
}
