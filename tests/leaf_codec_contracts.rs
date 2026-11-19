//! Contract tests for the leaf-crate swaps of the Go-stdlib shim rewrite (W1 lane B): the hash and codec crates the
//! server now uses directly must keep producing the exact bytes the on-disk and wire formats were written with.
//! Known-answer vectors come from the algorithm specifications (RFC 7693 for BLAKE2b, RFC 1321 for MD5, the xxHash
//! reference for XXH3) and from the bitrot self test of the Go server (cmd/bitrot.go).
use std::io::{Read, Write};

use s3lite_kernel::domain::kernel::hostaddr::is_domain_name;
use s3lite_types::cmd::*;
use s3lite_types::reloc::erasure::*;
use s3lite_kernel::domain::kernel::pathjoin::*;

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|x| format!("{x:02x}")).collect()
}

fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

/// The loop of bitrotSelfTest: hash a growing message, feed every sum back in, return the final sum.
fn self_test_sum(algo: BitrotAlgorithm) -> Vec<u8> {
    let mut hash = algo.new();
    let mut message: Vec<u8> = Vec::new();
    let mut sum: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < hash.size() * hash.block_size() {
        let _ = hash.write_from(&message);
        sum = hash.sum(&sum[..0]);
        message.extend_from_slice(&sum);
        hash.reset();
        i += hash.size();
    }
    sum
}

