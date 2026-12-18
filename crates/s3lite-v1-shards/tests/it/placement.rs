use s3lite_ports::ports::shards::ShardFormat;
use s3lite_stored_model::{SetHash, SetPlacement, ShardError};
use s3lite_v1_shards::V1Shards;

fn set_of(hash: SetHash, name: &[u8], sets: usize) -> Result<usize, ShardError> {
    let deployment = std::array::from_fn(|i| i as u8);
    V1Shards.set_of(name, &SetPlacement { hash, deployment, sets })
}

/// The published SipHash-2-4 vector: key 00..0f, message 00..0e.
#[test]
fn the_keyed_set_hash_is_siphash_of_the_name_under_the_deployment_id() {
    let name: Vec<u8> = (0..15).collect();
    let published: u64 = 0xa129_ca61_49be_45e5;
    for sets in [1, 2, 16, 1000] {
        assert_eq!(set_of(SetHash::SipHash, &name, sets), Ok((published % sets as u64) as usize));
    }
}

/// The published CRC-32 check value of "123456789".
#[test]
fn the_older_set_hash_is_crc32_of_the_name() {
    for sets in [1, 2, 16, 1000] {
        assert_eq!(set_of(SetHash::Crc32, b"123456789", sets), Ok(0xcbf4_3926_usize % sets));
    }
}

#[test]
fn a_pool_without_sets_holds_nothing() {
    for hash in [SetHash::SipHash, SetHash::Crc32] {
        assert_eq!(set_of(hash, b"name", 0), Err(ShardError::Invalid("a pool without sets")));
    }
}

fn distribution(bucket: &str, name: &str, drives: usize) -> Vec<u8> {
    V1Shards::default().distribution(bucket, name.as_bytes(), drives).expect("valid set size")
}

/// Distributions recorded on the drives of the sample volumes.
#[test]
fn the_distribution_is_the_one_the_sample_volumes_record() {
    let recorded: [(&str, &str, &[u8]); 4] = [
        ("bucket", "2", &[5, 6, 7, 8, 9, 10, 11, 12, 1, 2, 3, 4]),
        ("data1", "gone.txt", &[4, 1, 2, 3]),
        ("data1", "public/hello.txt", &[1, 2, 3, 4]),
        ("plain", "uni/ünï/コード/файл.txt", &[4, 1, 2, 3]),
    ];
    for (bucket, name, expected) in recorded {
        assert_eq!(distribution(bucket, name, expected.len()), expected, "{bucket}/{name}");
    }
}

#[test]
fn the_distribution_of_every_set_size_numbers_each_shard_once() {
    for drives in 1..=16 {
        let mut shards = distribution("bucket", "name", drives);
        shards.sort_unstable();
        assert_eq!(shards, (1..=drives as u8).collect::<Vec<_>>());
    }
}

/// The shard numbers run on from the CRC-32 of "bucket/name" (0xeefbe41f), also in a set of more than 16 drives; a
/// set without drives has none, and a shard number cannot name more than 255 drives.
#[test]
fn a_set_of_any_size_a_shard_number_can_name_is_distributed() {
    assert_eq!(V1Shards.distribution("bucket", b"name", 17), Ok((2..=17).chain([1]).collect()));
    assert_eq!(V1Shards.distribution("bucket", b"name", 255), Ok((240..=255).chain(1..=239).collect()));
    assert_eq!(V1Shards.distribution("bucket", b"name", 0), Ok(Vec::new()));
    for drives in [256, 1000] {
        let refused = V1Shards.distribution("bucket", b"name", drives);
        assert_eq!(refused, Err(ShardError::Invalid("more drives than a shard number can name")));
    }
}

#[test]
fn spellings_of_one_path_share_a_distribution() {
    for name in ["a//b", "a/./b", "a/x/../b", "/a/b"] {
        for drives in 1..=16 {
            assert_eq!(distribution("bucket", name, drives), distribution("bucket", "a/b", drives), "{name}");
        }
    }
}

/// A name that ends in a slash keeps it in the path that is hashed: CRC-32 of "bucket/a/b/" is 0xdd0de0c2 and of
/// "bucket/a/b" 0x0ff67b66.
#[test]
fn a_trailing_slash_is_part_of_the_distribution_path() {
    for name in ["a/b/", "a//b/", "a/x/../b/"] {
        assert_eq!(distribution("bucket", name, 3), [3, 1, 2], "{name}");
        assert_eq!(distribution("bucket", name, 16), (4..=16).chain(1..=3).collect::<Vec<u8>>(), "{name}");
    }
    assert_eq!(distribution("bucket", "a/b", 3), [2, 3, 1]);
    assert_eq!(distribution("bucket", "a/b", 16), (8..=16).chain(1..=7).collect::<Vec<u8>>());
}

#[test]
fn double_dots_that_lead_out_of_the_path_stay_in_it() {
    for drives in 1..=16 {
        assert_eq!(distribution("b", "../../../x", drives), distribution("..", "../x", drives));
    }
}

#[test]
fn the_format_is_a_plain_value() {
    let format = V1Shards;
    let copy = Clone::clone(&format);
    assert_eq!(format!("{copy:?}"), "V1Shards");
}
