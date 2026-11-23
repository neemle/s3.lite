//! Sorted listing entries: ordering, forwarding, filtering, the two-way merge, entry classification and the quorum
//! resolution of one name across several drives.
use crate::common::{Ver, deleted, dir, file_info, live, names, obj, obj_edited, sorted, vid};
use s3lite_metacache::cmd::{MatchSide, MetaCacheEntries, MetaCacheEntry, MetadataResolutionParams};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::sync::Arc;

fn es(entries: Vec<MetaCacheEntry>) -> MetaCacheEntries {
    MetaCacheEntries(entries)
}

fn pending(name: &str) -> MetaCacheEntry {
    MetaCacheEntry { name: name.to_string(), listing_set: Some(Arc::new(0u8)), ..Default::default() }
}

#[test]
fn sorting_orders_by_name_bytes_and_a_sorted_input_is_kept() {
    let sorted_in = es(vec![dir("a/"), live("b"), live("c")]);
    assert!(sorted_in.is_sorted());
    let meta_cache_entries = es(vec![live("b"), dir("a/"), live("B"), live("c/d")]).sort();
    assert_eq!(names(&meta_cache_entries.entries), ["B", "a/", "b", "c/d"], "byte order: upper case first");
    assert!(meta_cache_entries.entries.is_sorted());
    assert!(!es(vec![live("b"), live("a")]).is_sorted());
    assert!(es(vec![]).is_sorted(), "an empty list is sorted");
    assert!(es(vec![live("a"), live("a")]).is_sorted(), "duplicates do not break order");
}

#[test]
fn names_and_first_found_skip_empty_slots() {
    let meta_cache_entries = es(vec![MetaCacheEntry::default(), live("x"), MetaCacheEntry::default(), live("y")]);
    assert_eq!(meta_cache_entries.names(), ["", "x", "", "y"]);
    let (first, n) = meta_cache_entries.first_found();
    assert_eq!(first.map(|f| f.name.as_str()), Some("x"));
    assert_eq!(n, 2, "two slots are set");
    let blank = es(vec![MetaCacheEntry::default()]);
    let (none, n) = blank.first_found();
    assert!(none.is_none());
    assert_eq!(n, 0);
}

#[test]
fn forward_to_keeps_entries_at_or_after_the_name() {
    let base = || sorted(vec![live("a"), live("c"), live("e")]);
    let mut test_base = base();
    test_base.forward_to("c");
    assert_eq!(names(&test_base.entries), ["c", "e"], "an exact match is kept");
    let mut test_base = base();
    test_base.forward_to("b");
    assert_eq!(names(&test_base.entries), ["c", "e"]);
    let mut test_base = base();
    test_base.forward_to("");
    assert_eq!(test_base.len(), 3, "an empty name does not forward");
    let mut test_base = base();
    test_base.forward_to("z");
    assert_eq!(test_base.len(), 0, "past the end");
}

#[test]
fn forward_past_drops_the_name_itself() {
    let base = || sorted(vec![live("a"), live("c"), live("e")]);
    let mut test_base = base();
    test_base.forward_past("c");
    assert_eq!(names(&test_base.entries), ["e"]);
    let mut test_base = base();
    test_base.forward_past("b");
    assert_eq!(names(&test_base.entries), ["c", "e"]);
    let mut test_base = base();
    test_base.forward_past("");
    assert_eq!(test_base.len(), 3);
}

#[test]
fn filter_prefix_keeps_the_contiguous_run_with_the_prefix() {
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("ab"), live("ac/x"), live("b"), live("ba")]);
    meta_cache_entries_sorted.filter_prefix("a");
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["a", "ab", "ac/x"]);
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("b")]);
    meta_cache_entries_sorted.filter_prefix("c");
    assert_eq!(meta_cache_entries_sorted.len(), 0, "no entry has the prefix");
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("b")]);
    meta_cache_entries_sorted.filter_prefix("");
    assert_eq!(meta_cache_entries_sorted.len(), 2, "an empty prefix keeps everything");
}

#[test]
fn truncate_caps_the_list_and_ignores_a_larger_cap() {
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("b"), live("c")]);
    meta_cache_entries_sorted.truncate(2);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["a", "b"]);
    meta_cache_entries_sorted.truncate(10);
    assert_eq!(meta_cache_entries_sorted.len(), 2);
    meta_cache_entries_sorted.truncate(0);
    assert_eq!(meta_cache_entries_sorted.len(), 0);
    assert!(meta_cache_entries_sorted.entries().is_empty());
}

#[test]
fn merging_two_sorted_lists_interleaves_and_drops_identical_entries() {
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("c"), live("e")]);
    let other_meta_cache_entries_sorted = sorted(vec![live("b"), live("c"), live("f")]);
    meta_cache_entries_sorted.merge(other_meta_cache_entries_sorted, -1);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["a", "b", "c", "e", "f"], "the identical c appears once");
}

