//! The version signature the drives of a rename agree on, and the longer one a
//! drive holds when it differs from that.
use crate::erasure_object::disk_renames::DiskRenames;

// Two signatures of the same first eight bytes: the quorum counts the first eight.
const SHORT: &[u8] = b"11111111aaa";
const LONG: &[u8] = b"11111111aaabbb";

fn renames(versions: Vec<Vec<u8>>) -> DiskRenames {
    DiskRenames { errs: versions.iter().map(|_| None).collect(), versions, data_dirs: Vec::new() }
}

#[tokio::test]
async fn a_drive_holding_more_versions_than_the_quorum_wins_the_rename() {
    let agreed = renames(vec![SHORT.into(), SHORT.into(), LONG.into(), LONG.into()]).common_versions(2);

    assert_eq!(agreed, LONG, "the rename keeps the longest of the versions that differ");
}

#[tokio::test]
async fn a_drive_holding_fewer_versions_than_the_quorum_loses_the_rename() {
    let fewer: Vec<u8> = b"11111111a".to_vec();
    let agreed = renames(vec![SHORT.into(), SHORT.into(), fewer.clone(), fewer]).common_versions(2);

    assert_eq!(agreed, SHORT, "a drive with less than the quorum does not replace it");
}
