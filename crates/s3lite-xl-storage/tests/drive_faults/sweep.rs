//! Each call to the operating system that the host can fail, failed once at each point an operation makes it, with each kind of error that does not
//! say the file is absent.
use crate::fixture::{Drive, FaultyHost, Plan, committed};
use crate::ops::{CHANGES, Change, QUERIES, Query, observe};
use s3lite_xl_storage::host::OsCall;
use std::sync::Arc;

const CALLS: [OsCall; 11] = [
    OsCall::Mkdir,
    OsCall::Rename,
    OsCall::Remove,
    OsCall::Fdatasync,
    OsCall::Fstat,
    OsCall::Dup,
    OsCall::ReadDirEntry,
    OsCall::EntryType,
    OsCall::Statfs,
    OsCall::RootDiskStat,
    OsCall::DirectProbeWrite,
];

/// A failing drive, refused access, exhausted resources and paths the drive cannot take.
const ERRNOS: [i32; 11] =
    [libc::EIO, libc::EACCES, libc::EPERM, libc::EROFS, libc::EMFILE, libc::ENOSPC, libc::ENOTDIR, libc::EISDIR, libc::EINVAL, libc::EXDEV, libc::ENAMETOOLONG];

/// Every call with every error.
fn kinds() -> impl Iterator<Item = (OsCall, i32)> {
    CALLS.into_iter().flat_map(|call| ERRNOS.into_iter().map(move |errno| (call, errno)))
}

/// No operation makes one kind of call more often than this.
const MOST: usize = 40;

fn object_of(seen: &str) -> Option<&str> {
    seen.split(" | ").next()
}

/// What a change finds and what it leaves on a sound drive.
struct Sound {
    before: String,
    after: String,
}

async fn sound_run(host: &Arc<FaultyHost>, change: Change) -> Sound {
    let reference = committed(host.clone()).await;
    let before = observe(&reference).await;
    change.run(&reference).await.unwrap_or_else(|error| panic!("{change:?} on a sound drive: {error:#}"));
    Sound { before, after: observe(&reference).await }
}

/// Whether a change that met a failure left the drive as it may.
fn may_leave(change: Change, succeeded: bool, seen: &str, sound: &Sound) -> bool {
    let plain_file = matches!(change, Change::CreateFile | Change::AppendFile | Change::WriteAll | Change::RenamePart);
    if plain_file && object_of(seen) != object_of(&sound.before) {
        return false;
    }
    if succeeded {
        return seen == sound.after;
    }
    !change.whole_or_nothing() || seen == sound.before || seen == sound.after
}

/// Runs `change` with one planned failure: `None` when the change makes no such call, else what it did wrong.
async fn fail_change(host: &Arc<FaultyHost>, change: Change, plan: Plan, sound: &Sound) -> Option<Option<String>> {
    let drive = committed(host.clone()).await;
    host.arm(plan);
    let outcome = change.run(&drive).await;
    if !host.disarm() {
        return None;
    }
    let seen = observe(&drive).await;
    let wrong = !may_leave(change, outcome.is_ok(), &seen, sound);
    Some(wrong.then(|| format!("{change:?}, {:?} #{} errno {}: {outcome:?} left {seen}", plan.call, plan.after, plan.errno)))
}

/// The failures of `change`: the drive shows the state before or after it, never something between.
async fn sweep_change(host: &Arc<FaultyHost>, change: Change, violations: &mut Vec<String>) -> usize {
    let sound = sound_run(host, change).await;
    let mut failures = 0;
    for (call, errno) in kinds() {
        for after in 0..MOST {
            let Some(violation) = fail_change(host, change, Plan { call, after, errno }, &sound).await else { break };
            failures += 1;
            violations.extend(violation);
        }
    }
    failures
}

/// What a query answers on a sound drive.
type Answer = Result<String, String>;

/// Runs `query` with one planned failure: `None` when the query makes no such call, else what it did wrong.
async fn fail_query(host: &Arc<FaultyHost>, drive: &Drive, query: Query, plan: Plan, sound: &Answer) -> Option<Option<String>> {
    host.arm(plan);
    let outcome = query.run(drive).await;
    if !host.disarm() {
        return None;
    }
    let may_report = matches!(query, Query::CheckParts | Query::VerifyFile | Query::DiskInfo);
    let wrong = outcome.ok().filter(|answer| !may_report && Ok(answer) != sound.as_ref());
    Some(wrong.map(|answer| format!("{query:?}, {:?} #{} errno {}: answered {answer}, sound drive: {sound:?}", plan.call, plan.after, plan.errno)))
}

/// The failures of `query`: it fails or answers as on a sound drive, and changes nothing.
async fn sweep_query(host: &Arc<FaultyHost>, query: Query, violations: &mut Vec<String>) -> usize {
    let drive = committed(host.clone()).await;
    let before = observe(&drive).await;
    let sound = query.run(&drive).await.map_err(|error| error.to_string());
    let mut failures = 0;
    for (call, errno) in kinds() {
        for after in 0..MOST {
            let Some(violation) = fail_query(host, &drive, query, Plan { call, after, errno }, &sound).await else { break };
            failures += 1;
            violations.extend(violation);
        }
    }
    let after = observe(&drive).await;
    violations.extend((after != before).then(|| format!("{query:?} changed the drive: {after}")));
    failures
}

#[tokio::test]
async fn a_failing_call_never_leaves_a_change_half_done() {
    let mut violations = Vec::new();
    let mut failures = 0;
    for direct_and_sync in [false, true] {
        let host = FaultyHost::new(direct_and_sync);
        for change in CHANGES {
            failures += sweep_change(&host, change, &mut violations).await;
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
    assert!(failures > CHANGES.len(), "the faults reached the operations: {failures}");
}

#[tokio::test]
async fn a_failing_call_never_changes_what_a_read_answers() {
    let mut violations = Vec::new();
    let mut failures = 0;
    for direct_and_sync in [false, true] {
        let host = FaultyHost::new(direct_and_sync);
        for query in QUERIES {
            failures += sweep_query(&host, query, &mut violations).await;
        }
    }
    assert!(violations.is_empty(), "{}", violations.join("\n"));
    assert!(failures > 0, "the faults reached the reads");
}
