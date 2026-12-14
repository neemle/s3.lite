//! Each call to the operating system that the host can fail, failed once at each point an operation makes it.
use crate::fixture::{FaultyHost, Plan, committed};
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

/// No operation makes one kind of call more often than this.
const MOST: usize = 40;

fn object_of(seen: &str) -> Option<&str> {
    seen.split(" | ").next()
}

/// The failures of `change`: the drive shows the state before or after it, never something between.
async fn sweep_change(host: &Arc<FaultyHost>, change: Change, violations: &mut Vec<String>) -> usize {
    let reference = committed(host.clone()).await;
    let before = observe(&reference).await;
    change.run(&reference).await.unwrap_or_else(|error| panic!("{change:?} on a sound drive: {error:#}"));
    let after = observe(&reference).await;
    let plain_file = matches!(change, Change::CreateFile | Change::AppendFile | Change::WriteAll | Change::RenamePart);
    let mut failures = 0;
    for call in CALLS {
        for nth in 0..MOST {
            let drive = committed(host.clone()).await;
            host.arm(Plan { call, after: nth });
            let outcome = change.run(&drive).await;
            if !host.disarm() {
                break;
            }
            failures += 1;
            let seen = observe(&drive).await;
            let sound = match &outcome {
                Ok(()) => seen == after,
                Err(_) => !change.whole_or_nothing() || seen == before || seen == after,
            };
            if !sound || (plain_file && object_of(&seen) != object_of(&before)) {
                violations.push(format!("{change:?}, {call:?} #{nth}: {outcome:?} left {seen}"));
            }
        }
    }
    failures
}

/// The failures of `query`: it fails or answers as on a sound drive, and changes nothing.
async fn sweep_query(host: &Arc<FaultyHost>, query: Query, violations: &mut Vec<String>) -> usize {
    let drive = committed(host.clone()).await;
    let before = observe(&drive).await;
    let sound = query.run(&drive).await.map_err(|error| error.to_string());
    let may_report = matches!(query, Query::CheckParts | Query::VerifyFile | Query::DiskInfo);
    let mut failures = 0;
    for call in CALLS {
        for nth in 0..MOST {
            host.arm(Plan { call, after: nth });
            let outcome = query.run(&drive).await;
            if !host.disarm() {
                break;
            }
            failures += 1;
            if let Ok(answer) = &outcome
                && Ok(answer) != sound.as_ref()
                && !may_report
            {
                violations.push(format!("{query:?}, {call:?} #{nth}: answered {answer}, sound drive: {sound:?}"));
            }
        }
    }
    let after = observe(&drive).await;
    if after != before {
        violations.push(format!("{query:?} changed the drive: {after}"));
    }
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