#[test]
fn bitrot_algorithms_reproduce_the_go_self_test_checksums() {
    let want = [
        (SHA256, "a7677ff19e0182e4d52e3a3db727804abc82a5818749336369552e54b838b004"),
        (
            BLAKE2B512,
            "e519b7d84b1c3c917985f544773a35cf265dcab10948be3550320d156bab612124a5ae2ae5a8c73c0eea360f68b0e28136f26e858756dbfe7375a7389f26c669",
        ),
        (HIGHWAY_HASH256, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313"),
        (HIGHWAY_HASH256_S, "39c0407ed3f01b18d22c85db4aeff11e060ca5f43131b0126731ca197cd42313"),
    ];
    for (algo, hex) in want {
        assert_eq!(self_test_sum(algo), from_hex(hex), "bitrot algorithm {algo}");
    }
}

#[test]
fn blake2b512_matches_the_rfc7693_vector_and_streams() {
    let want = "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923";
    let mut blake2_b512 = BLAKE2B512.new();
    assert_eq!((blake2_b512.size(), blake2_b512.block_size()), (64, 128));
    blake2_b512.write_from(b"a").unwrap();
    blake2_b512.write_from(b"bc").unwrap();
    assert_eq!(hex_of(&blake2_b512.sum(&[])), want);
    // Sum does not disturb the state and appends to the given prefix.
    assert_eq!(hex_of(&blake2_b512.sum(b"x")[1..]), want);
    blake2_b512.reset();
    blake2_b512.write_from(b"abc").unwrap();
    assert_eq!(hex_of(&blake2_b512.sum(&[])), want);
}

#[test]
fn highwayhash256_is_keyed_streaming_and_little_endian() {
    let one_shot = {
        let mut hasher = HIGHWAY_HASH256.new();
        hasher.write_from(b"the quick brown fox jumps over the lazy dog").unwrap();
        hasher.sum(&[])
    };
    let mut hasher = HIGHWAY_HASH256_S.new();
    assert_eq!((hasher.size(), hasher.block_size()), (32, 32));
    for chunk in b"the quick brown fox jumps over the lazy dog".chunks(5) {
        hasher.write_from(chunk).unwrap();
    }
    assert_eq!(hasher.sum(&[]), one_shot);
    assert_eq!(one_shot.len(), 32);
    // The same data under the raw crate with the bitrot key gives the same four little endian words.
    let mut key = [0u64; 4];
    for (w, key_chunk) in key.iter_mut().zip(MAGIC_HIGHWAY_HASH256_KEY.chunks_exact(8)) {
        *w = u64::from_le_bytes(key_chunk.try_into().unwrap());
    }
    let words = highway::HighwayHash::hash256(highway::HighwayHasher::new(highway::Key(key)), b"the quick brown fox jumps over the lazy dog");
    let mut want = Vec::new();
    for w in words {
        want.extend_from_slice(&w.to_le_bytes());
    }
    assert_eq!(one_shot, want);
}

#[test]
fn md5_gives_the_rfc1321_etag_bytes() {
    use md5::{Digest, Md5};
    assert_eq!(hex_of(&Md5::digest(b"")), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(hex_of(&Md5::digest(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
    let mut test_md5 = Md5::new();
    test_md5.update(b"message ");
    test_md5.update(b"digest");
    assert_eq!(hex_of(&test_md5.finalize()), "f96b697d7cb7938d525a2f31aaf161d0");
}

#[test]
fn xxh3_matches_the_reference_answers() {
    assert_eq!(xxhash_rust::xxh3::xxh3_64(b""), 0x2D06800538D394C2);
    assert_eq!(xxhash_rust::xxh3::xxh3_128(b""), 0x99aa06d3014798d86001c324468d497f);
    // streaming equals one shot across the 240 byte boundary where XXH3 changes its code path
    let data: Vec<u8> = (0..1000u32).map(|i| (i * 31 % 251) as u8).collect();
    for len in [0usize, 1, 3, 4, 8, 9, 16, 17, 128, 129, 240, 241, 1000] {
        let mut test_xxh3 = xxhash_rust::xxh3::Xxh3::new();
        test_xxh3.update(&data[..len / 2]);
        test_xxh3.update(&data[len / 2..len]);
        assert_eq!(test_xxh3.digest(), xxhash_rust::xxh3::xxh3_64(&data[..len]), "len {len}");
    }
}

#[test]
fn gzip_frames_decode_and_round_trip() {
    let want = b"hello s3.lite compression contract";
    // produced by zlib with mtime 0 (the standard gzip container)
    let frame = from_hex("1f8b08000000000002ffcb48cdc9c9572836d6cbc92c495548cecf2d284a2d2ececccf03b2f34a8a12934b00c68e8be222000000");
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(&frame[..]).read_to_end(&mut out).unwrap();
    assert_eq!(out, want);

    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(want).unwrap();
    let packed = enc.finish().unwrap();
    assert_eq!(&packed[..2], &[0x1f, 0x8b]);
    let mut back = Vec::new();
    flate2::read::GzDecoder::new(&packed[..]).read_to_end(&mut back).unwrap();
    assert_eq!(back, want);
}

#[test]
fn bzip2_frames_decode_including_concatenated_streams() {
    let want = b"hello s3.lite compression contract";
    // produced by libbz2 (the standard bzip2 container)
    let frame = from_hex("425a6839314159265359c57ace330000061980400108002a67dc002000314c001342991a64f2988c0b557311676ad24a8ca7a52a2e475defe2ee48a70a1218af59c660");
    let mut out = Vec::new();
    bzip2::read::MultiBzDecoder::new(&frame[..]).read_to_end(&mut out).unwrap();
    assert_eq!(out, want);

    let twice = [frame.clone(), frame].concat();
    let mut both = Vec::new();
    bzip2::read::MultiBzDecoder::new(&twice[..]).read_to_end(&mut both).unwrap();
    assert_eq!(both, [&want[..], &want[..]].concat());

    let mut enc = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    enc.write_all(want).unwrap();
    let packed = enc.finish().unwrap();
    assert_eq!(&packed[..3], b"BZh");
    let mut back = Vec::new();
    bzip2::read::BzDecoder::new(&packed[..]).read_to_end(&mut back).unwrap();
    assert_eq!(back, want);
}

#[test]
fn zstd_frames_round_trip_with_the_standard_magic() {
    let want: Vec<u8> = (0..70_000u32).map(|i| (i % 97) as u8).collect();
    let packed = zstd::stream::encode_all(&want[..], 3).unwrap();
    assert_eq!(&packed[..4], &[0x28, 0xb5, 0x2f, 0xfd]);
    let mut back = Vec::new();
    zstd::stream::read::Decoder::new(&packed[..]).unwrap().read_to_end(&mut back).unwrap();
    assert_eq!(back, want);
    // concatenated frames decode as one stream, like the Go decoder does
    let both = [packed.clone(), packed].concat();
    let mut twice = Vec::new();
    zstd::stream::read::Decoder::new(&both[..]).unwrap().read_to_end(&mut twice).unwrap();
    assert_eq!(twice, [want.clone(), want].concat());
}

#[test]
fn domain_names_follow_the_liberal_dns_rules() {
    assert!(is_domain_name("example.com"));
    assert!(is_domain_name("example.com."));
    assert!(is_domain_name("."));
    assert!(!is_domain_name("a..b"));
    assert!(!is_domain_name(&format!("{}.com", "a".repeat(64))));
    assert!(is_domain_name(&format!("{}.com", "a".repeat(63))));
    assert!(!is_domain_name(&vec!["abcdefgh"; 30].join(".")));
}

#[test]
fn path_join_matches_go_path_join_with_trailing_slash() {
    assert_eq!(path_join(&["a", "b"]), "a/b");
    assert_eq!(path_join(&["a", "b/"]), "a/b/");
    assert_eq!(path_join(&["a/", "/b"]), "a/b");
    assert_eq!(path_join(&["", "a"]), "a");
    assert_eq!(path_join(&["a", "", "b"]), "a/b");
    assert_eq!(path_join(&["a", "../b"]), "b");
}
