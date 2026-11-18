//! The tier configuration as it is stored in tier-config.bin: a map of the tiers by name.
use super::*;
use crate::admin_types::{self, TierConfig, TierS3};
use crate::cmd::AppState;

fn manager() -> TierConfigMgr {
    new_tier_config_mgr(Box::leak(Box::new(AppState::new())))
}

fn s3_tier(name: &str) -> TierConfig {
    TierConfig {
        version: admin_types::TIER_CONFIG_VER.to_string(),
        type_: admin_types::S3,
        name: name.to_string(),
        s3: Some(TierS3 { name: name.to_string(), endpoint: "http://remote:9000".to_string(), access_key: "access".to_string(), secret_key: "secret".to_string(), bucket: "cold".to_string(), ..Default::default() }),
        ..Default::default()
    }
}

#[test]
fn the_tiers_survive_the_trip_with_their_secrets() {
    let original = manager();
    original.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    original.tiers.write().insert("WARM".to_string(), s3_tier("WARM"));
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    let back = manager();
    back.tiers.write().insert("STALE".to_string(), s3_tier("STALE"));
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    let tiers = back.tiers.read();
    assert_eq!(tiers.keys().cloned().collect::<std::collections::BTreeSet<_>>(), ["COLD", "WARM"].map(String::from).into_iter().collect());
    assert_eq!(tiers["COLD"].s3.as_ref().unwrap().secret_key, "secret");
}

#[test]
fn unknown_fields_are_read_past() {
    let original = manager();
    original.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let known = original.marshal_msg(Vec::new()).unwrap();
    let mut bytes = msgp::append_map_header(Vec::new(), 2);
    bytes = msgp::append_string(bytes, "Future");
    bytes = msgp::append_int64(bytes, 1);
    bytes.extend_from_slice(&known[1..]);
    let back = manager();
    assert!(back.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(back.tiers.read().len(), 1);
}

#[test]
fn damaged_input_is_reported() {
    let original = manager();
    original.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let bytes = original.marshal_msg(Vec::new()).unwrap();
    for cut in [0, 1, 4, 10, bytes.len() / 2, bytes.len() - 1] {
        assert!(manager().unmarshal_msg(&bytes[..cut]).is_err(), "cut at {cut}");
    }
    let skipped = msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Other");
    assert!(manager().unmarshal_msg(&skipped).is_err(), "a field without value");
    let nameless = msgp::append_map_header(msgp::append_string(msgp::append_map_header(Vec::new(), 1), "Tiers"), 1);
    assert!(manager().unmarshal_msg(&nameless).is_err(), "a tier without name");
}
