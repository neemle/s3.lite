//! Merging the version lists that the drives of a set hold into the list that a quorum of them agrees on.
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, OBJECT_TYPE, XL_FLAG_FREE_VERSION, XlMetaV2ShallowVersion, XlMetaV2VersionHeader,
    count_xlv2_versions, merge_xlv2_versions, single_null_version_streams,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

type Stream = Vec<XlMetaV2ShallowVersion>;

/// A header of an object version with a one-byte id and a one-byte signature, the way a drive of a set reports it.
fn header(id: u8, time: i64, signature: u8) -> XlMetaV2VersionHeader {
    XlMetaV2VersionHeader { version_id: [id; 16], mod_time: time, signature: [signature, 0, 0, 0], type_: OBJECT_TYPE, ..Default::default() }
}

fn with_ec(header: XlMetaV2VersionHeader, parity: u8, data: u8) -> XlMetaV2VersionHeader {
    XlMetaV2VersionHeader { ec_n: parity, ec_m: data, ..header }
}

fn stream(headers: &[XlMetaV2VersionHeader]) -> Stream {
    headers.iter().map(|&header| XlMetaV2ShallowVersion { header, meta: vec![header.signature[0]] }).collect()
}

/// (id byte, modification time) of the merged versions.
fn merged(quorum: usize, strict: bool, requested: usize, streams: &[Stream]) -> Vec<(u8, i64)> {
    merge_xlv2_versions(quorum, strict, requested, streams).iter().map(|version| (version.header.version_id[0], version.header.mod_time)).collect()
}

#[test]
fn there_is_nothing_to_merge_with_too_few_streams_and_a_single_stream_is_taken_as_it_is() {
    let one = stream(&[header(1, 5, 1), header(2, 4, 1)]);
    assert!(merged(2, false, 0, &[one.clone()]).is_empty(), "fewer streams than the quorum");
    assert!(merged(1, false, 0, &[]).is_empty());
    assert_eq!(merged(1, false, 0, &[one.clone()]), [(1, 5), (2, 4)]);
    assert_eq!(merged(0, false, 0, &[one]), [(1, 5), (2, 4)], "a quorum of zero is one");
}

#[test]
fn streams_that_agree_merge_to_themselves() {
    let all = stream(&[header(1, 5, 1), header(2, 4, 1), header(3, 3, 1)]);
    assert_eq!(merged(2, false, 0, &[all.clone(), all.clone(), all.clone()]), [(1, 5), (2, 4), (3, 3)]);
    assert_eq!(merged(2, true, 0, &[all.clone(), all.clone()]), [(1, 5), (2, 4), (3, 3)]);
    // A quorum of one takes everything any stream has.
    assert_eq!(merged(1, false, 0, &[stream(&[header(1, 5, 1)]), stream(&[header(2, 4, 1)])]), [(1, 5), (2, 4)]);
}

#[test]
fn a_version_a_quorum_of_the_drives_has_is_kept_and_one_on_a_single_drive_is_dropped() {
    let (first, second) = (header(1, 5, 1), header(2, 4, 1));
    // The newest version missed one drive.
    assert_eq!(merged(2, false, 0, &[stream(&[first, second]), stream(&[first, second]), stream(&[second])]), [(1, 5), (2, 4)]);
    // A version only one drive has.
    let lonely = header(9, 9, 1);
    assert_eq!(merged(2, false, 0, &[stream(&[lonely, first]), stream(&[first]), stream(&[first])]), [(1, 5)]);
    // An empty drive does not stop the others, wherever it is.
    let both = stream(&[first, second]);
    assert_eq!(merged(2, false, 0, &[Vec::new(), both.clone(), both.clone()]), [(1, 5), (2, 4)]);
    assert_eq!(merged(2, false, 0, &[both.clone(), Vec::new(), both.clone()]), [(1, 5), (2, 4)]);
    assert!(merged(3, false, 0, &[both.clone(), Vec::new(), both]).is_empty(), "the quorum needs every drive");
    // No two drives agree on anything.
    assert!(merged(2, false, 0, &[stream(&[first]), stream(&[second]), stream(&[header(3, 3, 1)])]).is_empty());
}

#[test]
fn a_version_signed_differently_by_one_drive_is_counted_by_signature_when_strict_and_by_version_when_relaxed() {
    let plain = header(1, 5, 1);
    for other_signature in [0u8, 7] {
        let other = header(1, 5, other_signature);
        let streams = [stream(&[plain]), stream(&[plain]), stream(&[other])];
        let strict = merge_xlv2_versions(2, true, 0, &streams);
        // The vote follows the order of the drives: a minority that sorts before the majority and comes after it wins the
        // round, and with its single vote the version is lost (quirk kept from the original).
        let wanted_strict = if other.sorts_before(plain) { Vec::new() } else { vec![plain] };
        assert_eq!(strict.iter().map(|version| version.header).collect::<Vec<_>>(), wanted_strict, "signature {other_signature}");
        // Relaxed, the three agree on the version and the header that sorts first is the one kept.
        let relaxed = merge_xlv2_versions(2, false, 0, &streams);
        let wanted = if plain.sorts_before(other) { plain } else { other };
        assert_eq!(relaxed.iter().map(|version| version.header).collect::<Vec<_>>(), [wanted], "signature {other_signature}");
    }
}

