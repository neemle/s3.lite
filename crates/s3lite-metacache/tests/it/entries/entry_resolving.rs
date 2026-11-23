use crate::common::*;
use s3lite_metacache::cmd::*;
use std::sync::Arc;
use crate::entries::name_directory::es;

#[test]
fn matching_prefers_the_entry_with_the_newest_latest_version_when_version_counts_differ() {
    let mut old = obj("k", &[(1, 100, false)]);
    let mut new = obj("k", &[(1, 100, false), (2, 200, false)]);
    assert_eq!(old.matches(&mut new, true), (MatchSide::Other, false), "newer latest mod time wins");
    assert_eq!(new.matches(&mut old, true), (MatchSide::This, false));

    // the same latest mod time: the entry with more versions wins
    let mut shorter = obj("k", &[(2, 200, false)]);
    let mut longer = obj("k", &[(1, 100, false), (2, 200, false)]);
    assert_eq!(shorter.matches(&mut longer, true), (MatchSide::Other, false));
    assert_eq!(longer.matches(&mut shorter, true), (MatchSide::This, false));
}

#[test]
fn matching_with_unreadable_metadata_does_not_match() {
    let mut meta_cache_entry = live("k");
    let mut broken = MetaCacheEntry { name: "k".to_string(), metadata: vec![1, 2, 3], ..Default::default() };
    assert!(!meta_cache_entry.matches(&mut broken, true).1);
    assert!(!broken.matches(&mut meta_cache_entry, true).1);
}

#[test]
fn matching_versions_tolerates_what_the_strictness_allows() {
    let signed = |byte: u8| obj_edited("k", &[(1, 100, false)], move |_, header| header.signature = [byte; 4]);
    // a version without erasure coding information is the same version as one with it (written later)
    let mut with_ec = live("k");
    let mut without_ec = obj_edited("k", &[(1, 100, false)], |_, header| (header.ec_n, header.ec_m) = (0, 0));
    assert_eq!(with_ec.matches(&mut without_ec, true), (MatchSide::This, true));
    assert_eq!(without_ec.matches(&mut with_ec, true), (MatchSide::This, true));

    // only the signature differs: strict does not match, loose does, and the higher signature sorts first
    let (mut high, mut low) = (signed(2), signed(1));
    assert_eq!(high.matches(&mut low, true), (MatchSide::This, false));
    assert_eq!(low.matches(&mut high, true), (MatchSide::Other, false));
    assert_eq!(high.matches(&mut low, false), (MatchSide::This, true));
    assert_eq!(low.matches(&mut high, false), (MatchSide::Other, true));

    // another version id is never tolerated, loose or not
    let mut other_id = obj("k", &[(9, 100, false)]);
    assert!(!signed(1).matches(&mut other_id, false).1);

    // a tolerated difference of the newest version decides the side when an older version differs for real
    let newest_signature = |older: u128, byte: u8| {
        obj_edited("k", &[(2, 200, false), (older, 100, false)], move |index, header| {
            if index == 0 {
                header.signature = [byte; 4];
            }
        })
    };
    let (mut first, mut second) = (newest_signature(1, 2), newest_signature(3, 1));
    assert_eq!(first.matches(&mut second, false), (MatchSide::This, false));
    assert_eq!(second.matches(&mut first, false), (MatchSide::Other, false));
}

fn params(dir_q: i32, obj_q: i32) -> MetadataResolutionParams {
    MetadataResolutionParams { dir_quorum: dir_q, obj_quorum: obj_q, bucket: "bkt".to_string(), strict: false, ..Default::default() }
}

#[test]
fn resolving_directories_needs_the_directory_quorum() {
    let mut metadata_resolution_params = params(2, 1);
    let (got, ok) = es(vec![dir("d/"), dir("d/")]).resolve(&mut metadata_resolution_params);
    assert!(ok);
    assert_eq!(got.unwrap().name, "d/");
    let (got, ok) = es(vec![dir("d/"), MetaCacheEntry::default()]).resolve(&mut params(2, 1));
    assert!(!ok && got.is_none(), "one directory out of two drives is below the quorum of two");
    let (got, ok) = es(vec![dir("d/"), MetaCacheEntry::default()]).resolve(&mut params(1, 1));
    assert!(ok && got.is_some(), "quorum of one");
}

