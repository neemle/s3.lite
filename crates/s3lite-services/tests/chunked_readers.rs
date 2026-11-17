//! Behaviour of the aws-chunked body decoders of the PUT hot path (`s3ChunkedReader` signed, `s3UnsignedChunkedReader`):
//! the decoded bytes for every read-buffer size, the chunk-signature chain checked against an independent signer,
//! sticky errors, truncation, malformed framing and trailers.
#![allow(non_snake_case)]
use hmac::KeyInit as _;
use hmac::{Hmac, Mac};
use s3lite_auth::auth::Credentials;
use s3lite_services::cmd::*;
use s3lite_time::Timestamp;
use sha2::{Digest, Sha256};
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use s3lite_gostd::vendor::net_http as nethttp;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};

type Body = Box<dyn AsyncRead + Unpin + Send>;
type Reader = Box<dyn AsyncRead + Unpin + Send>;

const SECRET: &str = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
const REGION: &str = "us-east-1";
const DATE: &str = "20130524";
const STAMP: &str = "20130524T000000Z";
const SEED: &str = "4f232c4386841ef735655705268965c44a0e4690baa4adea153f7db9fa80a0a9";
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).unwrap();
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

/// The AWS documented chunk signature: HMAC chain for the signing key, then the per-chunk string to sign.
fn chunk_sig(prev: &str, data: &[u8], trailer: bool) -> String {
    let k = hmac(format!("AWS4{SECRET}").as_bytes(), DATE.as_bytes());
    let k = hmac(&k, REGION.as_bytes());
    let k = hmac(&k, b"s3");
    let k = hmac(&k, b"aws4_request");
    let alg = if trailer { "AWS4-HMAC-SHA256-TRAILER" } else { "AWS4-HMAC-SHA256-PAYLOAD" };
    let mut sts = format!("{alg}\n{STAMP}\n{DATE}/{REGION}/s3/aws4_request\n{prev}\n");
    if !trailer {
        sts.push_str(EMPTY_SHA256);
        sts.push('\n');
    }
    sts.push_str(&hex::encode(Sha256::digest(data)));
    hex::encode(hmac(&k, sts.as_bytes()))
}

/// A signed body: the chunks are signed in order, the zero-length chunk ends it. Returns the wire bytes.
fn signed_body(chunks: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut prev = SEED.to_string();
    for c in chunks.iter().copied().chain(std::iter::once(&b""[..])) {
        let sig = chunk_sig(&prev, c, false);
        out.extend_from_slice(format!("{:x};chunk-signature={sig}\r\n", c.len()).as_bytes());
        out.extend_from_slice(c);
        out.extend_from_slice(b"\r\n");
        prev = sig;
    }
    out
}

fn signed_reader(wire: Vec<u8>, trailers: Option<Arc<Mutex<nethttp::Header>>>) -> Reader {
    signed_reader_seeded(wire, SEED, trailers)
}

fn signed_reader_seeded(wire: Vec<u8>, seed: &str, trailers: Option<Arc<Mutex<nethttp::Header>>>) -> Reader {
    let mut cred = Credentials::default();
    cred.SecretKey = SECRET.to_string();
    let body: Body = Box::new(Cursor::new(wire));
    s3ChunkedReader {
        reader: BufReader::new(body),
        cred,
        seedSignature: seed.to_string(),
        seedDate: Timestamp::from_unix(1369353600, 0).unwrap(),
        region: REGION.to_string(),
        trailers,
        chunkSHA256Writer: Sha256::new(),
        err: None,
        finished: false,
        debug: std::env::var("CHUNK_DEBUG").is_ok(),
    }
    .into_async_read()
}

fn unsigned_reader(wire: Vec<u8>, trailers: Option<Arc<Mutex<nethttp::Header>>>) -> Reader {
    let body: Body = Box::new(Cursor::new(wire));
    s3UnsignedChunkedReader { reader: BufReader::new(body), trailers, err: None, finished: false, debug: false }.into_async_read()
}

fn unsigned_body(chunks: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for c in chunks {
        out.extend_from_slice(format!("{:x}\r\n", c.len()).as_bytes());
        out.extend_from_slice(c);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"0\r\n");
    out
}

