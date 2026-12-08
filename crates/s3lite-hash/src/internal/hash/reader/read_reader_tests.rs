//! create_reader: the reference digests it decodes, the wrapper it builds around a source, and the merge of two hash.Readers.
use std::io::Read;
use super::*;
use crate::internal::hash::sha256;
use md5::Digest;

fn md5_hex_of(content: &[u8]) -> String {
    hex::encode(md5::Md5::digest(content))
}

fn sha256_hex_of(content: &[u8]) -> String {
    hex::encode(sha256::sum256(content))
}

fn source(bytes: &[u8]) -> PlainReader {
    PlainReader(Box::new(std::io::Cursor::new(bytes.to_vec())))
}

fn create(source: impl AnyReader + Send + 'static, opts: Options) -> Result<Reader> {
    create_reader(CancellationToken::new(), Box::new(source), &opts)
}

fn options(size: i64) -> Options {
    Options { size, actual_size: -1, ..Default::default() }
}

fn read_all(reader: &mut Reader) -> std::io::Result<Vec<u8>> {
    let mut got = Vec::new();
    std::io::Read::read_to_end(reader, &mut got)?;
    Ok(got)
}

fn state_of(reader: &Reader) -> (bool, bool) {
    let state = reader.state.lock();
    (state.src.is_tagger(), state.src.tagger_e_tag().is_some())
}

fn classified(res: std::io::Result<usize>, plen: usize) -> (usize, bool, Option<String>) {
    let (n, is_eof, error) = classify_read(res, plen);
    (n, is_eof, error.map(|e| e.to_string()))
}

#[test]
fn a_reference_digest_that_is_not_hex_is_refused_before_anything_is_read() {
    let error = create(source(b"abc"), Options { md5_hex: "zz".into(), ..options(-1) })
        .err()
        .expect("the reader is refused");
    assert_eq!(error.to_string(), "Bad digest: Expected zz does not match calculated ", "the MD5 the caller named is not hex");

    let error = create(source(b"abc"), Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: "zz".into(), ..options(-1) })
        .err()
        .expect("the reader is refused");
    assert_eq!(error.to_string(), "Bad sha256: Expected zz does not match calculated ", "the SHA256 the caller named is not hex");

    let mut reader = create(source(b"abc"), Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: sha256_hex_of(b"abc"), ..options(-1) })
        .expect("both digests decode");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc", "both promised digests are met");
}

#[test]
fn the_wrapper_around_a_source_is_the_one_the_options_and_the_source_ask_for() {
    let tagger = EtagReader(etag::new_reader(CancellationToken::new(), Box::new(std::io::Cursor::new(b"abc".to_vec())), etag::ETag(Vec::new()), &[]));

    let reader = create(source(b"abc"), options(-1)).expect("an unlimited source");
    assert_eq!(state_of(&reader), (true, true), "a plain source of unknown size gets an etag.Reader");

    let reader = create(tagger, options(-1)).expect("a source that already tags itself");
    assert_eq!(state_of(&reader), (true, true), "the source is kept as it is, so its own tag is still visible");

    let mut reader = create(source(b"abc"), Options { disable_md5: true, ..options(-1) }).expect("md5 disabled");
    assert_eq!(state_of(&reader), (false, false), "no digest and no limit means the source is passed through untouched");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");

    let mut reader = create(source(b"abc"), options(3)).expect("a limited plain source");
    assert_eq!(state_of(&reader), (true, true), "a plain source of known size is limited and digested");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");

    let mut reader = create(source(b"abc"), Options { disable_md5: true, ..options(3) }).expect("a limited source without md5");
    assert_eq!(state_of(&reader), (false, false), "the limit is kept but no tagger is added");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");
}

#[test]
fn a_tagging_source_of_known_size_keeps_its_tag_behind_the_limit() {
    let inner = etag::new_reader(CancellationToken::new(), Box::new(std::io::Cursor::new(b"abc".to_vec())), etag::ETag(Vec::new()), &[]);
    let mut reader = create(EtagReader(inner), options(3)).expect("a tagging source");
    assert_eq!(state_of(&reader), (false, true), "the tagger is wrapped, so the reader is no longer a tagger itself but still reports the tag");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");
    assert_eq!(reader.e_tag(), etag::ETag(md5::Md5::digest(b"abc").to_vec()));
}

#[test]
fn a_source_that_sends_more_than_the_size_is_refused() {
    let mut reader = create(source(b"abc"), options(2)).expect("a two byte body was announced");
    let error = read_all(&mut reader).err().expect("the reader is refused");
    assert_eq!(error.to_string(), "input provided more bytes than specified", "the body is longer than the announced size");
}

#[test]
fn the_size_and_digests_of_a_new_caller_merge_into_the_reader_they_inherit() {
    let inner = create(source(b"abc"), options(-1)).expect("a reader of unknown size");
    let mut merged = create(inner, Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: sha256_hex_of(b"abc"), size: 3, actual_size: 7, ..Default::default() })
        .expect("the values merge");
    assert_eq!(merged.size(), 3, "the unknown size becomes the one the new caller announced");
    assert_eq!(merged.actual_size(), 7, "the pre-modified size is taken from the new caller");
    assert_eq!(read_all(&mut merged).unwrap(), b"abc", "the merged reader now enforces the size it learned");
    assert_eq!(hex::encode(merged.md5_current()), md5_hex_of(b"abc"));
    assert_eq!(merged.sha256_hex_string(), sha256_hex_of(b"abc"));
}

