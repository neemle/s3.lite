//! The second review of the commit: the data a heal replaces never lacks its parts, a replaced version does not leave
//! its inline data to be read, a tier change keeps the inline data another version reads, and a request that is no
//! removal does not take an object of the oldest form.

use super::fakes::{TRANSITION, version};
use super::holes::sharing;
use super::records::{id, mark};
use super::review::commit;
use super::support::{Rig, at, live};
use s3lite_ports::ports::drive::Drive;
use s3lite_stored_model::{Deletion, ObjectDeletions, Version};

#[test]
fn an_inline_null_version_overwritten_by_a_shard_on_disk_does_not_read_its_old_bytes() {
    let rig = Rig::new();
    rig.write_inline("k", version(0, 10), Some(b"old"));
    commit(&rig, "k", version(0, 20), false, &live()).unwrap();
    let read = rig.drive.read_version(at("k"), Some(id(0)), true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"shard"[..]));
}

#[test]
fn a_tier_change_keeps_the_inline_data_that_another_version_reads() {
    let rig = Rig::new();
    sharing(&rig);
    let system = vec![(TRANSITION.to_vec(), b"complete".to_vec())];
    rig.drive.delete_version(at("k"), Deletion::Transition { id: id(2), system }, &live()).unwrap();
    let read = rig.drive.read_version(at("k"), Some(id(1)), true).unwrap();
    assert_eq!(read.data.as_deref(), Some(&b"x"[..]));
}

fn file_of_the_first_servers(rig: &Rig) {
    rig.put("bucket/k/xl.json", b"{\"legacy\"}");
    rig.put("bucket/k/part.1", b"old");
}

#[test]
fn a_marker_that_is_not_created_leaves_a_file_of_the_oldest_form_in_its_object() {
    let rig = Rig::first();
    file_of_the_first_servers(&rig);
    rig.drive.delete_version(at("k"), mark(1, false), &live()).unwrap();
    assert!(matches!(rig.drive.read_version(at("k"), Some(id(0)), false).unwrap().version, Version::Legacy(_)));
    assert!(rig.exists("bucket/k/part.1") || rig.exists("bucket/k/legacy/part.1"));
}

#[test]
fn a_request_that_only_ends_a_restore_leaves_a_file_of_the_oldest_form_alone() {
    let rig = Rig::first();
    file_of_the_first_servers(&rig);
    let request = ObjectDeletions {
        path: "k".to_string(),
        deletions: vec![Deletion::ExpireRestored { id: id(0) }],
    };
    assert_eq!(rig.drive.delete_versions("bucket", vec![request], &live()), [Ok(())]);
    assert!(rig.exists("bucket/k/xl.json"));
    assert!(rig.exists("bucket/k/part.1"));
}