/// Reads until the end or the first error with a fixed buffer size: the bytes delivered and the error text, if any.
async fn drain(r: &mut Reader, bufsize: usize) -> (Vec<u8>, Option<String>) {
    let mut out = Vec::new();
    let mut buf = vec![0u8; bufsize];
    loop {
        match r.read(&mut buf).await {
            Ok(0) => return (out, None),
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) => return (out, Some(format!("{}", anyhow::Error::from(e)))),
        }
    }
}

fn payload(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 31 % 251) as u8).collect()
}

const SIZES: [usize; 5] = [1, 7, 4096, 65536, 1 << 20];

#[tokio::test]
async fn signed_decodes_the_aws_example_for_every_buffer_size() {
    let (a, b) = (vec![b'a'; 65536], vec![b'a'; 1024]);
    let wire = signed_body(&[&a, &b]);
    // the AWS documentation vectors for this exact request (secret, date, seed signature, 64 KiB + 1 KiB of 'a')
    let s1 = chunk_sig(SEED, &a, false);
    assert_eq!(s1, "ad80c730a21e5b8d04586a2213dd63b9a0e99e0e2307b0ade35a65485a288648");
    let s2 = chunk_sig(&s1, &b, false);
    assert_eq!(s2, "0055627c9e194cb4542bae2aa5492e3c1575bbb81b612b7d234b86a503ef5497");
    assert_eq!(chunk_sig(&s2, b"", false), "b6c6ea8a5354eaf15b3cb7646744f4275b71ea724fed81ceb9323e279d449df9");
    let want: Vec<u8> = a.iter().chain(b.iter()).copied().collect();
    for size in SIZES {
        let (got, err) = drain(&mut signed_reader(wire.clone(), None), size).await;
        assert_eq!(err, None, "buffer {size}");
        assert!(got == want, "buffer {size}: {} bytes", got.len());
    }
}

#[tokio::test]
async fn signed_many_odd_sized_chunks_and_the_empty_body() {
    let parts: Vec<Vec<u8>> = [1usize, 2, 3, 100, 4095, 4096, 70000].iter().map(|n| payload(*n)).collect();
    let refs: Vec<&[u8]> = parts.iter().map(std::vec::Vec::as_slice).collect();
    let want: Vec<u8> = parts.concat();
    for size in SIZES {
        let (got, err) = drain(&mut signed_reader(signed_body(&refs), None), size).await;
        assert_eq!((err, got == want), (None, true), "buffer {size}");
    }
    let (got, err) = drain(&mut signed_reader(signed_body(&[]), None), 16).await;
    assert_eq!((got.len(), err), (0, None));
}

#[tokio::test]
async fn signed_end_of_stream_stays_the_end() {
    let mut r = signed_reader(signed_body(&[b"abc"]), None);
    let mut buf = [0u8; 8];
    assert_eq!(r.read(&mut buf).await.unwrap(), 3);
    for _ in 0..3 {
        assert_eq!(r.read(&mut buf).await.unwrap(), 0);
    }
}

#[tokio::test]
async fn signed_wrong_signature_delivers_the_good_chunks_then_fails_for_good() {
    let (a, b) = (payload(1000), payload(2000));
    let mut wire = signed_body(&[&a, &b]);
    // corrupt a payload byte of the second chunk: its signature no longer matches
    let second = wire.windows(1000).position(|w| w == &a[..]).unwrap();
    let hdr2 = second + a.len() + 2;
    let at = wire[hdr2..].iter().position(|c| *c == b'\n').unwrap() + hdr2 + 1 + 5;
    wire[at] ^= 0xff;
    let mut r = signed_reader(wire, None);
    let (got, err) = drain(&mut r, 100).await;
    assert_eq!(got, a);
    let err = err.expect("the corrupt chunk must fail");
    assert!(err.contains("signature") || err.to_lowercase().contains("does not match"), "{err}");
    let mut buf = [0u8; 4];
    assert!(r.read(&mut buf).await.is_err(), "the error is sticky");
    assert!(r.read(&mut buf).await.is_err());
}