#[test]
fn a_reference_the_new_caller_leaves_out_stays_as_the_inherited_reader_had_it() {
    let inner = create(source(b"abc"), Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: sha256_hex_of(b"abc"), size: 3, actual_size: -1, ..Default::default() })
        .expect("a reader with both digests");
    let mut merged = create(inner, options(3)).expect("nothing contradicts");
    assert_eq!(merged.size(), 3, "a size that is already known is not wrapped again");
    assert_eq!(merged.actual_size(), -1, "an unknown pre-modified size stays unknown");
    assert_eq!(merged.sha256_hex_string(), sha256_hex_of(b"abc"), "the SHA256 of the first caller is kept");
    assert_eq!(read_all(&mut merged).unwrap(), b"abc", "the content still passes through once");
    assert_eq!(hex::encode(merged.md5_current()), md5_hex_of(b"abc"), "the MD5 of the first caller is kept and verified");
}

#[test]
fn a_merge_that_contradicts_the_reader_it_inherits_is_refused() {
    let mut inner = create(source(b"abc"), options(-1)).expect("a reader of unknown size");
    let mut buffer = [0u8; 4];
    let _consumed = inner.read(&mut buffer).expect("a first read");
    let error = create(inner, options(-1)).err().expect("the reader is refused");
    assert_eq!(error.to_string(), "hash: already read from hash reader", "the bytes are already counted by the inherited reader");

    let inner = create(source(b"abc"), Options { md5_hex: md5_hex_of(b"abc"), ..options(-1) }).expect("a reader with an MD5");
    let error = create(inner, Options { md5_hex: md5_hex_of(b"xyz"), ..options(-1) }).err().expect("the reader is refused");
    assert_eq!(error.to_string(), format!("Bad digest: Expected {} does not match calculated {}", md5_hex_of(b"abc"), md5_hex_of(b"xyz")));

    let inner = create(source(b"abc"), Options { sha256_hex: sha256_hex_of(b"abc"), ..options(-1) }).expect("a reader with a SHA256");
    let error = create(inner, Options { sha256_hex: sha256_hex_of(b"xyz"), ..options(-1) }).err().expect("the reader is refused");
    assert_eq!(error.to_string(), format!("Bad sha256: Expected {} does not match calculated {}", sha256_hex_of(b"abc"), sha256_hex_of(b"xyz")));

    let inner = create(source(b"abc"), options(3)).expect("a reader of a known size");
    let error = create(inner, options(5)).err().expect("the reader is refused");
    assert_eq!(error.to_string(), "Size mismatch: got 5, want 3", "the new caller announced a different size");
}

#[test]
fn the_same_digest_and_size_a_reader_already_has_are_not_a_contradiction() {
    let inner = create(source(b"abc"), Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: sha256_hex_of(b"abc"), size: 3, ..Default::default() }).expect("a reader with both digests");
    let merged = create(inner, Options { md5_hex: md5_hex_of(b"abc"), sha256_hex: sha256_hex_of(b"abc"), size: 3, ..Default::default() }).expect("the same values are repeated");
    assert_eq!(merged.size(), 3);
}

#[test]
fn a_read_of_an_empty_buffer_is_not_the_end_of_the_stream() {
    assert_eq!(classified(Ok(0), 4), (0, true, None), "no byte into a real buffer is the end of the stream");
    assert_eq!(classified(Ok(0), 0), (0, false, None), "an empty buffer says nothing about the end");
    assert_eq!(classified(Ok(3), 4), (3, false, None), "bytes that arrived are not the end");
    assert_eq!(classified(Err(std::io::Error::other("the source is down")), 4), (0, false, Some("the source is down".to_string())), "the failure of the source is handed over");
}

#[test]
fn new_reader_takes_its_cancellation_from_the_request_context() {
    let ctx = s3lite_ctx::Ctx::default();
    let mut reader = new_reader(&ctx, Box::new(source(b"abc")), options(3)).expect("a plain body of a known size");
    assert_eq!(read_all(&mut reader).unwrap(), b"abc");
    assert_eq!(hex::encode(reader.md5_current()), md5_hex_of(b"abc"));
}

#[test]
fn a_second_caller_that_knows_less_does_not_change_the_reader_it_inherits() {
    let inner = create(source(b"abc"), options(3)).expect("a reader of a known size");
    let mut merged = create(inner, options(-1)).expect("the new caller does not know the size");
    assert_eq!(merged.size(), 3, "the size the inherited reader already had is kept");
    assert_eq!(read_all(&mut merged).unwrap(), b"abc", "the limit of the inherited reader still applies");

    let inner = create(source(b"abc"), Options { size: -1, actual_size: 7, ..Default::default() }).expect("a reader with a pre-modified size");
    let merged = create(inner, Options { size: -1, actual_size: -1, ..Default::default() }).expect("the new caller knows neither size");
    assert_eq!((merged.size(), merged.actual_size()), (-1, 7), "an unknown size is not wrapped again and a known pre-modified size is not overwritten");
}