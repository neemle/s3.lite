//! The compression of an upload stream: the pipe of the compressed bytes fails when the client's stream fails or ends before the
//! announced length, and ends well otherwise.
use super::compress_options::new_s2_compress_stream;

struct Failing;

impl tokio::io::AsyncRead for Failing {
    fn poll_read(self: std::pin::Pin<&mut Self>, _cx: &mut std::task::Context<'_>, _buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("the client went away")))
    }
}

#[tokio::test]
async fn a_stream_shorter_than_announced_fails_the_pipe_as_an_incomplete_body() {
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(vec![7u8; 10])), 100, false);
    let error = s3lite_rt::io::read_all(&mut stream.reader).await.unwrap_err();
    assert!(error.to_string().contains("has incomplete body"), "{error}");
}

#[tokio::test]
async fn a_stream_that_fails_fails_the_pipe_with_its_error() {
    let mut stream = new_s2_compress_stream(Box::new(Failing), 100, true);
    let error = s3lite_rt::io::read_all(&mut stream.reader).await.unwrap_err();
    assert!(error.to_string().contains("the client went away"), "{error}");
}

#[tokio::test]
async fn a_stream_of_the_announced_length_is_compressed_whole() {
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(vec![7u8; 4096])), 4096, false);
    let compressed = s3lite_rt::io::read_all(&mut stream.reader).await.unwrap();
    assert!(!compressed.is_empty() && compressed.len() < 4096);
}

#[tokio::test]
async fn a_stream_of_unknown_length_is_compressed_whatever_its_size() {
    let mut stream = new_s2_compress_stream(Box::new(std::io::Cursor::new(vec![7u8; 10])), 0, false);
    assert!(!s3lite_rt::io::read_all(&mut stream.reader).await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_blocking_view_of_a_compressed_stream_that_fails_fails_the_read() {
    use s3lite_rt::io::ReadCloser;
    let (reader, _index) = super::compress_options::new_s2_compress_reader(Box::new(Failing), 10, false);
    tokio::task::spawn_blocking(move || {
        let mut buffer = [0u8; 64];
        assert!(reader.read_into(&mut buffer).is_err());
        reader.close().unwrap();
    })
    .await
    .unwrap();
}
