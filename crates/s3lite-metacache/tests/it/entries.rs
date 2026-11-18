//! Sorted listing entries: ordering, forwarding, filtering, the two-way merge, entry classification and the quorum
//! resolution of one name across several drives.
use super::common::*;
use s3lite_metacache::cmd::*;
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
    let s = es(vec![live("b"), dir("a/"), live("B"), live("c/d")]).sort();
    assert_eq!(names(&s.entries), ["B", "a/", "b", "c/d"], "byte order: upper case first");
    assert!(s.entries.is_sorted());
    assert!(!es(vec![live("b"), live("a")]).is_sorted());
    assert!(es(vec![]).is_sorted(), "an empty list is sorted");
    assert!(es(vec![live("a"), live("a")]).is_sorted(), "duplicates do not break order");
}

#[test]
fn names_and_first_found_skip_empty_slots() {
    let e = es(vec![MetaCacheEntry::default(), live("x"), MetaCacheEntry::default(), live("y")]);
    assert_eq!(e.names(), ["", "x", "", "y"]);
    let (first, n) = e.first_found();
    assert_eq!(first.map(|f| f.name.as_str()), Some("x"));
    assert_eq!(n, 2, "two slots are set");
    let blank = es(vec![MetaCacheEntry::default()]);
    let (none, n) = blank.first_found();
    assert!(none.is_none());
    assert_eq!(n, 0);
}

#[test]
fn shallow_clone_copies_the_list_but_not_the_order_dependence() {
    let a = es(vec![live("a"), live("b")]);
    let mut b = a.shallow_clone();
    b.0.pop();
    assert_eq!(a.len(), 2, "the clone is independent");
    assert_eq!(b.len(), 1);
}

#[test]
fn forward_to_keeps_entries_at_or_after_the_name() {
    let base = || sorted(vec![live("a"), live("c"), live("e")]);
    let mut s = base();
    s.forward_to("c");
    assert_eq!(names(&s.entries), ["c", "e"], "an exact match is kept");
    let mut s = base();
    s.forward_to("b");
    assert_eq!(names(&s.entries), ["c", "e"]);
    let mut s = base();
    s.forward_to("");
    assert_eq!(s.len(), 3, "an empty name does not forward");
    let mut s = base();
    s.forward_to("z");
    assert_eq!(s.len(), 0, "past the end");
}

#[test]
fn forward_past_drops_the_name_itself() {
    let base = || sorted(vec![live("a"), live("c"), live("e")]);
    let mut s = base();
    s.forward_past("c");
    assert_eq!(names(&s.entries), ["e"]);
    let mut s = base();
    s.forward_past("b");
    assert_eq!(names(&s.entries), ["c", "e"]);
    let mut s = base();
    s.forward_past("");
    assert_eq!(s.len(), 3);
}

#[test]
fn filter_prefix_keeps_the_contiguous_run_with_the_prefix() {
    let mut s = sorted(vec![live("a"), live("ab"), live("ac/x"), live("b"), live("ba")]);
    s.filter_prefix("a");
    assert_eq!(names(&s.entries), ["a", "ab", "ac/x"]);
    let mut s = sorted(vec![live("a"), live("b")]);
    s.filter_prefix("c");
    assert_eq!(s.len(), 0, "no entry has the prefix");
    let mut s = sorted(vec![live("a"), live("b")]);
    s.filter_prefix("");
    assert_eq!(s.len(), 2, "an empty prefix keeps everything");
}

#[test]
fn objects_only_and_prefixes_only_split_the_list_by_kind() {
    let all = || sorted(vec![dir("a/"), live("b"), dir("c/"), live("d")]);
    let mut s = all();
    s.filter_objects_only();
    assert_eq!(names(&s.entries), ["b", "d"]);
    let mut s = all();
    s.filter_prefixes_only();
    assert_eq!(names(&s.entries), ["a/", "c/"]);
}

#[test]
fn filter_recursive_entries_keeps_one_level_below_the_prefix() {
    let all = || sorted(vec![live("a"), dir("a/"), live("a/b"), dir("a/b/"), live("a/b/c"), live("b")]);
    let mut s = all();
    s.filter_recursive_entries("a/", "/");
    assert_eq!(names(&s.entries), ["a/", "a/b"], "entries without a separator below the prefix");
    let mut s = all();
    s.filter_recursive_entries("", "/");
    assert_eq!(names(&s.entries), ["a", "b"], "root listing: names without a separator");
}

#[test]
fn truncate_caps_the_list_and_ignores_a_larger_cap() {
    let mut s = sorted(vec![live("a"), live("b"), live("c")]);
    s.truncate(2);
    assert_eq!(names(&s.entries), ["a", "b"]);
    s.truncate(10);
    assert_eq!(s.len(), 2);
    s.truncate(0);
    assert_eq!(s.len(), 0);
    assert!(s.entries().is_empty());
}

