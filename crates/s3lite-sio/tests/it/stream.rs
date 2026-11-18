//! The secure-io/sio-go STREAM subset: `Algorithm`, `Stream`, `StreamReader`.
use crate::common::*;
use s3lite_sio::*;
use std::io::Read;

const NONCE: [u8; 8] = [100, 101, 102, 103, 104, 105, 106, 107];

fn run(alg: Algorithm, decrypt: bool, ad: Option<&[u8]>, nonce: &[u8], input: &[u8]) -> std::io::Result<Vec<u8>> {
    let stream = alg.stream(&key()).unwrap();
    let mut out = Vec::new();
    if decrypt {
        stream.decrypt_reader(Src::new(input), nonce, ad).read_to_end(&mut out)?;
    } else {
        stream.encrypt_reader(Src::new(input), nonce, ad).read_to_end(&mut out)?;
    }
    Ok(out)
}

fn seal_stream(alg: Algorithm, ad: Option<&[u8]>, input: &[u8]) -> Vec<u8> {
    run(alg, false, ad, &NONCE, input).unwrap()
}

#[test]
fn both_algorithms_round_trip_at_fragment_boundaries() {
    for alg in [AES_256_GCM, CHA_CHA20_POLY1305] {
        for n in [0usize, 1, 16383, 16384, 16385, 32768, 40000] {
            let plain = data(n);
            let ct = seal_stream(alg, Some(b"ad"), &plain);
            let fragments = n.div_ceil(16384).max(1);
            assert_eq!(ct.len(), n + 16 * fragments, "{alg} n={n}");
            assert_eq!(run(alg, true, Some(b"ad"), &NONCE, &ct).unwrap(), plain, "{alg} n={n}");
        }
    }
}

#[test]
fn associated_data_and_nonce_are_authenticated() {
    let ct = seal_stream(AES_256_GCM, Some(b"ad"), b"payload");
    for (ad, nonce) in [(Some(&b"other"[..]), &NONCE[..]), (None, &NONCE[..]), (Some(&b"ad"[..]), &[0u8; 8][..])] {
        let e = run(AES_256_GCM, true, ad, nonce, &ct).unwrap_err();
        assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::InvalidData, NOT_AUTHENTIC));
    }
    assert!(run(CHA_CHA20_POLY1305, true, Some(b"ad"), &NONCE, &ct).is_err(), "the algorithm is part of the key schedule");
}

#[test]
fn nonces_are_padded_or_cut_to_eight_bytes() {
    let ct = seal_stream(AES_256_GCM, None, b"x");
    let short = run(AES_256_GCM, false, None, &[100, 101, 102, 103, 104, 105, 106, 107], b"x").unwrap();
    assert_eq!(ct, short);
    let padded = run(AES_256_GCM, false, None, &[1, 2, 3], b"x").unwrap();
    assert_eq!(padded, run(AES_256_GCM, false, None, &[1, 2, 3, 0, 0, 0, 0, 0], b"x").unwrap());
    let long = run(AES_256_GCM, false, None, &[100, 101, 102, 103, 104, 105, 106, 107, 108, 109], b"x").unwrap();
    assert_eq!(ct, long);
}

#[test]
fn tampered_truncated_and_reordered_streams_are_rejected() {
    let plain = data(40000);
    let ct = seal_stream(AES_256_GCM, None, &plain);
    let frag = 16384 + 16;
    let mut flipped = ct.clone();
    flipped[100] ^= 1;
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("bit flip", flipped),
        ("empty", Vec::new()),
        ("shorter than a tag", ct[..5].to_vec()),
        ("cut at a fragment boundary", ct[..frag].to_vec()),
        ("cut in the last fragment", ct[..ct.len() - 1].to_vec()),
        ("first fragment dropped", ct[frag..].to_vec()),
        ("fragments swapped", [&ct[frag..2 * frag], &ct[..frag], &ct[2 * frag..]].concat()),
    ];
    for (name, bad) in cases {
        let e = run(AES_256_GCM, true, None, &NONCE, &bad).expect_err(name);
        assert_eq!(io_root(&e), NOT_AUTHENTIC, "{name}");
    }
}

#[test]
fn a_failing_source_is_reported_and_the_error_is_sticky() {
    let stream = AES_256_GCM.stream(&key()).unwrap();
    let mut r = stream.encrypt_reader(Src::failing(&data(100)), &NONCE, None);
    for _ in 0..2 {
        let e = r.read(&mut [0u8; 32]).unwrap_err();
        assert_eq!((e.kind(), io_root(&e)), (std::io::ErrorKind::InvalidData, SioError("sio: read error")));
    }
}

#[test]
fn reading_in_small_pieces_returns_the_same_bytes() {
    let stream = AES_256_GCM.stream(&key()).unwrap();
    let plain = data(20000);
    let mut r = stream.encrypt_reader(Src::new(&plain), &NONCE, None);
    let (mut got, mut buffer) = (Vec::new(), [0u8; 13]);
    loop {
        match r.read(&mut buffer).unwrap() {
            0 => break,
            n => got.extend_from_slice(&buffer[..n]),
        }
    }
    assert_eq!(got, seal_stream(AES_256_GCM, None, &plain));
    assert_eq!(r.read(&mut buffer).unwrap(), 0, "end of stream repeats");
}

#[test]
fn stream_parameters_are_those_of_sio_go() {
    let s = CHA_CHA20_POLY1305.stream(&key()).unwrap();
    assert_eq!((s.nonce_size(), s.overhead(), s.buf_size()), (8, 16, DEFAULT_BUF_SIZE));
}

#[test]
fn a_key_of_the_wrong_size_is_rejected() {
    for n in [0usize, 16, 31, 33] {
        for alg in [AES_256_GCM, CHA_CHA20_POLY1305] {
            let e = alg.stream(&vec![0u8; n]).err().expect("invalid key size");
            assert_eq!(root(&e), ERR_INVALID_KEY_SIZE);
        }
    }
}

#[test]
fn algorithm_names_and_serde_forms() {
    assert_eq!(AES_256_GCM.to_string(), "AES-256-GCM");
    assert_eq!(CHA_CHA20_POLY1305.to_string(), "ChaCha20Poly1305");
}

#[test]
fn algorithms_serialize_as_their_name_and_parse_the_go_spellings() {
    assert_eq!(serde_json::to_string(&AES_256_GCM).unwrap(), "\"AES-256-GCM\"");
    assert_eq!(serde_json::to_string(&CHA_CHA20_POLY1305).unwrap(), "\"ChaCha20Poly1305\"");
    let parse = |s: &str| serde_json::from_str::<Algorithm>(&format!("\"{s}\""));
    for s in ["AES-256-GCM", "AES_256_GCM"] {
        assert_eq!(parse(s).unwrap(), AES_256_GCM);
    }
    for s in ["ChaCha20Poly1305", "CHACHA20_POLY1305", "ChaCha20-Poly1305"] {
        assert_eq!(parse(s).unwrap(), CHA_CHA20_POLY1305);
    }
    let e = parse("rot13").unwrap_err().to_string();
    assert!(e.contains("sio: unknown algorithm 'rot13'"), "{e}");
    assert!(serde_json::from_str::<Algorithm>("7").is_err());
}