#[test]
fn merging_keeps_both_when_the_same_name_has_different_metadata_other_first() {
    // pinned (same in the Go source): the doc says "the entry from m is placed first", the code places the other list's
    // entry first because only identical name+metadata pairs are collapsed.
    let mut meta_cache_entries_sorted = sorted(vec![obj("x", &[(1, 100, false)])]);
    let other_meta_cache_entries_sorted = sorted(vec![obj("x", &[(1, 100, false), (2, 200, false)])]);
    let a_meta = meta_cache_entries_sorted.entries[0].metadata.clone();
    let b_meta = other_meta_cache_entries_sorted.entries[0].metadata.clone();
    assert_ne!(a_meta, b_meta);
    meta_cache_entries_sorted.merge(other_meta_cache_entries_sorted, -1);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["x", "x"]);
    assert_eq!(meta_cache_entries_sorted.entries[0].metadata, b_meta, "the other list's entry comes first");
    assert_eq!(meta_cache_entries_sorted.entries[1].metadata, a_meta);
}

#[test]
fn merging_with_a_limit_stops_the_interleave_at_the_limit() {
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("c"), live("e")]);
    let other_meta_cache_entries_sorted = sorted(vec![live("b"), live("d"), live("f")]);
    meta_cache_entries_sorted.merge(other_meta_cache_entries_sorted, 3);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["a", "b", "c"]);
}

#[test]
fn merging_does_not_cap_the_tail_and_a_zero_limit_drops_it() {
    // pinned quirks (same in Go): the limit only stops the interleave loop; the leftover tail is appended whole when
    // the limit was not reached, and with limit 0 the tail is never appended.
    let mut meta_cache_entries_sorted = sorted(vec![live("a"), live("c"), live("e")]);
    let other_meta_cache_entries_sorted = sorted(vec![live("b")]);
    meta_cache_entries_sorted.merge(other_meta_cache_entries_sorted, 3);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["a", "b", "c", "e"], "four entries for a limit of three");

    let mut z = sorted(vec![live("a"), live("c")]);
    z.merge(sorted(vec![live("b")]), 0);
    assert_eq!(names(&z.entries), ["a", "b"], "limit 0: the tail c is dropped");
}

#[test]
fn merging_with_an_empty_side_returns_the_other() {
    let mut meta_cache_entries_sorted = sorted(vec![]);
    meta_cache_entries_sorted.merge(sorted(vec![live("x"), live("y")]), -1);
    assert_eq!(names(&meta_cache_entries_sorted.entries), ["x", "y"]);
    let mut other_meta_cache_entries_sorted = sorted(vec![live("x")]);
    other_meta_cache_entries_sorted.merge(sorted(vec![]), -1);
    assert_eq!(names(&other_meta_cache_entries_sorted.entries), ["x"]);
}

#[test]
fn a_name_is_in_a_directory_when_no_separator_follows_the_directory() {
    let token = |name: &str, directory: &str, want: bool| {
        let meta_cache_entry = MetaCacheEntry { name: name.to_string(), ..Default::default() };
        assert_eq!(meta_cache_entry.is_in_dir(directory, "/"), want, "name {name:?} dir {directory:?}");
    };
    // root
    token("a", "", true);
    token("a/", "", true); // a directory entry: the separator is the last character
    token("a/b", "", false);
    // below a directory
    token("a/b", "a/", true);
    token("a/b/", "a/", true);
    token("a/b/c", "a/", false);
    token("b", "a/", false); // not below the directory at all
    token("a/", "a/", true);
}

#[test]
fn entry_kinds_follow_name_suffix_metadata_and_pending_state() {
    let meta_cache_entry = dir("a/");
    assert!(meta_cache_entry.is_dir() && !meta_cache_entry.is_object() && !meta_cache_entry.is_object_dir());
    let other_meta_cache_entry = live("a");
    assert!(!other_meta_cache_entry.is_dir() && other_meta_cache_entry.is_object() && !other_meta_cache_entry.is_object_dir());
    let od = live("a/");
    assert!(!od.is_dir(), "metadata makes it an object");
    assert!(od.is_object() && od.is_object_dir(), "an object whose name ends with a slash");
    let third_meta_cache_entry = pending("x");
    assert!(third_meta_cache_entry.is_object() && !third_meta_cache_entry.is_dir(), "an unresolved walk entry counts as an object");
    assert!(pending("d/").is_object_dir(), "an unresolved entry whose name ends with a slash");
    assert!(live("abc").has_prefix("ab") && !live("abc").has_prefix("b"));
}

#[test]
fn a_directory_decodes_to_a_directory_file_info_and_has_no_xl_meta() {
    let mut meta_cache_entry = dir("a/");
    let fi = meta_cache_entry.file_info("bkt").unwrap();
    assert_eq!((fi.volume.as_str(), fi.name.as_str()), ("bkt", "a/"));
    assert_eq!(fi.mode, 1u32 << 31, "os.ModeDir");
    assert!(meta_cache_entry.xlmeta().is_err(), "a directory has no xl.meta");
    let file_info_versions = meta_cache_entry.file_info_versions("bkt").unwrap();
    assert_eq!(file_info_versions.versions.len(), 1);
    assert_eq!(file_info_versions.versions[0].mode, 1u32 << 31);
}

