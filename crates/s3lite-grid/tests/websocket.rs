//! The websocket layer on its own: the opening handshake texts, the frame reader over in-memory streams and the
//! connection that replays what was read before the upgrade.
use s3lite_grid::internal::grid::*;
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn a_prefixed_connection_replays_what_was_read_before_it_and_passes_writes_through() {
    let (mut peer, inner) = duplex(64);
    let mut connection = PrefixedConn::new(b"pre".to_vec(), inner);
    peer.write_all(b"fix and more").await.unwrap();
    let mut first = [0u8; 2];
    connection.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"pr");
    let mut second = [0u8; 4];
    connection.read_exact(&mut second).await.unwrap();
    assert_eq!(&second[..1], b"e", "the end of the prefix comes before anything of the stream");
    assert_eq!(&second[1..], b"fix");
    connection.write_all(b"written").await.unwrap();
    connection.flush().await.unwrap();
    connection.shutdown().await.unwrap();
    let mut written = vec![];
    peer.read_to_end(&mut written).await.unwrap();
    assert_eq!(written, b"written");
}

#[test]
fn urls_of_the_grid_are_websocket_urls() {
    assert!(ws_parse_url("not a url").is_err());
    assert!(ws_parse_url("http://node1:9000/x").unwrap_err().to_string().contains("unsupported scheme"));
    assert!(ws_parse_url("ws://").is_err());
    assert_eq!(ws_parse_url("ws://node1").unwrap().request_uri, "/");
    assert_eq!(ws_parse_url("ws://node1:1/path?a=1&b=2").unwrap().request_uri, "/path?a=1&b=2");
    assert_eq!(ws_parse_url("wss://node1/x").unwrap().address, "node1:443");
}

#[test]
fn replies_to_the_upgrade_are_checked_part_by_part() {
    assert!(ws_parse_response_head(&[0xff, 0xfe]).unwrap_err().to_string().contains("malformed HTTP response"));
    assert!(ws_parse_response_head(b"").is_err());
    assert!(ws_parse_response_head(b"SPDY/3 101 x").unwrap_err().to_string().contains("malformed"));
    assert!(ws_parse_response_head(b"HTTP/1.0 101 x").unwrap_err().to_string().contains("bad HTTP protocol version"));
    assert!(ws_parse_response_head(b"HTTP/1.1 abc x").unwrap_err().to_string().contains("malformed"));
    assert!(ws_parse_response_head(b"HTTP/1.1 101 x\r\nno colon here").unwrap_err().to_string().contains("malformed HTTP response header"));
    let head = ws_parse_response_head(b"HTTP/1.1 101 x\r\n\r\nUpgrade: websocket\r\nconnection: keep-alive, Upgrade").unwrap();
    assert_eq!((head.status, head.get_value("UPGRADE"), head.get_value("missing")), (101, Some("websocket"), None));

    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let good = format!("HTTP/1.1 101 x\r\nUpgrade: WebSocket\r\nConnection: keep-alive, upgrade\r\nSec-WebSocket-Accept: {}", ws_accept_key(key));
    ws_check_response(&ws_parse_response_head(good.as_bytes()).unwrap(), key).unwrap();
    for (broken, text) in [
        (good.replace("Upgrade: WebSocket", "Upgrade: h2c"), "bad Upgrade header"),
        (good.replace("Upgrade: WebSocket\r\n", ""), "bad Upgrade header"),
        (good.replace("keep-alive, upgrade", "close"), "bad Connection header"),
        (good.replace("Connection: keep-alive, upgrade\r\n", ""), "bad Connection header"),
        (good.replace("Sec-WebSocket-Accept", "Sec-WebSocket-Other"), "bad Sec-WebSocket-Accept"),
    ] {
        let error = ws_check_response(&ws_parse_response_head(broken.as_bytes()).unwrap(), key).unwrap_err();
        assert!(error.to_string().contains(text), "{error}");
    }
}

#[test]
fn a_rejected_upgrade_prints_its_reason() {
    let header = std::collections::HashMap::from([("Upgrade".to_string(), "websocket".to_string())]);
    let error = ws_server_handshake("GET", 1, 1, "node1", &header).unwrap_err();
    assert_eq!(error.to_string(), "handshake error: bad \"Connection\" header");
    // the header is found whatever the case of its name
    let header = std::collections::HashMap::from([
        ("UPGRADE".to_string(), "websocket".to_string()),
        ("connection".to_string(), "upgrade".to_string()),
        ("sec-websocket-key".to_string(), "dGhlIHNhbXBsZSBub25jZQ==".to_string()),
        ("Sec-WebSocket-Version".to_string(), "13".to_string()),
    ]);
    assert!(ws_server_handshake("GET", 1, 1, "", &[("Host".to_string(), "node1".to_string())].into_iter().chain(header.clone()).collect()).is_ok());
    assert_eq!(ws_server_handshake("GET", 1, 1, "", &header).unwrap_err().status, 400);
}

