//! Which peer state a setup follows, and when a peer still agrees with it about the ILM expiry rule.
use super::*;
use crate::admin_types;
use s3lite_time::Timestamp;

fn peer(deployment_id: &str, replicate_ilm_expiry: bool) -> admin_types::PeerInfo {
    admin_types::PeerInfo { deployment_id: deployment_id.into(), name: deployment_id.into(), replicate_ilm_expiry, ..Default::default() }
}

fn state(updated_at: Timestamp, peers: &[(&str, bool)]) -> admin_types::SRStateInfo {
    let mut info = admin_types::SRStateInfo { updated_at, ..Default::default() };
    for (deployment_id, replicate_ilm_expiry) in peers {
        info.peers.insert((*deployment_id).to_string(), peer(*deployment_id, *replicate_ilm_expiry));
    }
    info
}

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

#[test]
fn the_state_updated_last_names_the_peers_the_setup_follows() {
    assert!(LatestPeerState::pick(&HashMap::new()).deployment_id.is_empty(), "no stored state leaves no peer to follow");

    let older = state(at(1_700_000_000), &[("alpha", true)]);
    let newer = state(at(1_700_001_000), &[("beta", false)]);
    let mut states = HashMap::new();
    states.insert("alpha".to_string(), older.clone());
    states.insert("beta".to_string(), newer.clone());

    let latest = LatestPeerState::pick(&states);
    assert_eq!(latest.deployment_id, "beta", "the state written last is the one the setup follows");
    assert_eq!(latest.updated_at, newer.updated_at);
    assert_eq!(latest.peers.len(), 1, "only the peers of that state are carried forward");
    assert!(!latest.peers["beta"].replicate_ilm_expiry, "the flags of the winning state are the ones kept");

    let mut single = HashMap::new();
    single.insert("alpha".to_string(), older.clone());
    assert_eq!(LatestPeerState::pick(&single).deployment_id, "alpha", "a single state is the latest one even before it was ever updated");

    let mut stale = HashMap::new();
    stale.insert("gamma".to_string(), state(Timestamp::default(), &[("gamma", true)]));
    stale.insert("alpha".to_string(), older);
    assert_eq!(LatestPeerState::pick(&stale).deployment_id, "alpha", "a state without a time stamp never displaces one that has been updated");
}

#[test]
fn a_peer_that_changes_the_expiry_rule_stops_matching_the_latest_state() {
    let latest = LatestPeerState::pick(&HashMap::from([("alpha".to_string(), state(at(1_700_000_000), &[("alpha", true), ("beta", false)]))]));

    assert!(latest.has_same_ilm_expiry_flags(&state(at(1_700_000_000), &[("alpha", true), ("beta", false)])), "every peer still carries the flag of the latest state");
    assert!(!latest.has_same_ilm_expiry_flags(&state(at(1_700_000_000), &[("alpha", false), ("beta", false)])), "one peer turned the expiry rule off");
    assert!(!latest.has_same_ilm_expiry_flags(&state(at(1_700_000_000), &[("alpha", true)])), "a peer the state no longer holds cannot agree with it");
    assert!(LatestPeerState::default().has_same_ilm_expiry_flags(&state(at(1_700_000_000), &[("alpha", true)])), "with no peers of its own there is nothing to disagree about");
}