#[test]
fn an_object_decodes_its_latest_version_and_all_versions() {
    let mut meta_cache_entry = obj("k", &[(1, 100, false), (2, 300, false), (3, 200, false)]);
    let fi = meta_cache_entry.file_info("bkt").unwrap();
    assert_eq!(fi.version_id, vid(2), "the newest mod time is the latest version");
    assert_eq!(fi.size, 10);
    assert!(!fi.deleted);
    let all = meta_cache_entry.file_info_versions("bkt").unwrap();
    let order: Vec<String> = all.versions.iter().map(|f| f.version_id.clone()).collect();
    assert_eq!(order, [vid(2), vid(3), vid(1)], "versions are newest first");
    assert_eq!(all.versions[0].is_latest, true);
    assert!(meta_cache_entry.cached.is_none(), "decoding for a file info does not keep the xl.meta");
    assert_eq!(meta_cache_entry.xlmeta().unwrap().versions.len(), 3);
    assert!(meta_cache_entry.cached.is_some(), "xlmeta() caches the decoded value on the entry");
}

#[test]
fn a_delete_marker_is_the_latest_version_when_it_is_newest() {
    let mut meta_cache_entry = deleted("k");
    assert!(meta_cache_entry.is_latest_deletemarker());
    assert!(meta_cache_entry.file_info("b").unwrap().deleted);
    let mut other_meta_cache_entry = live("k");
    assert!(!other_meta_cache_entry.is_latest_deletemarker());
    // an older delete marker below a live version does not hide the object
    let mut revived = obj("k", &[(1, 100, true), (2, 200, false)]);
    assert!(!revived.is_latest_deletemarker());
}

#[test]
fn an_entry_without_metadata_that_is_not_a_directory_has_no_xl_meta() {
    let mut meta_cache_entry = MetaCacheEntry { name: "plain".to_string(), ..Default::default() };
    assert!(meta_cache_entry.xlmeta().is_err());
    assert!(meta_cache_entry.file_info("b").is_err());
}

#[test]
fn matching_compares_names_then_directory_state_then_versions() {
    let mut meta_cache_entry = obj("k", &[(1, 100, false)]);
    let mut other_meta_cache_entry = obj("k", &[(1, 100, false)]);
    assert_eq!(meta_cache_entry.matches(&mut other_meta_cache_entry, true), (MatchSide::This, true), "identical metadata matches");

    // different names: the smaller name is preferred, never a match
    let mut third_meta_cache_entry = obj("l", &[(1, 100, false)]);
    assert_eq!(meta_cache_entry.matches(&mut third_meta_cache_entry, true), (MatchSide::This, false));
    assert_eq!(third_meta_cache_entry.matches(&mut meta_cache_entry, true), (MatchSide::Other, false));

    // two directories agree, a directory and an object do not and the directory is preferred on either side
    let mut d1 = dir("d/");
    let mut d2 = dir("d/");
    assert_eq!(d1.matches(&mut d2, true), (MatchSide::This, true));
    let mut fourth_meta_cache_entry = live("d/");
    assert_eq!(d1.matches(&mut fourth_meta_cache_entry, true), (MatchSide::This, false));
    assert_eq!(fourth_meta_cache_entry.matches(&mut d1, true), (MatchSide::Other, false));
}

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

#[test]
fn resolving_entries_that_agree_loosely_keeps_the_better_ranked_one() {
    let signed = |byte: u8| obj_edited("k", &[(1, 100, false)], move |_, header| header.signature = [byte; 4]);
    let loose = || MetadataResolutionParams { dir_quorum: 1, obj_quorum: 1, bucket: "bkt".to_string(), strict: false, ..Default::default() };
    let high = signed(2);
    let (got, ok) = es(vec![high.clone(), signed(1)]).resolve(&mut loose());
    assert!(ok);
    assert_eq!(got.unwrap().metadata, high.metadata, "the later entry ranks lower and does not replace the first");
    let (got, ok) = es(vec![signed(1), high.clone()]).resolve(&mut loose());
    assert!(ok);
    assert_eq!(got.unwrap().metadata, high.metadata, "the later entry ranks higher and replaces the first");
}

#[test]
fn forwarding_and_truncating_with_reusable_buffers_gives_the_buffers_back() {
    let reusing = || {
        let mut list = sorted(vec![live("a"), live("c"), live("e"), live("g")]);
        list.reuse = true;
        list
    };
    let mut forwarded = reusing();
    forwarded.forward_to("d");
    assert_eq!(names(&forwarded.entries), ["e", "g"]);
    let mut passed = reusing();
    passed.forward_past("c");
    assert_eq!(names(&passed.entries), ["e", "g"]);
    let mut truncated = reusing();
    truncated.truncate(1);
    assert_eq!(names(&truncated.entries), ["a"]);
}
