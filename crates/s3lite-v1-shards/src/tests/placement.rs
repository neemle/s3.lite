use crate::V1Shards;
use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{SetHash, SetPlacement, ShardError};

fn counting_deployment() -> [u8; 16] {
    std::array::from_fn(|i| i as u8)
}

fn set_of(hash: SetHash, name: &[u8], sets: usize) -> Result<usize, ShardError> {
    let placement = SetPlacement {
        hash,
        deployment: counting_deployment(),
        sets,
    };
    V1Shards.set_of(name, &placement)
}

/// The published SipHash-2-4 vector: key 00..0f, message 00..0e.
#[test]
fn the_keyed_set_hash_is_siphash_over_the_name() {
    let name: Vec<u8> = (0..15).collect();
    let published: u64 = 0xa129_ca61_49be_45e5;
    for sets in [1, 2, 16, 1000] {
        assert_eq!(
            set_of(SetHash::SipHash, &name, sets),
            Ok((published % sets as u64) as usize)
        );
    }
}

/// The published CRC-32 (IEEE) check value of "123456789".
#[test]
fn the_older_set_hash_is_crc32_over_the_name() {
    for sets in [1, 2, 16, 1000] {
        assert_eq!(set_of(SetHash::Crc32, b"123456789", sets), Ok(0xcbf4_3926_usize % sets));
    }
}

#[test]
fn a_pool_without_sets_holds_nothing() {
    for hash in [SetHash::SipHash, SetHash::Crc32] {
        assert_eq!(
            set_of(hash, b"name", 0),
            Err(ShardError::Invalid("a pool without sets"))
        );
    }
}

fn distribution(bucket: &str, name: &str, drives: usize) -> Vec<u8> {
    V1Shards
        .distribution(bucket, name.as_bytes(), drives)
        .expect("valid set size")
}

/// The `EcDist` recorded in tracked sample volumes (`tests/fixtures`).
#[test]
fn the_distribution_is_the_one_the_sample_volumes_record() {
    let recorded: [(&str, &str, &[u8]); 9] = [
        ("bucket", "2", &[5, 6, 7, 8, 9, 10, 11, 12, 1, 2, 3, 4]),
        ("data1", "a/one.txt", &[2, 3, 4, 1]),
        ("data1", "big/multi.bin", &[2, 3, 4, 1]),
        ("data1", "gone.txt", &[4, 1, 2, 3]),
        ("data1", "public/hello.txt", &[1, 2, 3, 4]),
        ("data1", "upload/seed.txt", &[3, 4, 1, 2]),
        ("data1", "ver.txt", &[2, 3, 4, 1]),
        ("plain", "folder__XLDIR__", &[3, 4, 1, 2]),
        ("plain", "uni/ünï/コード/файл.txt", &[4, 1, 2, 3]),
    ];
    for (bucket, name, expected) in recorded {
        assert_eq!(distribution(bucket, name, expected.len()), expected, "{bucket}/{name}");
    }
}

#[test]
fn the_distribution_of_every_set_size_is_a_permutation() {
    for drives in 1..=16 {
        let mut shards = distribution("bucket", "name", drives);
        shards.sort_unstable();
        assert_eq!(shards, (1..=drives as u8).collect::<Vec<_>>());
    }
}

/// The shard numbers of a set of any size: they run on from the CRC-32 of the path.
fn rotation(path: &str, drives: usize) -> Vec<u8> {
    let start = crc32fast::hash(path.as_bytes()) as usize % drives;
    (1..=drives).map(|i| 1 + ((start + i) % drives) as u8).collect()
}

/// The configuration keeps sets at 16 drives; the distribution itself takes what a shard number can name, and a set
/// without drives has none.
#[test]
fn a_set_holds_one_to_sixteen_drives() {
    for drives in [1, 16, 17, 255] {
        let expected = rotation("bucket/name", drives);
        assert_eq!(distribution("bucket", "name", drives), expected, "{drives}");
    }
    assert_eq!(V1Shards.distribution("bucket", b"name", 0), Ok(Vec::new()));
    let refused = V1Shards.distribution("bucket", b"name", 256);
    assert_eq!(refused, Err(ShardError::Invalid("more drives than a shard number can name")));
}

/// The path is cleaned, but a name that ends in a slash keeps it.
#[test]
fn the_distribution_key_is_the_joined_path_cleaned() {
    let spellings = ["a//b", "a/./b", "a/x/../b", "/a/b"];
    for drives in 1..=16 {
        for name in spellings {
            assert_eq!(
                distribution("bucket", name, drives),
                distribution("bucket", "a/b", drives),
                "{name}"
            );
        }
        let slashed = rotation("bucket/a/b/", drives);
        assert_eq!(distribution("bucket", "a/x/../b/", drives), slashed, "{drives}");
    }
}

/// Dots that lead out of the path have nothing to take back and stay.
#[test]
fn leading_double_dots_stay_in_the_distribution_key() {
    for drives in 1..=16 {
        assert_eq!(
            distribution("b", "../../../x", drives),
            distribution("..", "../x", drives)
        );
    }
}
