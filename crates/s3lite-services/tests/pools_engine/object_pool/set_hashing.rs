//! Which erasure set an object name belongs to: the distribution algorithms of the format.
use crate::env::*;

fn deployment_id() -> [u8; 16] {
    std::array::from_fn(|index| index as u8)
}

/// The set the running server picks for `name` under `algorithm`, asked of the format the object layer is given.
fn hash_key(algorithm: &str, name: &str, cardinality: i32, deployment: [u8; 16]) -> i32 {
    static FORMAT: std::sync::OnceLock<std::sync::Arc<dyn s3lite_ports::ports::shards::ShardFormat>> = std::sync::OnceLock::new();
    let format = FORMAT.get_or_init(|| ObjectLayerDeps::standalone().shard_format.clone());
    set_index(format.as_ref(), algorithm, name, cardinality, deployment)
}

fn sip_hash_mod(name: &str, cardinality: i32, deployment: [u8; 16]) -> i32 {
    hash_key(FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3, name, cardinality, deployment)
}

fn crc_hash_mod(name: &str, cardinality: i32) -> i32 {
    hash_key(FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1, name, cardinality, deployment_id())
}

#[test]
fn siphash_places_a_name_by_the_deployment_id() {
    // computed with an independent SipHash-2-4 (checked against its reference vector)
    let expected = [("object", 2, 1), ("object", 3, 2), ("object", 16, 7), ("bucket/a", 2, 0), ("bucket/a", 3, 1), ("bucket/a", 16, 12), ("photos/cat.jpg", 16, 4), ("", 3, 0), ("", 16, 1)];
    for (name, cardinality, set) in expected {
        assert_eq!(sip_hash_mod(name, cardinality, deployment_id()), set, "{name:?} over {cardinality}");
    }
    assert_ne!((0..32).map(|index| sip_hash_mod(&format!("key-{index}"), 16, deployment_id())).collect::<Vec<_>>(), (0..32).map(|index| sip_hash_mod(&format!("key-{index}"), 16, [7; 16])).collect::<Vec<_>>(), "another deployment places the names elsewhere");
}

#[test]
fn the_legacy_algorithm_places_a_name_by_its_crc() {
    let expected = [("object", 2, 0), ("object", 3, 1), ("object", 16, 12), ("bucket/a", 2, 1), ("bucket/a", 16, 5), ("photos/cat.jpg", 3, 2), ("", 16, 0)];
    for (name, cardinality, set) in expected {
        assert_eq!(crc_hash_mod(name, cardinality), set, "{name:?} over {cardinality}");
    }
}

#[test]
fn no_set_exists_for_no_sets_or_an_unknown_algorithm() {
    for cardinality in [0, -3] {
        assert_eq!(sip_hash_mod("object", cardinality, deployment_id()), -1);
        assert_eq!(crc_hash_mod("object", cardinality), -1);
    }
    assert_eq!(hash_key("NO-SUCH-ALGORITHM", "object", 16, deployment_id()), -1);
}

#[test]
fn the_algorithm_of_the_format_decides_the_function() {
    assert_eq!(hash_key(FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1, "object", 16, deployment_id()), 12);
    for algorithm in [FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2, FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3] {
        assert_eq!(hash_key(algorithm, "object", 16, deployment_id()), 7);
    }
}
