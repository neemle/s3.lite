use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use crate::scripted_http::req::Req;
use crate::scripted_http::resp::Resp;
use crate::scripted_http::handler::Handler;
use crate::scripted_http::request_log::RequestLog;

/// Serves every accepted connection of `listener` on its own task, until the listener fails.
pub(super) async fn accept_loop(listener: TcpListener, handler: Arc<Handler>, log: RequestLog) {
    loop {
        let Ok((sock, _)) = listener.accept().await else { return };
        let (handler, log) = (handler.clone(), log.clone());
        tokio::spawn(async move {
            let _ = serve(sock, handler, log).await;
        });
    }
}

/// The accept loop of [`Fake::start_early`].
pub(super) async fn accept_early(listener: TcpListener, response: Resp) {
    loop {
        let Ok((sock, _)) = listener.accept().await else { return };
        let response = response.clone();
        tokio::spawn(answer_early(sock, response));
    }
}

/// Reads up to the end of the request head, then answers `response` and closes (the body is never read).
async fn answer_early(mut sock: tokio::net::TcpStream, response: Resp) {
    let mut buffer: Vec<u8> = Vec::new();
    let mut temporary = [0u8; 4096];
    while find(&buffer, b"\r\n\r\n").is_none() {
        match sock.read(&mut temporary).await {
            Ok(0) | Err(_) => return,
            Ok(n) => buffer.extend_from_slice(&temporary[..n]),
        }
    }
    let mut out = format!("HTTP/1.1 {} Status\r\n", response.status);
    for (k, value) in &response.headers {
        out.push_str(&format!("{k}: {value}\r\n"));
    }
    out.push_str(&format!("Content-Length: {}\r\nConnection: close\r\n\r\n", response.body.len()));
    let _ = sock.write_all(out.as_bytes()).await;
    let _ = sock.write_all(&response.body).await;
    let _ = sock.shutdown().await;
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn pct_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(decoded) = u8::from_str_radix(&text[i + 1..i + 3], 16)
        {
            out.push(decoded);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// Reads from `sock` into `buffer` until the blank line that ends the request head is in it; its offset, or `None` when the peer closed first.
async fn read_head<S: tokio::io::AsyncRead + Unpin>(sock: &mut S, buffer: &mut Vec<u8>, temporary: &mut [u8]) -> std::io::Result<Option<usize>> {
    loop {
        if let Some(position) = find(buffer, b"\r\n\r\n") {
            return Ok(Some(position));
        }
        let n = sock.read(temporary).await?;
        if n == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&temporary[..n]);
    }
}

/// Method, raw target and lower-cased headers of a request head.
fn parse_head(head: &str) -> (String, String, Vec<(String, String)>) {
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_string();
    let target = first.next().unwrap_or("").to_string();
    let mut headers = Vec::new();
    for line in lines {
        if let Some((k, value)) = line.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    (method, target, headers)
}

/// Path and decoded query pairs of a raw request target.
fn split_target(target: &str) -> (String, Vec<(String, String)>) {
    let (path, raw_query) = match target.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (target.to_string(), String::new()),
    };
    let query = raw_query
        .split('&')
        .filter(|segment| !segment.is_empty())
        .map(|kv| match kv.split_once('=') {
            Some((k, value)) => (pct_decode(k), pct_decode(value)),
            None => (pct_decode(kv), String::new()),
        })
        .collect();
    (path, query)
}

/// Reads one request (head and the body its `content-length` announces) from `sock`; `None` when the peer closed before the head was complete.
async fn read_request<S: tokio::io::AsyncRead + Unpin>(sock: &mut S) -> std::io::Result<Option<Req>> {
    let mut buffer: Vec<u8> = Vec::new();
    let mut temporary = [0u8; 16 * 1024];
    let Some(head_end) = read_head(sock, &mut buffer, &mut temporary).await? else { return Ok(None) };
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    let (method, target, headers) = parse_head(&head);
    let length: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, value)| value.parse().ok()).unwrap_or(0);
    let mut body = buffer[head_end + 4..].to_vec();
    while body.len() < length {
        let n = sock.read(&mut temporary).await?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&temporary[..n]);
    }
    let (path, query) = split_target(&target);
    Ok(Some(Req { method, target, path, query, headers, body }))
}

/// Status line and headers of `response`, ended by the blank line.
fn response_head(response: &Resp) -> String {
    let reason = match response.status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        _ => "Status",
    };
    let advertised = if response.truncate { response.body.len() + 100 } else { response.body.len() };
    let mut out = format!("HTTP/1.1 {} {}\r\n", response.status, reason);
    let mut has_cl = false;
    for (k, value) in &response.headers {
        if k.eq_ignore_ascii_case("content-length") {
            has_cl = true;
        }
        out.push_str(&format!("{k}: {value}\r\n"));
    }
    if !has_cl && !response.no_length {
        out.push_str(&format!("Content-Length: {advertised}\r\n"));
    }
    out.push_str("Connection: close\r\n\r\n");
    out
}

pub(crate) async fn serve<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(mut sock: S, handler: Arc<Handler>, log: RequestLog) -> std::io::Result<()> {
    let Some(request) = read_request(&mut sock).await? else { return Ok(()) };
    log.lock().unwrap().push(request.clone());
    let response = handler(&request);
    if response.hang_up {
        return Ok(());
    }
    if response.stall {
        tokio::time::sleep(std::time::Duration::from_hours(1)).await;
        return Ok(());
    }
    sock.write_all(response_head(&response).as_bytes()).await?;
    if request.method != "HEAD" {
        sock.write_all(&response.body).await?;
    }
    sock.flush().await?;
    let _ = sock.shutdown().await;
    Ok(())
}
