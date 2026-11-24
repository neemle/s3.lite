use crate::erasure_server_pool_delete_all::copies_delete::{check_revision, delete_all_refuses, history_of};
use crate::erasure_server_pool_delete_all::delete_all_writes::DeleteAllWrites;
use crate::erasure_server_pool_delete_all::delete_all_budget_t::DeleteAllBudgetT;
use crate::erasure_server_pool_delete_all::delete_all_purge::budget_spent;
use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;

fn approved(ids: &[&str]) -> HashSet<String> {
    ids.iter().map(ToString::to_string).collect()
}

#[test]
fn a_write_that_cannot_be_ordered_makes_the_history_of_the_pool_unreadable() {
    let undated = FileInfo::default();
    let error = history_of(&[vec![undated]], ObjectRef::new("bucket", "object")).err().expect("a write without a time is refused");
    assert!(is_err_read_quorum(&error));
}

#[test]
fn the_copies_of_two_pools_are_one_version_and_the_newer_version_comes_first() {
    let now = s3lite_time::Timestamp::now();
    let copy = |id: &str, age: u64| FileInfo { version_id: id.to_string(), mod_time: now - std::time::Duration::from_secs(age), ..Default::default() };
    let history = history_of(&[vec![copy("old", 20), copy("new", 5)], vec![copy("old", 20)]], ObjectRef::new("bucket", "object")).expect("the history");
    let shape: Vec<(String, usize)> = history.iter().map(|version| (version.id.clone(), version.copies.len())).collect();
    assert_eq!(shape, vec![("new".to_string(), 1), ("old".to_string(), 2)]);
}

#[test]
fn a_revision_that_is_transitioned_refuses_the_purge_and_a_free_version_or_one_nobody_approved_is_passed_over() {
    let ctx = Ctx::background();
    let ids = approved(&["v1"]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("bucket", "object"), ids: &ids, lock_enabled: false };
    let mut writes = None;

    let tiered = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    assert!(check_revision(check, &tiered, &mut writes).is_err(), "the remote object of a transitioned revision is not the purge's to drop");

    let mut free = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    free.set_tier_free_version();
    assert!(check_revision(check, &free, &mut writes).is_ok(), "a free version is the cleanup's own");

    let mut locked = FileInfo { version_id: "v1".to_string(), ..Default::default() };
    locked.metadata.insert("x-amz-object-lock-mode".to_string(), "COMPLIANCE".to_string());
    locked.metadata.insert("x-amz-object-lock-retain-until-date".to_string(), (s3lite_time::Timestamp::now() + std::time::Duration::from_secs(3600)).to_rfc3339_nano());
    assert!(check_revision(check, &locked, &mut writes).is_ok(), "the lock is not looked at in a bucket without object lock");
    let guarded = DeleteAllCheck { lock_enabled: true, ..check };
    assert!(check_revision(guarded, &locked, &mut writes).is_err(), "a revision under retention keeps the key");

    let unapproved = FileInfo { version_id: "v2".to_string(), ..Default::default() };
    assert!(check_revision(check, &unapproved, &mut writes).is_ok(), "a revision the purge did not approve is left alone");
}

#[test]
fn a_purge_has_spent_its_budget_by_the_number_of_versions_it_removed_or_by_the_time_it_ran() {
    let budget = DeleteAllBudgetT { versions: 3, duration: Duration::from_secs(60) };
    assert!(!budget_spent(2, Duration::from_secs(59), &budget));
    assert!(budget_spent(3, Duration::from_secs(1), &budget), "the versions are used up");
    assert!(budget_spent(1, Duration::from_secs(60), &budget), "the time is used up");
}

#[test]
fn a_revision_is_refused_by_its_tier_or_by_its_lock_and_is_recorded_when_the_batch_authorizes_the_writes() {
    let ctx = Ctx::background();
    let tiered = FileInfo { version_id: "v1".to_string(), transition_status: "complete".to_string(), ..Default::default() };
    assert!(delete_all_refuses(&ctx, "bucket", "object", &tiered, false).is_err(), "transitioned");
    let plain = FileInfo { version_id: "v1".to_string(), ..Default::default() };
    assert!(delete_all_refuses(&ctx, "bucket", "object", &plain, true).is_ok(), "no retention on the revision");

    let ids = approved(&["v1"]);
    let check = DeleteAllCheck { ctx: &ctx, object: ObjectRef::new("bucket", "object"), ids: &ids, lock_enabled: false };
    let mut writes = Some(DeleteAllWrites { bucket: "bucket".to_string(), name: "object".to_string(), seen: HashSet::new(), versions: Vec::new() });
    check_revision(check, &plain, &mut writes).expect("an approved revision");
    assert_eq!(writes.expect("the writes").versions.len(), 1, "the revision is recorded for the authorization");
}