#[test]
fn an_upgrade_of_another_protocol_or_an_older_http_version_is_rejected() {
    let header = |upgrade: &str| std::collections::HashMap::from([("Upgrade".to_string(), upgrade.to_string()), ("Connection".to_string(), "upgrade".to_string())]);
    assert_eq!(ws_server_handshake("GET", 1, 0, "node1", &header("websocket")).unwrap_err().to_string(), "handshake error: bad HTTP protocol version");
    assert_eq!(ws_server_handshake("GET", 0, 9, "node1", &header("websocket")).unwrap_err().status, 400);
    assert_eq!(ws_server_handshake("GET", 1, 1, "node1", &header("h2c")).unwrap_err().to_string(), "handshake error: bad \"Upgrade\" header");
}

// A reader over an in-memory stream that holds `bytes`, with the header of its first frame read.
async fn reader_over(bytes: &[u8]) -> (wsutil::Reader<'static>, ws::Header) {
    let (mut writer, source) = duplex(1 << 16);
    writer.write_all(bytes).await.unwrap();
    drop(writer);
    let mut reader = wsutil::Reader::new(source, ws::STATE_CLIENT_SIDE, None);
    let header = ws::read_header(&mut reader.source).await.unwrap();
    reader.frame = Some(header);
    reader.remain = header.length;
    (reader, header)
}

// a message in two frames: "hello " and "world"
async fn assert_a_message_is_read_across_frames() {
    let wire = [&[0x02u8, 6][..], b"hello ", &[0x80, 5], b"world"].concat();
    let (mut reader, _header) = reader_over(&wire).await;
    let mut all = vec![];
    let mut buffer = [0u8; 4];
    loop {
        match reader.read_into(&mut buffer).await {
            Ok(n) => all.extend_from_slice(&buffer[..n]),
            Err(error) => {
                assert!(wsutil::is_eof(&error), "{error}");
                break;
            }
        }
    }
    assert_eq!(all, b"hello world");
}

// an empty buffer reads nothing, and what is left of a frame can be thrown away
async fn assert_an_empty_buffer_reads_nothing_and_the_rest_is_discarded() {
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x82, 3, 1, 2, 3]).await;
    assert_eq!(reader.read_into(&mut []).await.unwrap(), 0);
    reader.discard().await.unwrap();
    assert!(wsutil::is_eof(&reader.read_into(&mut buffer).await.unwrap_err()));
}

// a reader that has no frame yet is at the end
async fn assert_a_reader_without_a_frame_is_at_the_end() {
    let mut buffer = [0u8; 4];
    let (_peer, source) = duplex(8);
    let mut idle = wsutil::Reader::new(source, ws::STATE_SERVER_SIDE, None);
    assert!(wsutil::is_eof(&idle.read_into(&mut buffer).await.unwrap_err()));
}

// a frame whose payload is cut short
async fn assert_a_cut_payload_is_an_error() {
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x82, 9, 1, 2]).await;
    assert!(reader.read_into(&mut buffer).await.is_err());
    let (mut reader, _header) = reader_over(&[0x82, 9, 1, 2]).await;
    assert!(reader.discard().await.is_err());
}

// a continuation whose header is cut short
async fn assert_a_cut_continuation_header_is_an_error() {
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x02, 1, b'a', 0x80]).await;
    assert_eq!(reader.read_into(&mut buffer).await.unwrap(), 1);
    assert!(reader.read_into(&mut buffer).await.is_err());
}

// a ping in the middle of a message is answered
async fn assert_a_ping_in_the_middle_of_a_message_is_answered() {
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x02, 1, b'a', 0x89, 2, b'h', b'i', 0x80, 1, b'b']).await;
    let mut collected = vec![];
    while let Ok(n) = reader.read_into(&mut buffer).await {
        collected.extend_from_slice(&buffer[..n]);
    }
    assert_eq!(collected, b"ab");
}

// a close ends the message
async fn assert_a_close_ends_the_message() {
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x02, 1, b'a', 0x88, 2, 0x03, 0xe8]).await;
    assert_eq!(reader.read_into(&mut buffer).await.unwrap(), 1);
    assert!(reader.read_into(&mut buffer).await.is_err());
}

// a source that fails after the bytes it was given
struct Broken;

impl tokio::io::AsyncRead for Broken {
    fn poll_read(self: std::pin::Pin<&mut Self>, _context: &mut std::task::Context<'_>, _buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("the connection is broken")))
    }
}

// headers that are cut short, a control frame that is cut short or cannot be read
async fn assert_cut_headers_and_control_frames_are_errors() {
    for cut in [&[0x82u8, 126, 0][..], &[0x82, 127, 0, 0, 0], &[0x82, 0x81, 1, 2]] {
        assert!(ws::read_header(&mut &*cut).await.is_err(), "{cut:?}");
    }
    let mut buffer = [0u8; 4];
    let (mut reader, _header) = reader_over(&[0x02, 1, b'a', 0x89, 5, b'x']).await;
    assert_eq!(reader.read_into(&mut buffer).await.unwrap(), 1);
    assert!(reader.read_into(&mut buffer).await.is_err());
    let source = tokio::io::AsyncReadExt::chain(&[0x02u8, 1, b'a', 0x89, 5][..], Broken);
    let mut reader = wsutil::Reader::new(source, ws::STATE_CLIENT_SIDE, None);
    let header = ws::read_header(&mut reader.source).await.unwrap();
    reader.frame = Some(header);
    reader.remain = header.length;
    assert_eq!(reader.read_into(&mut buffer).await.unwrap(), 1);
    assert!(reader.read_into(&mut buffer).await.unwrap_err().to_string().contains("broken"));
}