#[tokio::test]
async fn signed_bad_seed_signature_fails_on_the_first_chunk() {
    let mut r = signed_reader_seeded(signed_body(&[b"hello"]), &"0".repeat(64), None);
    let (got, err) = drain(&mut r, 64).await;
    assert!(got.is_empty());
    assert!(err.is_some());
}

#[tokio::test]
async fn signed_truncation_is_an_unexpected_eof() {
    let wire = signed_body(&[&payload(5000)]);
    for cut in [3usize, 20, 90, 2000, wire.len() - 10, wire.len() - 5] {
        let (_, err) = drain(&mut signed_reader(wire[..cut].to_vec(), None), 512).await;
        let err = err.unwrap_or_else(|| panic!("cut at {cut} must fail"));
        assert!(err.contains("unexpected EOF"), "cut at {cut}: {err}");
    }
    // nothing at all is also not a clean end: the final zero chunk is mandatory
    let (_, err) = drain(&mut signed_reader(Vec::new(), None), 512).await;
    assert!(err.is_some_and(|e| e.contains("unexpected EOF")));
}

#[tokio::test]
async fn signed_malformed_framing() {
    let ok = signed_body(&[b"abcd"]);
    let mut bad_size = ok.clone();
    bad_size[0] = b'z';
    let mut bad_cr = ok.clone();
    let at = bad_cr.iter().position(|c| *c == b'\r').unwrap();
    bad_cr[at] = b'x';
    let too_big = format!("{:x};chunk-signature={}\r\n", (16 << 20) + 1, "0".repeat(64)).into_bytes();
    for (name, wire, want) in [("size", bad_size, "malformed"), ("cr", bad_cr, "malformed"), ("big", too_big, "chunk too big")] {
        let (_, err) = drain(&mut signed_reader(wire, None), 64).await;
        let err = err.unwrap_or_else(|| panic!("{name} must fail"));
        assert!(err.contains(want), "{name}: {err}");
    }
}

#[tokio::test]
async fn unsigned_decodes_for_every_buffer_size() {
    let parts: Vec<Vec<u8>> = [1usize, 5, 4096, 70000, 3].iter().map(|n| payload(*n)).collect();
    let refs: Vec<&[u8]> = parts.iter().map(std::vec::Vec::as_slice).collect();
    let want = parts.concat();
    for size in SIZES {
        let mut wire = unsigned_body(&refs);
        wire.extend_from_slice(b"\r\n");
        let (got, err) = drain(&mut unsigned_reader(wire, None), size).await;
        assert_eq!((err, got == want), (None, true), "buffer {size}");
    }
    let (got, err) = drain(&mut unsigned_reader(unsigned_body(&[]), None), 8).await;
    assert_eq!((got.len(), err), (0, None));
}

#[tokio::test]
async fn unsigned_last_chunk_straddling_the_read_buffer_still_ends_cleanly() {
    // the caller's buffer is smaller than the last data chunk: the call that returns the tail of that chunk also meets
    // the final zero chunk; the next call must report the end, not an unexpected EOF
    let last = payload(50_000);
    let wire = unsigned_body(&[&payload(70_000), &last]);
    for size in [32 * 1024, 30_000, 4096] {
        let (got, err) = drain(&mut unsigned_reader(wire.clone(), None), size).await;
        assert_eq!((err, got.len()), (None, 120_000), "buffer {size}");
    }
}

#[tokio::test]
async fn unsigned_end_of_stream_stays_the_end() {
    let mut r = unsigned_reader(unsigned_body(&[b"abc"]), None);
    let mut buf = [0u8; 8];
    assert_eq!(r.read(&mut buf).await.unwrap(), 3);
    for _ in 0..3 {
        assert_eq!(r.read(&mut buf).await.unwrap(), 0);
    }
}

