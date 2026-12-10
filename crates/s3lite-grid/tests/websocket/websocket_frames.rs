use super::*;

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