#[tokio::test]
async fn the_frame_reader_reads_across_frames_discards_and_reports_the_end_of_a_message() {
    assert_a_message_is_read_across_frames().await;
    assert_an_empty_buffer_reads_nothing_and_the_rest_is_discarded().await;
    assert_a_reader_without_a_frame_is_at_the_end().await;
    assert_a_cut_payload_is_an_error().await;
    assert_a_cut_continuation_header_is_an_error().await;
    assert_a_ping_in_the_middle_of_a_message_is_answered().await;
    assert_a_close_ends_the_message().await;
    assert_cut_headers_and_control_frames_are_errors().await;
}

#[tokio::test]
async fn whole_messages_are_read_with_their_control_frames_answered() {
    // a ping in front of a binary message: the pong goes to the peer
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x89, 3, b'p', b'n', b'g']).await.unwrap();
    wsutil::write_message(&mut client, ws::STATE_SERVER_SIDE, ws::OP_BINARY, b"payload".to_vec()).await.unwrap();
    let (data, op) = wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.unwrap();
    assert_eq!((data.as_slice(), op), (&b"payload"[..], ws::OP_BINARY));
    let mut pong = [0u8; 5];
    client.read_exact(&mut pong).await.unwrap();
    assert_eq!(&pong[..2], &[0x8a, 3]);

    // a fragmented message and a pong that nobody asked for
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x02, 2, b'a', b'b', 0x8a, 0, 0x00, 1, b'c', 0x80, 1, b'd']).await.unwrap();
    let (data, _) = wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.unwrap();
    assert_eq!(data, b"abcd");

    // a close frame, and what a closed peer looks like
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x88, 4, 0x03, 0xe9, b'o', b'k']).await.unwrap();
    let error = wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.unwrap_err();
    assert!(error.to_string().contains("ws closed: 1001 ok"), "{error}");
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x88, 0]).await.unwrap();
    assert!(wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.unwrap_err().to_string().contains("ws closed: 1005"));
    let (client, mut server) = duplex(8);
    drop(client);
    assert!(wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.is_err());

    // a payload that is shorter than the header says
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x82, 9, 1]).await.unwrap();
    drop(client);
    assert!(wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.is_err());
}

#[tokio::test]
async fn a_frame_longer_than_a_header_can_say_is_refused_and_writes_report_a_closed_peer() {
    // payload lengths of the 16 and the 64 bit forms
    for length in [200usize, 70_000] {
        let (mut client, mut server) = duplex(1 << 20);
        wsutil::write_message(&mut client, ws::STATE_CLIENT_SIDE, ws::OP_BINARY, vec![7u8; length]).await.unwrap();
        let (data, _) = wsutil::read_client_data(&mut server).await.unwrap();
        assert_eq!(data, vec![7u8; length]);
    }
    let (client, mut server) = duplex(64);
    drop(client);
    assert!(wsutil::write_message(&mut server, ws::STATE_SERVER_SIDE, ws::OP_BINARY, vec![1]).await.is_err());
}

// A stream that delivers `head` and then fails, as a connection that is reset does.
struct ResetAfter {
    head: Vec<u8>,
}

impl tokio::io::AsyncRead for ResetAfter {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        if self.head.is_empty() {
            return std::task::Poll::Ready(Err(std::io::Error::from(std::io::ErrorKind::ConnectionReset)));
        }
        let n = self.head.len().min(buf.remaining());
        let chunk: Vec<u8> = self.head.drain(..n).collect();
        buf.put_slice(&chunk);
        std::task::Poll::Ready(Ok(()))
    }
}

impl tokio::io::AsyncWrite for ResetAfter {
    fn poll_write(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
        std::task::Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn frames_cut_or_reset_half_way_are_errors_wherever_they_break() {
    // headers: the 16 bit length, the 64 bit length and the mask cut short
    for header in [&[0x82u8, 126, 1][..], &[0x82, 127, 0, 0, 0], &[0x82, 0x85, 1, 2], &[0x82]] {
        let mut source = header;
        assert!(ws::read_header(&mut source).await.is_err(), "{header:02x?}");
    }
    // a control frame that is cut short, or whose connection is reset while it is read
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x89, 5, 1, 2]).await.unwrap();
    drop(client);
    assert!(wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.is_err());
    let mut reset = ResetAfter { head: vec![0x89, 5, 1, 2] };
    let error = wsutil::read_client_data(&mut reset).await.unwrap_err();
    assert!(error.to_string().contains("reset"), "{error}");
    // a ping whose pong cannot be written
    let (mut client, mut server) = duplex(1 << 16);
    client.write_all(&[0x89, 0]).await.unwrap();
    drop(client);
    assert!(wsutil::read_data(&mut server, ws::STATE_SERVER_SIDE).await.is_err());
}