#[test]
fn merging_two_sorted_lists_interleaves_and_drops_identical_entries() {
    let mut a = sorted(vec![live("a"), live("c"), live("e")]);
    let b = sorted(vec![live("b"), live("c"), live("f")]);
    a.merge(b, -1);
    assert_eq!(names(&a.entries), ["a", "b", "c", "e", "f"], "the identical c appears once");
}

#[test]
fn merging_keeps_both_when_the_same_name_has_different_metadata_other_first() {
    // pinned (same in the Go source): the doc says "the entry from m is placed first", the code places the other list's
    // entry first because only identical name+metadata pairs are collapsed.
    let mut a = sorted(vec![obj("x", &[(1, 100, false)])]);
    let b = sorted(vec![obj("x", &[(1, 100, false), (2, 200, false)])]);
    let a_meta = a.entries[0].metadata.clone();
    let b_meta = b.entries[0].metadata.clone();
    assert_ne!(a_meta, b_meta);
    a.merge(b, -1);
    assert_eq!(names(&a.entries), ["x", "x"]);
    assert_eq!(a.entries[0].metadata, b_meta, "the other list's entry comes first");
    assert_eq!(a.entries[1].metadata, a_meta);
}

#[test]
fn merging_with_a_limit_stops_the_interleave_at_the_limit() {
    let mut a = sorted(vec![live("a"), live("c"), live("e")]);
    let b = sorted(vec![live("b"), live("d"), live("f")]);
    a.merge(b, 3);
    assert_eq!(names(&a.entries), ["a", "b", "c"]);
}

#[test]
fn merging_does_not_cap_the_tail_and_a_zero_limit_drops_it() {
    // pinned quirks (same in Go): the limit only stops the interleave loop; the leftover tail is appended whole when
    // the limit was not reached, and with limit 0 the tail is never appended.
    let mut a = sorted(vec![live("a"), live("c"), live("e")]);
    let b = sorted(vec![live("b")]);
    a.merge(b, 3);
    assert_eq!(names(&a.entries), ["a", "b", "c", "e"], "four entries for a limit of three");

    let mut z = sorted(vec![live("a"), live("c")]);
    z.merge(sorted(vec![live("b")]), 0);
    assert_eq!(names(&z.entries), ["a", "b"], "limit 0: the tail c is dropped");
}

#[test]
fn merging_with_an_empty_side_returns_the_other() {
    let mut a = sorted(vec![]);
    a.merge(sorted(vec![live("x"), live("y")]), -1);
    assert_eq!(names(&a.entries), ["x", "y"]);
    let mut b = sorted(vec![live("x")]);
    b.merge(sorted(vec![]), -1);
    assert_eq!(names(&b.entries), ["x"]);
}

#[test]
fn a_name_is_in_a_directory_when_no_separator_follows_the_directory() {
    let t = |name: &str, directory: &str, want: bool| {
        let e = MetaCacheEntry { name: name.to_string(), ..Default::default() };
        assert_eq!(e.is_in_dir(directory, "/"), want, "name {name:?} dir {directory:?}");
    };
    // root
    t("a", "", true);
    t("a/", "", true); // a directory entry: the separator is the last character
    t("a/b", "", false);
    // below a directory
    t("a/b", "a/", true);
    t("a/b/", "a/", true);
    t("a/b/c", "a/", false);
    t("b", "a/", false); // not below the directory at all
    t("a/", "a/", true);
}

#[test]
fn entry_kinds_follow_name_suffix_metadata_and_pending_state() {
    let d = dir("a/");
    assert!(d.is_dir() && !d.is_object() && !d.is_object_dir());
    let o = live("a");
    assert!(!o.is_dir() && o.is_object() && !o.is_object_dir());
    let od = live("a/");
    assert!(!od.is_dir(), "metadata makes it an object");
    assert!(od.is_object() && od.is_object_dir(), "an object whose name ends with a slash");
    let p = pending("x");
    assert!(p.is_object() && !p.is_dir(), "an unresolved walk entry counts as an object");
    assert!(live("abc").has_prefix("ab") && !live("abc").has_prefix("b"));
}

#[test]
fn a_directory_decodes_to_a_directory_file_info_and_has_no_xl_meta() {
    let mut d = dir("a/");
    let fi = d.file_info("bkt").unwrap();
    assert_eq!((fi.volume.as_str(), fi.name.as_str()), ("bkt", "a/"));
    assert_eq!(fi.mode, 1u32 << 31, "os.ModeDir");
    assert!(d.xlmeta().is_err(), "a directory has no xl.meta");
    let v = d.file_info_versions("bkt").unwrap();
    assert_eq!(v.versions.len(), 1);
    assert_eq!(v.versions[0].mode, 1u32 << 31);
}

