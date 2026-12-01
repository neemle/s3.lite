//! The etag.Reader behind a hash.AnyReader face: it digests the MD5 of everything read and always reports it.
use super::*;
use md5::Digest;

fn md5_of(content: &[u8]) -> Vec<u8> {
    let mut hasher = md5::Md5::new();
    hasher.update(content);
    hasher.finalize().to_vec()
}

#[test]
fn an_etag_reader_digests_the_md5_of_everything_it_reads() {
    let content = b"hello world".to_vec();
    let inner = etag::new_reader(
        tokio_util::sync::CancellationToken::new(),
        Box::new(std::io::Cursor::new(content.clone())),
        etag::ETag(Vec::new()),
        &[],
    );
    let mut reader = EtagReader(inner);
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut got).unwrap();
    assert_eq!(got, content);
    assert!(reader.is_tagger());
    assert_eq!(reader.tagger_e_tag(), Some(etag::ETag(md5_of(&content))));
}

#[test]
fn an_etag_reader_that_must_verify_a_digest_reports_the_failure_of_its_source() {
    let inner = etag::new_reader(
        tokio_util::sync::CancellationToken::new(),
        Box::new(std::io::Cursor::new(b"hello world".to_vec())),
        etag::ETag(vec![0u8; 16]),
        &[],
    );
    let mut reader = EtagReader(inner);
    let error = std::io::Read::read_to_end(&mut reader, &mut Vec::new()).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    let cause = error.get_ref().and_then(|source| source.downcast_ref::<etag::VerifyError>()).expect("an ETag verification failure");
    assert_eq!(
        cause.to_string(),
        r#"etag: expected ETag "00000000000000000000000000000000" does not match computed ETag "5eb63bbbe01eeed093cb22bb8f5acdc3""#
    );
}