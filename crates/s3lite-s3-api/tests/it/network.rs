//! The S3 front behind a real listener: signed requests over a TCP connection reach the same operations as the ones of the other
//! tests, with the facts of the connection (the peer address) in the request.
use super::{Gateway, Req, Setup};
use s3lite_http::internal::http as xhttp;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_s3_api::front;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The gateway serves on a loopback port; the address is `host:port`.
async fn listen(gateway: &'static Gateway) -> String {
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
        probe.local_addr().expect("address").port()
    };
    let address = format!("127.0.0.1:{port}");
    let mut server = xhttp::new_server(vec![address.clone()]);
    server.use_fallback(xhttp::not_found_fallback()).use_front_service(front(gateway.state)).use_base_context(&GLOBAL_CONTEXT.clone());
    let server = std::sync::Arc::new(server);
    let serve = server.initialize(&GLOBAL_CONTEXT, |address, error| panic!("cannot listen on {address}: {error}")).await.expect("listener");
    tokio::spawn(serve());
    address
}

/// What a connection answered: the status, the header lines and the body.
struct Answer {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Answer {
    fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map_or("", |(_, value)| value.as_str())
    }
}

/// Sends the request on a connection of its own and reads the answer to its end.
async fn exchange(address: &str, request: Req) -> Answer {
    let (method, uri, headers, body) = request.on_the_wire();
    let mut text = format!("{method} {uri} HTTP/1.1\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("Connection: close\r\n\r\n");
    let mut connection = tokio::net::TcpStream::connect(address).await.expect("connect");
    connection.write_all(text.as_bytes()).await.expect("request head");
    connection.write_all(&body).await.expect("request body");
    let mut raw = Vec::new();
    connection.read_to_end(&mut raw).await.expect("answer");
    let split = raw.windows(4).position(|window| window == b"\r\n\r\n").expect("the end of the head");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let status = lines.next().and_then(|line| line.split_whitespace().nth(1)).and_then(|code| code.parse().ok()).expect("a status line");
    let headers = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_string(), value.trim().to_string())).collect();
    Answer { status, headers, body: raw[split + 4..].to_vec() }
}

#[test]
fn signed_requests_over_a_connection_reach_the_operations() {
    super::run(async {
        let gateway: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup::bare()).await));
        let address = listen(gateway).await;
        let name = gateway.bucket_name("network");
        assert_eq!(exchange(&address, Req::put(&name)).await.status, 200);
        let put = exchange(&address, Req::put(&format!("{name}/object")).body("sent over the wire")).await;
        assert_eq!(put.status, 200, "{}", String::from_utf8_lossy(&put.body));
        assert!(!put.header("x-amz-request-id").is_empty());
        let got = exchange(&address, Req::get(&format!("{name}/object"))).await;
        assert_eq!(got.body, b"sent over the wire");
        assert_eq!(got.header("content-length"), "18");
        let head = exchange(&address, Req::head(&format!("{name}/object"))).await;
        assert_eq!((head.status, head.header("content-length")), (200, "18"));
        let anonymous = exchange(&address, Req::get(&format!("{name}/object")).anonymous()).await;
        assert_eq!(anonymous.status, 403);
        let missing = exchange(&address, Req::get(&format!("{name}/absent"))).await;
        assert_eq!(missing.status, 404);
        assert!(String::from_utf8_lossy(&missing.body).contains("<Code>NoSuchKey</Code>"));
        // a listing over a connection
        let listed = exchange(&address, Req::get(&name).query("list-type", "2")).await;
        assert!(String::from_utf8_lossy(&listed.body).contains("<Key>object</Key>"), "{}", String::from_utf8_lossy(&listed.body));
    });
}

#[test]
fn a_multi_delete_with_an_enormous_body_is_refused_before_it_is_read() {
    super::run(async {
        let gateway: &'static Gateway = Box::leak(Box::new(Gateway::start(Setup::bare()).await));
        let address = listen(gateway).await;
        let name = gateway.bucket_name("delete-limits");
        assert_eq!(exchange(&address, Req::put(&name)).await.status, 200);
        // a body that is longer than any request can be is refused before it is read
        let huge = format!("<Delete><Object><Key>a</Key></Object>{}</Delete>", " ".repeat(9 << 20));
        let refused = exchange(&address, Req::post(&name).query("delete", "").body(huge).with_md5()).await;
        assert_eq!(refused.status, 400);
        assert!(String::from_utf8_lossy(&refused.body).contains("EntityTooLarge"), "{}", String::from_utf8_lossy(&refused.body));
    });
}
