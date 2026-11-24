//! Which drives of an object keep serving it once the quorum is known: those whose metadata is valid, has the erasure layout of
//! the quorum and the time of it (or, when the quorum has no usable time, its etag).
use super::object_quorum::ObjectQuorum;
use crate::*;
use s3lite_time::Timestamp;

fn valid(object: &str, mod_time: Timestamp) -> FileInfo {
    let mut info = new_file_info(object, 2, 2);
    info.volume = "bkt".to_string();
    info.name = object.to_string();
    info.erasure.index = 1;
    info.mod_time = mod_time;
    info
}

fn kept(quorum: &mut ObjectQuorum) -> Vec<bool> {
    quorum.discard_inconsistent();
    quorum.online_meta.iter().map(|meta| meta.is_valid()).collect()
}

#[test]
fn a_drive_keeps_serving_when_its_metadata_has_the_layout_and_the_time_of_the_quorum() {
    let at = Timestamp::from_secs_nanos(100, 0);
    let mut other_layout = valid("obj", at);
    other_layout.erasure.algorithm = "other".to_string();
    let mut quorum = ObjectQuorum {
        file_info: valid("obj", at),
        online_meta: vec![valid("obj", at), FileInfo::default(), other_layout, valid("obj", Timestamp::from_secs_nanos(99, 0))],
        online_disks: vec![None; 4],
        mod_time: at,
        etag: String::new(),
    };
    assert_eq!(kept(&mut quorum), [true, false, false, false]);
}

#[test]
fn without_a_usable_time_the_etag_of_the_quorum_decides() {
    let with_etag = |etag: &str| {
        let mut info = valid("obj", Timestamp::default());
        info.metadata.insert("etag".to_string(), etag.to_string());
        info
    };
    // a quorum with no time and the etag of its metadata
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e"), with_etag("e")], online_disks: vec![None; 2], mod_time: Timestamp::default(), etag: "e".to_string() };
    assert_eq!(kept(&mut quorum), [true, true]);
    // the etag of the quorum is not the one of its metadata, or there is none
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: Timestamp::default(), etag: "other".to_string() };
    assert_eq!(kept(&mut quorum), [false]);
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: Timestamp::default(), etag: String::new() };
    assert_eq!(kept(&mut quorum), [false]);
    // the same for the time that only stands for 'no time'
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: *TIME_SENTINEL, etag: "e".to_string() };
    assert_eq!(kept(&mut quorum), [true]);
}
