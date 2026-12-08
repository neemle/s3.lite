use crate::common::*;
use s3lite_metacache::cmd::*;
use std::sync::Arc;

pub(super) fn es(entries: Vec<MetaCacheEntry>) -> MetaCacheEntries {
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
    // pinned (same in the reference source): the doc says "the entry from m is placed first", the code places the other
    // list's entry first because only identical name+metadata pairs are collapsed.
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
    // pinned quirks (same in the reference): the limit only stops the interleave loop; the leftover tail is appended
    // whole when the limit was not reached, and with limit 0 the tail is never appended.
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
