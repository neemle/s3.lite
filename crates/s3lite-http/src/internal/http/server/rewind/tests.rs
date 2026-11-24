use super::Rewind;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn the_bytes_put_back_come_first_and_every_write_goes_to_the_connection() {
    let (inner, mut peer) = tokio::io::duplex(1024);
    let mut rewind = Rewind { head: b"GET".to_vec(), at: 0, inner: Box::new(inner) };
    let mut first = [0u8; 3];
    rewind.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"GET");
    peer.write_all(b" /").await.unwrap();
    let mut rest = [0u8; 2];
    rewind.read_exact(&mut rest).await.unwrap();
    assert_eq!(&rest, b" /");
    let _ = tokio::io::AsyncWrite::is_write_vectored(&rewind);
    let written = rewind.write_vectored(&[std::io::IoSlice::new(b"ab"), std::io::IoSlice::new(b"cd")]).await.unwrap();
    rewind.write_all(b"!").await.unwrap();
    rewind.flush().await.unwrap();
    rewind.shutdown().await.unwrap();
    let mut seen = Vec::new();
    peer.read_to_end(&mut seen).await.unwrap();
    assert_eq!(seen.len(), written + 1);
}