#[test]
fn a_version_with_no_two_drives_agreeing_on_it_is_dropped_when_strict_and_kept_when_not() {
    let (one, two, three) = (header(1, 5, 1), header(1, 5, 2), header(1, 5, 3));
    let streams = [stream(&[one]), stream(&[two]), stream(&[three])];
    assert!(merged(2, true, 0, &streams).is_empty());
    assert_eq!(merged(2, false, 0, &streams), [(1, 5)], "the signature does not decide in the relaxed mode");
    // The counting of a mismatch that is older than the first one.
    let older = [stream(&[header(1, 5, 3)]), stream(&[header(1, 5, 2)]), stream(&[header(1, 5, 1)])];
    assert!(merged(2, true, 0, &older).is_empty());
    assert_eq!(merged(2, false, 0, &older), [(1, 5)]);
}

#[test]
fn the_time_of_a_version_with_an_id_does_not_matter_when_relaxed_but_that_of_the_null_version_does() {
    let split = [stream(&[header(1, 5, 1)]), stream(&[header(1, 4, 1)])];
    assert_eq!(merged(2, false, 0, &split), [(1, 5)]);
    assert!(merged(2, true, 0, &split).is_empty());
    let null_split = [stream(&[header(0, 5, 1)]), stream(&[header(0, 4, 1)])];
    assert!(merged(2, false, 0, &null_split).is_empty());
}

#[test]
fn a_requested_number_of_versions_ends_the_merge_early_with_what_the_first_drive_has_left() {
    let list = |count: u8| stream(&(1..=count).map(|id| header(id, 100 - id as i64, 1)).collect::<Vec<_>>());
    let streams = [list(5), list(5), list(5)];
    let all = merged(2, false, 0, &streams);
    assert_eq!(all.len(), 5);
    assert_eq!(merged(2, false, 2, &streams), all, "the two requested and then the rest of the first drive");
    assert_eq!(merged(2, false, 9, &streams), all, "more than there are changes nothing");
    // The rest comes from the first drive, even where the others have less.
    let uneven = [list(5), list(3), list(3)];
    assert_eq!(merged(2, false, 2, &uneven).len(), 5);
    assert_eq!(merged(2, false, 0, &uneven).len(), 3);
}

#[test]
fn free_versions_are_not_counted_towards_the_requested_number() {
    let free = XlMetaV2VersionHeader { flags: XL_FLAG_FREE_VERSION, ..header(1, 9, 1) };
    let list = || stream(&[free, header(2, 5, 1), header(3, 4, 1), header(4, 3, 1)]);
    let streams = [list(), list(), list()];
    assert_eq!(merged(2, false, 1, &streams), [(1, 9), (2, 5), (3, 4), (4, 3)]);
}

#[test]
fn a_newer_minority_does_not_hide_the_quorum_of_the_null_version() {
    let (old, newer) = (header(0, 3, 1), header(0, 5, 1));
    let streams = [stream(&[with_ec(old, 2, 2)]), stream(&[with_ec(old, 2, 2)]), stream(&[with_ec(newer, 2, 2)])];
    assert_eq!(merged(2, false, 0, &streams), [(0, 3)]);
    assert_eq!(merged(2, true, 0, &streams), [(0, 3)]);
    // Versions that have more than the null version have no such recount.
    let with_history = [stream(&[old, header(1, 2, 1)]), stream(&[old, header(1, 2, 1)]), stream(&[newer])];
    assert!(!merged(2, false, 0, &with_history).contains(&(0, 5)));
}

#[test]
fn null_versions_written_under_different_erasure_layouts_are_counted_apart() {
    let (wide, narrow) = (with_ec(header(0, 5, 1), 2, 4), with_ec(header(0, 5, 1), 1, 3));
    // Two drives with one layout and a third with the other: relaxed reads count the layouts apart and the majority wins.
    let majority = [stream(&[wide]), stream(&[wide]), stream(&[narrow])];
    assert_eq!(merged(2, false, 0, &majority).len(), 1);
    // No layout has a quorum.
    let split = [stream(&[wide]), stream(&[narrow])];
    assert!(merged(2, false, 0, &split).is_empty());
    assert!(merged(2, true, 0, &split).is_empty());
    // An older object with no erasure layout in the header matches any layout.
    let unknown = [stream(&[header(0, 5, 1)]), stream(&[wide])];
    assert_eq!(merged(2, false, 0, &unknown).len(), 1);
    // Different times with different layouts: the layouts never combine.
    let (newer_narrow, older_wide) = (with_ec(header(0, 6, 1), 1, 3), with_ec(header(0, 5, 1), 2, 4));
    let mixed = [stream(&[older_wide]), stream(&[older_wide]), stream(&[newer_narrow])];
    assert_eq!(merged(2, false, 0, &mixed), [(0, 5)]);
}