#[test]
fn an_object_decodes_its_latest_version_and_all_versions() {
    let mut o = obj("k", &[(1, 100, false), (2, 300, false), (3, 200, false)]);
    let fi = o.file_info("bkt").unwrap();
    assert_eq!(fi.version_id, vid(2), "the newest mod time is the latest version");
    assert_eq!(fi.size, 10);
    assert!(!fi.deleted);
    let all = o.file_info_versions("bkt").unwrap();
    let order: Vec<String> = all.versions.iter().map(|f| f.version_id.clone()).collect();
    assert_eq!(order, [vid(2), vid(3), vid(1)], "versions are newest first");
    assert_eq!(all.versions[0].is_latest, true);
    assert!(o.cached.is_none(), "decoding for a file info does not keep the xl.meta");
    assert_eq!(o.xlmeta().unwrap().versions.len(), 3);
    assert!(o.cached.is_some(), "xlmeta() caches the decoded value on the entry");
}

#[test]
fn a_delete_marker_is_the_latest_version_when_it_is_newest() {
    let mut d = deleted("k");
    assert!(d.is_latest_deletemarker());
    assert!(d.file_info("b").unwrap().deleted);
    let mut l = live("k");
    assert!(!l.is_latest_deletemarker());
    // an older delete marker below a live version does not hide the object
    let mut revived = obj("k", &[(1, 100, true), (2, 200, false)]);
    assert!(!revived.is_latest_deletemarker());
}

#[test]
fn an_entry_without_metadata_that_is_not_a_directory_has_no_xl_meta() {
    let mut e = MetaCacheEntry { name: "plain".to_string(), ..Default::default() };
    assert!(e.xlmeta().is_err());
    assert!(e.file_info("b").is_err());
}

#[test]
fn matching_compares_names_then_directory_state_then_versions() {
    unsafe {
        let mut a = obj("k", &[(1, 100, false)]);
        let mut b = obj("k", &[(1, 100, false)]);
        let (prefer, ok) = a.matches(&mut b, true);
        assert!(ok, "identical metadata matches");
        assert_eq!(prefer as *const _, &a as *const MetaCacheEntry);

        // different names: the smaller name is returned, never a match
        let mut c = obj("l", &[(1, 100, false)]);
        let (prefer, ok) = a.matches(&mut c, true);
        assert!(!ok);
        assert_eq!((*prefer).name, "k");
        let (prefer, ok) = c.matches(&mut a, true);
        assert!(!ok);
        assert_eq!((*prefer).name, "k");

        // no other entry
        let (prefer, ok) = a.matches(std::ptr::null_mut(), true);
        assert!(!ok);
        assert_eq!(prefer as *const _, &a as *const MetaCacheEntry);

        // two directories agree, a directory and an object do not
        let mut d1 = dir("d/");
        let mut d2 = dir("d/");
        assert!(d1.matches(&mut d2, true).1);
        let mut o = live("d/");
        let (prefer, ok) = d1.matches(&mut o, true);
        assert!(!ok);
        assert_eq!(prefer as *const _, &d1 as *const MetaCacheEntry, "the directory is preferred");
    }
}

#[test]
fn matching_prefers_the_entry_with_the_newest_latest_version_when_version_counts_differ() {
    unsafe {
        let mut old = obj("k", &[(1, 100, false)]);
        let mut new = obj("k", &[(1, 100, false), (2, 200, false)]);
        let (prefer, ok) = old.matches(&mut new, true);
        assert!(!ok);
        assert_eq!(prefer as *const _, &new as *const MetaCacheEntry, "newer latest mod time wins");
        let (prefer, ok) = new.matches(&mut old, true);
        assert!(!ok);
        assert_eq!(prefer as *const _, &new as *const MetaCacheEntry);
    }
}

#[test]
fn matching_with_unreadable_metadata_answers_nothing() {
    unsafe {
        let mut a = live("k");
        let mut broken = MetaCacheEntry { name: "k".to_string(), metadata: vec![1, 2, 3], ..Default::default() };
        let (prefer, ok) = a.matches(&mut broken, true);
        assert!(!ok);
        assert!(prefer.is_null(), "neither side can be preferred");
    }
}

fn params(dir_q: i32, obj_q: i32) -> MetadataResolutionParams {
    MetadataResolutionParams { dir_quorum: dir_q, obj_quorum: obj_q, bucket: "bkt".to_string(), strict: false, ..Default::default() }
}

#[test]
fn resolving_directories_needs_the_directory_quorum() {
    let mut r = params(2, 1);
    let (got, ok) = es(vec![dir("d/"), dir("d/")]).resolve(&mut r);
    assert!(ok);
    assert_eq!(got.unwrap().name, "d/");
    let (got, ok) = es(vec![dir("d/"), MetaCacheEntry::default()]).resolve(&mut params(2, 1));
    assert!(!ok && got.is_none(), "one directory out of two drives is below the quorum of two");
    let (got, ok) = es(vec![dir("d/"), MetaCacheEntry::default()]).resolve(&mut params(1, 1));
    assert!(ok && got.is_some(), "quorum of one");
}

#[test]
fn resolving_agreeing_objects_returns_the_first_unchanged() {
    let a = live("k");
    let want = a.metadata.clone();
    let (got, ok) = es(vec![a.clone(), a.clone(), a]).resolve(&mut params(1, 2));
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