#[test]
fn resolving_agreeing_objects_returns_the_first_unchanged() {
    let meta_cache_entry = live("k");
    let want = meta_cache_entry.metadata.clone();
    let (got, ok) = es(vec![meta_cache_entry.clone(), meta_cache_entry.clone(), meta_cache_entry]).resolve(&mut params(1, 2));
    assert!(ok);
    assert_eq!(got.unwrap().metadata, want, "no re-serialization when all agree");
}

#[test]
fn resolving_below_the_object_quorum_finds_nothing() {
    let (got, ok) = es(vec![live("k"), MetaCacheEntry::default(), MetaCacheEntry::default()]).resolve(&mut params(1, 2));
    assert!(!ok && got.is_none());
}

#[test]
fn resolving_an_empty_group_finds_nothing() {
    let (got, ok) = es(vec![]).resolve(&mut params(1, 1));
    assert!(!ok && got.is_none());
}

#[test]
fn resolving_a_disagreement_keeps_the_versions_that_reach_the_quorum() {
    let one = || obj("k", &[(1, 100, false)]);
    let two = || obj("k", &[(1, 100, false), (2, 200, false)]);

    // quorum 1: the union of the versions
    let (got, ok) = es(vec![one(), two()]).resolve(&mut params(1, 1));
    assert!(ok);
    let mut merged = got.unwrap();
    assert_eq!(merged.xlmeta().unwrap().versions.len(), 2, "version 2 exists on one drive and quorum is one");
    assert!(merged.reusable, "a merged entry is a fresh buffer");

    // quorum 2: only the version both drives agree on survives
    let (got, ok) = es(vec![one(), two()]).resolve(&mut params(1, 2));
    assert!(ok);
    let mut merged = got.unwrap();
    assert_eq!(merged.xlmeta().unwrap().versions.len(), 1);
    assert_eq!(merged.file_info("bkt").unwrap().version_id, vid(1));
}

#[test]
fn resolving_a_group_without_any_readable_entry_is_not_a_crash() {
    // Real bug (fixed): with quorum 0 and no directory and no decodable entry `selected` stayed null and the function
    // dereferenced it (undefined behaviour; Go panics with a nil pointer dereference).
    let blank = || MetaCacheEntry::default();
    let (got, ok) = es(vec![blank(), blank()]).resolve(&mut params(1, 0));
    assert!(!ok && got.is_none(), "all slots empty");
    let broken = MetaCacheEntry { name: "k".to_string(), metadata: vec![9, 9, 9], ..Default::default() };
    let (got, ok) = es(vec![broken.clone(), broken]).resolve(&mut params(1, 0));
    assert!(!ok && got.is_none(), "all slots undecodable");
}

fn free_version_entry(name: &str) -> MetaCacheEntry {
    obj_edited(name, &[(1, 100, false)], |_, header| header.flags = s3lite_types::cmd::XL_FLAG_FREE_VERSION)
}

/// The xl.meta of the entry with a byte of its index changed, so that its checksum no longer matches.
fn corrupt_index(mut entry: MetaCacheEntry) -> MetaCacheEntry {
    entry.metadata[14] ^= 0xff;
    entry
}

/// A legacy (format 1.0) xl.meta: the versions of the entry as an array behind the "Versions" key.
fn legacy_entry(name: &str, versions: &[Ver]) -> MetaCacheEntry {
    let mut xl = s3lite_types::cmd::XlMetaV2::default();
    for version in versions {
        xl.add_version(file_info(name, *version)).unwrap();
    }
    let mut metadata = b"XL2 1   ".to_vec();
    metadata.push(0x81); // a map of one key
    metadata.extend([&[0xa8][..], b"Versions"].concat());
    metadata.push(0x90 | versions.len() as u8);
    for version in &xl.versions {
        metadata.extend(&version.meta);
    }
    MetaCacheEntry { name: name.to_string(), metadata, ..Default::default() }
}

/// (what the entry is, the entry, latest version is a delete marker, all versions are free versions)
fn version_shapes() -> Vec<(&'static str, MetaCacheEntry, bool, bool)> {
    vec![
        ("a live object", live("k"), false, false),
        ("a delete marker on top", deleted("k"), true, false),
        ("only a free version", free_version_entry("k"), true, true),
        ("a free version above a live one", obj_edited("k", &[(1, 100, false), (2, 200, false)], |index, header| {
            if index == 0 {
                header.flags = s3lite_types::cmd::XL_FLAG_FREE_VERSION;
            }
        }), false, false),
        ("an xl.meta with a damaged index", corrupt_index(live("k")), true, true),
        ("data that is not an xl.meta", MetaCacheEntry { name: "k".to_string(), metadata: b"{\"json\":true}".to_vec(), ..Default::default() }, false, false),
        ("a legacy xl.meta with a live version", legacy_entry("k", &[(1, 100, false)]), false, false),
        ("a legacy xl.meta with a delete marker", legacy_entry("k", &[(1, 100, true)]), true, false),
        ("a legacy xl.meta without versions", legacy_entry("k", &[]), true, true),
        ("a legacy xl.meta with a damaged body", MetaCacheEntry { name: "k".to_string(), metadata: b"XL2 1   ".to_vec(), ..Default::default() }, true, true),
    ]
}