#[tokio::test]
async fn unsigned_truncation_and_malformed_framing() {
    let wire = unsigned_body(&[&payload(3000)]);
    for cut in [0usize, 1, 2, 10, 2000, wire.len() - 3] {
        let (_, err) = drain(&mut unsigned_reader(wire[..cut].to_vec(), None), 256).await;
        let err = err.unwrap_or_else(|| panic!("cut at {cut} must fail"));
        assert!(err.contains("unexpected EOF"), "cut at {cut}: {err}");
    }
    let (_, err) = drain(&mut unsigned_reader(b"zz\r\nxx".to_vec(), None), 16).await;
    assert!(err.is_some_and(|e| e.contains("malformed")));
    let (_, err) = drain(&mut unsigned_reader(b"3\rXabc\r\n0\r\n".to_vec(), None), 16).await;
    assert!(err.is_some_and(|e| e.contains("malformed")));
    let big = format!("{:x}\r\n", (16 << 20) + 1).into_bytes();
    let (_, err) = drain(&mut unsigned_reader(big, None), 16).await;
    assert!(err.is_some_and(|e| e.contains("chunk too big")));
}

fn want_trailers(keys: &[&str]) -> Arc<Mutex<nethttp::Header>> {
    let mut h = nethttp::Header::default();
    for k in keys {
        h.Add(k, "");
    }
    Arc::new(Mutex::new(h))
}

#[tokio::test]
async fn unsigned_trailers_are_filled_in_at_the_end() {
    let t = want_trailers(&["x-amz-checksum-crc32c"]);
    let mut wire = unsigned_body(&[b"data"]);
    wire.extend_from_slice(b"x-amz-checksum-crc32c:AAECAw==\r\n\r\n");
    let (got, err) = drain(&mut unsigned_reader(wire, Some(t.clone())), 3).await;
    assert_eq!((got, err), (b"data".to_vec(), None));
    assert_eq!(t.lock().unwrap().Get("x-amz-checksum-crc32c"), "AAECAw==");
    // a trailer that was announced but never sent
    let t = want_trailers(&["x-amz-checksum-crc32c"]);
    let mut wire = unsigned_body(&[b"data"]);
    wire.extend_from_slice(b"\r\n\r\n");
    let (_, err) = drain(&mut unsigned_reader(wire, Some(t)), 64).await;
    assert!(err.is_some_and(|e| e.contains("unexpected EOF")));
    // a trailer that was not announced
    let t = want_trailers(&["x-amz-checksum-crc32c"]);
    let mut wire = unsigned_body(&[b"data"]);
    wire.extend_from_slice(b"x-evil:1\r\n\r\n");
    let (_, err) = drain(&mut unsigned_reader(wire, Some(t)), 64).await;
    assert!(err.is_some_and(|e| e.contains("malformed")));
}

#[tokio::test]
async fn signed_trailer_signature_is_verified() {
    let t = want_trailers(&["x-amz-checksum-crc32c"]);
    let data = b"payload";
    let mut wire = Vec::new();
    let s1 = chunk_sig(SEED, data, false);
    wire.extend_from_slice(format!("{:x};chunk-signature={s1}\r\n", data.len()).as_bytes());
    wire.extend_from_slice(data);
    wire.extend_from_slice(b"\r\n");
    let s2 = chunk_sig(&s1, b"", false);
    wire.extend_from_slice(format!("0;chunk-signature={s2}\r\n").as_bytes());
    let trailer = b"x-amz-checksum-crc32c:AAECAw==\n";
    let ts = chunk_sig(&s2, trailer, true);
    wire.extend_from_slice(b"x-amz-checksum-crc32c:AAECAw==\n\r\n");
    wire.extend_from_slice(format!("x-amz-trailer-signature:{ts}\r\n\r\n").as_bytes());
    let (got, err) = drain(&mut signed_reader(wire.clone(), Some(t.clone())), 5).await;
    assert_eq!((got, err), (data.to_vec(), None));
    assert_eq!(t.lock().unwrap().Get("x-amz-checksum-crc32c"), "AAECAw==");
    // a wrong trailer signature is rejected
    let t = want_trailers(&["x-amz-checksum-crc32c"]);
    let bad = String::from_utf8(wire).unwrap().replace(&ts, &"0".repeat(64)).into_bytes();
    let (got, err) = drain(&mut signed_reader(bad, Some(t)), 5).await;
    assert_eq!(got, data.to_vec());
    assert!(err.is_some());
}
