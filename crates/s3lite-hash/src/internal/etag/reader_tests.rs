//! The ETag readers: the MD5 of everything that passes through, a digest the caller forces,
//! the verification at EOF and the wrapper that hands an ETag to a caller who cannot see the source.
use super::*;
use tokio::io::AsyncReadExt;

struct FixedTagger(ETag);

impl Tagger for FixedTagger {
    fn e_tag(&self) -> ETag {
        self.0.clone()
    }
}

struct BrokenSource;

impl AsyncRead for BrokenSource {
    fn poll_read(self: Pin<&mut Self>, _cx: &mut Context<'_>, _buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("the source is down")))
    }
}

struct SometimesPending {
    inner: std::io::Cursor<Vec<u8>>,
    pending: usize,
}

impl AsyncRead for SometimesPending {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buffer: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        let reader = self.get_mut();
        if reader.pending > 0 {
            reader.pending -= 1;
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }
        Pin::new(&mut reader.inner).poll_read(cx, buffer)
    }
}

fn source(bytes: &[u8]) -> IoReader {
    Box::new(std::io::Cursor::new(bytes.to_vec()))
}

fn md5_of(content: &[u8]) -> Vec<u8> {
    let mut hasher = md5::Md5::new();
    md5::Digest::update(&mut hasher, content);
    md5::Digest::finalize(hasher).to_vec()
}

#[tokio::test]
async fn a_reader_digests_the_md5_of_everything_it_reads() {
    let content = b"the quick brown fox jumps over the lazy dog".to_vec();
    let mut reader = new_reader(CancellationToken::new(), source(&content), ETag(Vec::new()), &[]);
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, content);
    assert_eq!(reader.e_tag(), ETag(md5_of(&content)));
}

#[tokio::test]
async fn the_etag_of_a_reader_grows_with_the_bytes_read_so_far() {
    let content = b"0123456789".to_vec();
    let mut reader = new_reader(CancellationToken::new(), source(&content), ETag(Vec::new()), &[]);
    let mut buffer = [0u8; 4];
    reader.read_exact(&mut buffer).await.unwrap();
    assert_eq!(reader.e_tag(), ETag(md5_of(&content[..4])));
    reader.read_exact(&mut buffer).await.unwrap();
    assert_eq!(reader.e_tag(), ETag(md5_of(&content[..8])));
}

#[tokio::test]
async fn a_forced_digest_ignores_the_bytes_that_are_read() {
    let forced = vec![9u8; 16];
    let content = b"hello world".to_vec();
    let mut reader = new_reader(CancellationToken::new(), source(&content), ETag(forced.clone()), &forced);
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, content);
    assert_eq!(reader.e_tag(), ETag(forced));
}

#[tokio::test]
async fn a_checksum_that_matches_lets_the_read_finish() {
    let content = b"hello world".to_vec();
    let mut reader = new_reader(CancellationToken::new(), source(&content), ETag(md5_of(&content)), &[]);
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, content);
}

#[tokio::test]
async fn a_checksum_that_does_not_match_fails_the_read_with_a_verify_error() {
    let mut reader = new_reader(CancellationToken::new(), source(b"hello world"), ETag(vec![0u8; 16]), &[]);
    let error = reader.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    let verify = error.into_inner().expect("the error carries its source").downcast::<VerifyError>().expect("a VerifyError");
    assert_eq!(verify.expected, ETag(vec![0u8; 16]));
    assert_eq!(verify.computed, ETag(md5_of(b"hello world")));
    assert_eq!(verify.to_string(), "etag: expected ETag \"00000000000000000000000000000000\" does not match computed ETag \"5eb63bbbe01eeed093cb22bb8f5acdc3\"");
}

#[tokio::test]
async fn a_reader_without_a_checksum_never_verifies() {
    let mut reader = new_reader(CancellationToken::new(), source(b"hello world"), ETag(Vec::new()), &[]);
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"hello world");
}

#[tokio::test]
async fn the_error_of_the_source_is_handed_to_the_caller() {
    let mut reader = new_reader(CancellationToken::new(), Box::new(BrokenSource), ETag(vec![0u8; 16]), &[]);
    let error = reader.read_to_end(&mut Vec::new()).await.unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Other);
    assert_eq!(error.to_string(), "the source is down");
}

#[tokio::test]
async fn a_source_that_is_not_ready_yet_is_polled_again() {
    let content = b"hello world".to_vec();
    let slow = Box::new(SometimesPending { inner: std::io::Cursor::new(content.clone()), pending: 3 });
    let mut reader = new_reader(CancellationToken::new(), slow, ETag(md5_of(&content)), &[]);
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, content);
}

#[test]
fn a_poll_with_a_full_buffer_reads_nothing_and_verifies_nothing() {
    let mut space = *b"abcd";
    let mut buffer = tokio::io::ReadBuf::new(&mut space);
    buffer.advance(4);
    assert_eq!(buffer.remaining(), 0);

    let mut reader = new_reader(CancellationToken::new(), source(b"hello world"), ETag(vec![0u8; 16]), &[]);
    let waker = futures::task::noop_waker();
    let mut context = std::task::Context::from_waker(&waker);
    assert!(matches!(Pin::new(&mut reader).poll_read(&mut context, &mut buffer), Poll::Ready(Ok(()))));
    assert_eq!(buffer.filled(), b"abcd");
    assert_eq!(reader.e_tag(), ETag(md5_of(&[])));
}

#[tokio::test]
async fn wrap_passes_the_bytes_through_and_reports_the_tagger_of_the_content() {
    let tagger = Arc::new(FixedTagger(ETag(vec![3u8; 16])));
    let mut reader = wrap(source(b"abc"), Some(tagger));
    assert_eq!(reader.e_tag(), ETag(vec![3u8; 16]));
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"abc");
}

#[tokio::test]
async fn wrap_without_a_tagger_has_no_etag() {
    let mut reader = wrap(source(b"abc"), None);
    assert!(reader.e_tag().is_empty());
    let mut got = Vec::new();
    reader.read_to_end(&mut got).await.unwrap();
    assert_eq!(got, b"abc");
}