#[test]
fn the_latest_version_and_free_versions_are_told_from_every_form_of_metadata() {
    for (what, entry, latest_is_delete_marker, all_free) in version_shapes() {
        let mut fresh = entry.clone();
        assert_eq!(fresh.is_latest_deletemarker(), latest_is_delete_marker, "{what}: latest version is a delete marker");
        let mut fresh = entry.clone();
        assert_eq!(fresh.is_all_free_versions(), all_free, "{what}: all versions are free versions");
    }
}

#[test]
fn a_decoded_entry_answers_from_its_cache_exactly_like_an_undecoded_one() {
    for (what, entry, latest_is_delete_marker, all_free) in version_shapes() {
        let mut decoded = entry.clone();
        if decoded.xlmeta().is_err() {
            continue; // nothing is cached for metadata that cannot be decoded
        }
        assert!(decoded.cached.is_some());
        assert_eq!(decoded.clone().is_latest_deletemarker(), latest_is_delete_marker, "{what}");
        assert_eq!(decoded.clone().is_all_free_versions(), all_free, "{what}");
    }
}

#[test]
fn a_decoded_entry_without_versions_is_a_delete_marker_dated_1970() {
    let mut entry = MetaCacheEntry { name: "k".to_string(), metadata: vec![1], cached: Some(Box::default()), ..Default::default() };
    let info = entry.file_info("bkt").unwrap();
    assert_eq!((info.deleted, info.is_latest), (true, true));
    assert_eq!((info.volume.as_str(), info.name.as_str()), ("bkt", "k"));
    assert_eq!(info.mod_time.unix_nanos(), 1, "one nanosecond after the epoch");

    let mut decoded = live("k");
    decoded.xlmeta().unwrap();
    assert_eq!(decoded.file_info("bkt").unwrap().version_id, vid(1), "a decoded entry converts its latest version");
}

#[test]
fn resolving_never_trusts_a_directory_below_its_quorum_over_the_objects() {
    // a directory and an object with the same name: the directory is selected but lacks the quorum, the object cannot
    // agree with it, and a directory has no versions to merge
    let (got, ok) = es(vec![dir("k/"), live("k/")]).resolve(&mut params(2, 1));
    assert!(!ok && got.is_none());
}

#[test]
fn resolving_versions_that_no_quorum_of_drives_has_finds_nothing() {
    let drives = vec![obj("k", &[(1, 100, false)]), obj("k", &[(2, 200, false)]), obj("k", &[(3, 300, false)])];
    let (got, ok) = es(drives).resolve(&mut params(1, 2));
    assert!(!ok && got.is_none(), "every version is on one drive only and two are needed");
}

#[test]
fn resolving_reuses_the_candidate_buffer_of_the_parameters() {
    let mut reusable = params(1, 1);
    reusable.candidates = Vec::with_capacity(16);
    let (got, ok) = es(vec![live("k"), live("k")]).resolve(&mut reusable);
    assert!(ok && got.is_some());
    assert!(reusable.candidates.capacity() >= 16);
}

#[test]
fn all_file_info_versions_lists_every_version_and_refuses_what_cannot_be_decoded() {
    let versions = [(1, 100, false), (2, 200, true), (3, 300, false)];
    let all = obj("k", &versions).all_file_info_versions("bkt").unwrap();
    assert_eq!(all.versions.iter().map(|info| info.version_id.clone()).collect::<Vec<_>>(), [vid(3), vid(2), vid(1)], "newest first");
    assert!(MetaCacheEntry { name: "k".to_string(), metadata: vec![1, 2, 3], ..Default::default() }.all_file_info_versions("bkt").is_err());
    assert_eq!(dir("d/").all_file_info_versions("bkt").unwrap().versions.len(), 1, "a directory is listed as one directory");
}