#[test]
fn a_stale_version_that_a_drive_still_lists_is_skipped_once_it_was_emitted() {
    let (first, second) = (header(1, 5, 1), header(2, 4, 1));
    let stale_first = header(1, 3, 9);
    let streams = [stream(&[first, second]), stream(&[first, second]), stream(&[second, stale_first])];
    assert_eq!(merged(2, false, 0, &streams), [(1, 5), (2, 4)]);
}

#[test]
fn the_counting_of_null_versions_requires_streams_of_one_ordinary_object() {
    let null = header(0, 5, 1);
    let versions = |streams: Vec<Vec<XlMetaV2VersionHeader>>| streams.iter().map(|headers| stream(headers)).collect::<Vec<_>>();
    assert!(single_null_version_streams(&versions(vec![vec![with_ec(null, 2, 2)], Vec::new(), vec![with_ec(null, 2, 2)]]), false));
    assert!(!single_null_version_streams(&versions(vec![Vec::new()]), false), "nothing to count");
    assert!(!single_null_version_streams(&versions(vec![vec![null, header(1, 4, 1)]]), false), "a history");
    assert!(!single_null_version_streams(&versions(vec![vec![header(1, 4, 1)]]), false), "not the null version");
    assert!(!single_null_version_streams(&versions(vec![vec![XlMetaV2VersionHeader { type_: DELETE_TYPE, ..null }]]), false), "not an object");
    assert!(!single_null_version_streams(&versions(vec![vec![XlMetaV2VersionHeader { flags: XL_FLAG_FREE_VERSION, ..null }]]), false), "a free version");
    assert!(!single_null_version_streams(&versions(vec![vec![with_ec(null, 2, 2)], vec![with_ec(null, 1, 3)]]), false), "layouts differ");
    assert!(single_null_version_streams(&versions(vec![vec![with_ec(null, 2, 2)], vec![with_ec(null, 1, 3)]]), true), "mixed layouts are allowed");
    assert!(!single_null_version_streams(&versions(vec![vec![with_ec(null, 2, 2)], vec![null]]), true), "mixed layouts need known layouts");
}

#[test]
fn counting_votes_chooses_the_most_frequent_header_of_a_version() {
    let (common, rare) = (header(1, 5, 1), header(1, 5, 2));
    let tops = stream(&[rare, common, common]);
    let (latest, count) = count_xlv2_versions(&tops, common, tops[0].clone(), true, false);
    assert_eq!((latest.header, count), (common, 2));
    // Relaxed: the signatures do not separate the votes.
    let (_, count) = count_xlv2_versions(&tops, common, tops[0].clone(), false, false);
    assert_eq!(count, 3);
    // Other versions do not vote.
    let tops = stream(&[common, header(2, 5, 1)]);
    assert_eq!(count_xlv2_versions(&tops, common, tops[0].clone(), true, false).1, 1);
    // Equal votes: the header that sorts first wins, and with mixed layouts the larger layout.
    let (older, newer) = (header(1, 4, 1), header(1, 5, 1));
    let tops = stream(&[older, newer]);
    assert_eq!(count_xlv2_versions(&tops, older, tops[0].clone(), true, false).0.header, newer);
    let tops = stream(&[newer, older]);
    assert_eq!(count_xlv2_versions(&tops, older, tops[0].clone(), true, false).0.header, newer);
    for (first, second, winner) in [
        (with_ec(newer, 2, 4), with_ec(newer, 1, 4), with_ec(newer, 2, 4)),
        (with_ec(newer, 1, 4), with_ec(newer, 2, 4), with_ec(newer, 2, 4)),
        (with_ec(newer, 2, 3), with_ec(newer, 2, 4), with_ec(newer, 2, 4)),
        (with_ec(newer, 2, 4), with_ec(newer, 2, 3), with_ec(newer, 2, 4)),
        (with_ec(newer, 2, 4), with_ec(older, 2, 4), with_ec(newer, 2, 4)),
        (with_ec(older, 2, 4), with_ec(newer, 2, 4), with_ec(newer, 2, 4)),
    ] {
        let tops = stream(&[first, second]);
        let (latest, count) = count_xlv2_versions(&tops, first, tops[0].clone(), false, true);
        assert_eq!((latest.header, count), (winner, 1), "{first:?} against {second:?}");
    }
}

#[test]
fn layouts_that_differ_in_the_data_blocks_alone_are_different_layouts() {
    let (wide, wider) = (with_ec(header(0, 5, 1), 2, 2), with_ec(header(0, 5, 1), 2, 3));
    let streams = [stream(&[wide]), stream(&[wider])];
    assert!(!single_null_version_streams(&streams, false));
    assert!(single_null_version_streams(&streams, true));
    assert!(merged(2, false, 0, &streams).is_empty());
}
