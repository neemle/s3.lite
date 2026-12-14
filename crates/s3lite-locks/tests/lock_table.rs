//! The parts of the lock table that stand on their own: the listing source, the expiry of entries that were not refreshed,
//! the statistics, the uid index and the wire form of the entries.
mod common;

use common::{args, locker, token, LISTING_READ};
use s3lite_grid::internal::grid::RoundTripper;
use s3lite_locks::{
    is_listing_read_holder, is_listing_read_lock, is_write_lock, local_lock_map_marshal_msg, local_lock_map_unmarshal_msg,
    now_nanos, LocalLockMap, LocalLockerState, LockRequesterInfo, LockStats, UidIndex,
};
use std::time::Duration;

fn holder(source: &str, writer: bool) -> LockRequesterInfo {
    LockRequesterInfo { source: source.to_string(), writer, ..Default::default() }
}

fn entry(name: &str) -> LockRequesterInfo {
    LockRequesterInfo {
        name: name.to_string(),
        writer: true,
        uid: "uid".to_string(),
        timestamp: 11,
        time_last_refresh: 12,
        source: "source".to_string(),
        group: true,
        owner: "owner".to_string(),
        quorum: 3,
    }
}

#[test]
fn only_the_source_of_a_listing_read_counts_as_one() {
    assert!(is_listing_read_holder(&holder(LISTING_READ, false)));
    assert!(!is_listing_read_holder(&holder(LISTING_READ, true)), "a writer");
    assert!(!is_listing_read_holder(&holder("short", false)));
    let other_file = LISTING_READ.replace("metacache", "somecache");
    let other_function = LISTING_READ.replace("listingRLock", "listingWLock");
    let zero_line = LISTING_READ.replace(":42:", ":042:");
    let no_number = LISTING_READ.replace(":42:", ":x2:");
    for source in [other_file, other_function, zero_line, no_number] {
        assert!(!is_listing_read_holder(&holder(&source, false)), "{source}");
    }
    assert!(!is_listing_read_lock(&[holder(LISTING_READ, false), holder("short", false)]));
}

#[test]
fn a_write_lock_is_a_single_writer() {
    assert!(is_write_lock(&[holder("", true)]));
    assert!(!is_write_lock(&[holder("", false)]));
    assert!(!is_write_lock(&[holder("", true), holder("", true)]));
    assert!(now_nanos() > 0);
}

#[tokio::test]
async fn entries_that_were_not_refreshed_expire_and_the_rest_are_counted() {
    let locker = locker();
    assert!(locker.stats().last_cleanup.is_none());
    for (uid, resource) in [("stale-reader", "shared"), ("fresh-reader", "shared"), ("stale-writer", "gone")] {
        let request = args(uid, &[resource]);
        let taken = match resource {
            "shared" => locker.r_lock(token(), request).await,
            _ => locker.lock_exclusive(token(), request).await,
        };
        assert!(taken.unwrap());
    }
    assert!(locker.lock_exclusive(token(), args("fresh-writer", &["kept"])).await.unwrap());
    for holders in locker.get_mutex().lock_map.values_mut() {
        for held in holders.iter_mut().filter(|held| held.uid.starts_with("stale")) {
            held.time_last_refresh = 0;
        }
    }
    locker.expire_old_locks(Duration::from_secs(3600));
    let stats = locker.stats();
    assert_eq!((stats.total, stats.reads, stats.writes, stats.lock_queue), (2, 1, 1, 0));
    assert!(stats.last_cleanup.is_some());
    assert!(!locker.refresh(token(), args("stale-writer", &[])).await.unwrap(), "the index forgot it");
    assert!(locker.refresh(token(), args("fresh-reader", &[])).await.unwrap());
}

#[test]
fn a_new_state_grants_and_releases_on_its_own() {
    let mut state = LocalLockerState::with_capacity(4);
    assert!(state.can_take_lock(&["key".to_string()]));
    assert!(state.grant_read_lock("key", &args("a", &["key"])));
    assert!(state.refresh("a"));
    assert!(!state.refresh("b"));
    state.force_unlock_resources(&["key".to_string()]);
    assert!(state.lock_map.is_empty() && state.uid_index.resources_of("a").is_none());
    state.grant_write_lock(&args("w", &["key"]));
    assert!(!state.grant_read_lock("key", &args("a", &["key"])));
}

#[test]
fn the_uid_index_forgets_a_uid_without_resources() {
    let mut index = UidIndex::with_capacity(2);
    index.add("uid", "one");
    index.add("uid", "two");
    index.remove("uid", "one");
    assert_eq!(index.resources_of("uid").unwrap(), &["two".to_string()]);
    index.remove("never", "one");
    assert!(index.resources_of("never").is_none());
    assert_eq!(index.take("uid").unwrap(), ["two".to_string()]);
    assert!(index.take("uid").is_none());
}

#[test]
fn a_lock_map_survives_its_wire_form() {
    let map = LocalLockMap::from([("key".to_string(), vec![entry("key")])]);
    let bytes = local_lock_map_marshal_msg(&map, Vec::new()).unwrap();
    let mut decoded = LocalLockMap::new();
    assert!(local_lock_map_unmarshal_msg(&mut decoded, &bytes).unwrap().is_empty());
    assert_eq!(format!("{decoded:?}"), format!("{map:?}"));
    let error = local_lock_map_unmarshal_msg(&mut LocalLockMap::new(), &bytes[..bytes.len() - 1]).unwrap_err();
    assert!(format!("{error:#}").contains("localLockMap"), "{error:#}");
}

#[test]
fn an_entry_and_the_statistics_survive_their_wire_form() {
    let bytes = RoundTripper::marshal_msg(&entry("key"), Vec::new()).unwrap();
    let mut decoded = LockRequesterInfo::default();
    assert!(RoundTripper::unmarshal_msg(&mut decoded, &bytes).unwrap().is_empty());
    assert_eq!(format!("{decoded:?}"), format!("{:?}", entry("key")));
    assert_eq!(RoundTripper::msgsize(&decoded), 0);

    for cleanup in [None, Some(s3lite_time::Timestamp::now())] {
        let stats = LockStats { total: 1, writes: 2, reads: 3, lock_queue: 4, locks_abandoned: 5, last_cleanup: cleanup };
        let bytes = stats.marshal_msg(Vec::new()).unwrap();
        let mut decoded = LockStats::default();
        assert!(decoded.unmarshal_msg(&bytes).unwrap().is_empty());
        assert_eq!(decoded.marshal_msg(Vec::new()).unwrap(), bytes);
    }
}

/// A map with the one key and a value no field accepts.
fn wrong_value(key: &str) -> Vec<u8> {
    let mut bytes = vec![0x81, 0xa0 | key.len() as u8];
    bytes.extend_from_slice(key.as_bytes());
    bytes.push(0xc1);
    bytes
}

#[test]
fn a_value_of_the_wrong_kind_is_refused_by_the_name_of_its_field() {
    for key in ["Name", "Writer", "UID", "Timestamp", "TimeLastRefresh", "Source", "Group", "Owner", "Quorum"] {
        let error = LockRequesterInfo::default().unmarshal_msg(&wrong_value(key)).unwrap_err();
        assert!(format!("{error:#}").contains(key), "{key}: {error:#}");
    }
    for key in ["Total", "Writes", "Reads", "LockQueue", "LocksAbandoned", "LastCleanup"] {
        let error = LockStats::default().unmarshal_msg(&wrong_value(key)).unwrap_err();
        assert!(format!("{error:#}").contains(key), "{key}: {error:#}");
    }
}
