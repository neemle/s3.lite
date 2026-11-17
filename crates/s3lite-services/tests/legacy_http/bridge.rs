//! What the legacy bridge does between a shim `Handler` and the neutral server: the shim `Request` it builds, the reply
//! head it derives from the shim `ResponseWriter` (content sniffing, `Content-Length: 0`, bodiless statuses, header order)
//! and the end of the request (context, unread body).
use crate::common::{get, parse_reply, reply, serve};
use s3lite_services::vendor::net_http as nh;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn handler() -> nh::Handler {
    nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, r: nh::Request| async move {
        match r.URL.Path.as_str() {
            "/sniff" => {
                let _ = w.Write(b"<html><body>hi</body></html>");
            }
            "/empty" => {}
            "/no-content" => {
                w.Header().Set("Content-Length", "0");
                w.WriteHeader(204);
            }
            "/request" => {
                let line = format!(
                    "{} {} proto={} len={} host={} remote_ok={} q={}",
                    r.Method,
                    r.URL.Path,
                    r.Proto,
                    r.ContentLength,
                    r.Host,
                    r.RemoteAddr.starts_with("127.0.0.1:"),
                    r.URL.RawQuery
                );
                reply(&mut w, 200, &line);
            }
            "/ctx" => {
                let ctx = r.Context();
                reply(&mut w, 200, &format!("cancelled={}", ctx.is_cancelled()));
            }
            _ => reply(&mut w, 404, "no"),
        }
    })
}

#[tokio::test]
async fn the_content_type_is_sniffed_from_the_first_body_bytes() {
    let (_srv, addr) = serve(handler()).await;
    let r = get(addr, "/sniff").await;
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
}

#[tokio::test]
async fn a_reply_without_a_body_carries_content_length_zero() {
    let (_srv, addr) = serve(handler()).await;
    let r = get(addr, "/empty").await;
    assert_eq!((r.status, r.header("content-length")), (200, Some("0")));
}

#[tokio::test]
async fn a_bodiless_status_drops_the_handlers_content_length() {
    let (_srv, addr) = serve(handler()).await;
    let r = get(addr, "/no-content").await;
    assert_eq!((r.status, r.header("content-length")), (204, None));
}

#[tokio::test]
async fn the_handler_sees_the_request_as_net_http_builds_it() {
    let (_srv, addr) = serve(handler()).await;
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(b"POST /request?a=1 HTTP/1.1\r\nHost: h:1\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc").await.unwrap();
    let mut out = Vec::new();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), s.read_to_end(&mut out)).await;
    let r = parse_reply(&out);
    assert_eq!(r.text(), "POST /request proto=HTTP/1.1 len=3 host=h:1 remote_ok=true q=a=1");
    // no Content-Length and no Transfer-Encoding is an empty body (0), not an unknown one
    let r = get(addr, "/request").await;
    assert!(r.text().contains("len=0"), "{}", r.text());
}

#[tokio::test]
async fn the_request_context_is_alive_while_the_handler_runs() {
    let (_srv, addr) = serve(handler()).await;
    assert_eq!(get(addr, "/ctx").await.text(), "cancelled=false");
}

#[tokio::test]
async fn an_expect_header_without_100_continue_is_refused_with_417() {
    let (_srv, addr) = serve(handler()).await;
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    s.write_all(b"GET /request HTTP/1.1\r\nHost: h\r\nExpect: something-else\r\n\r\n").await.unwrap();
    let mut out = vec![0u8; 512];
    let n = tokio::time::timeout(std::time::Duration::from_secs(5), s.read(&mut out)).await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&out[..n]).starts_with("HTTP/1.1 417"), "{}", String::from_utf8_lossy(&out[..n]));
}
