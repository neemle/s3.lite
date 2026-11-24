use crate::it_tests::common::*;
use crate::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::FileInfo;
use std::sync::Arc;
use crate::it_tests::options::prefix_gather::{block_fi, gather, skip};

#[test]
fn a_marker_beyond_the_last_block_is_eof_and_a_missing_block_is_unexpected_eof() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let mut list_path_options = opts("b");
    list_path_options.marker = "zz".to_string();
    let (_, error) = list_path_options.find_first_part(&file_info);
    assert!(is_eof(&error.unwrap()), "past the end of the stream");

    // the block that would hold the marker has not been written yet
    let partial = block_fi(&[("a", "f", false)]);
    let (n, error) = list_path_options.find_first_part(&partial);
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn an_empty_end_of_stream_block_means_the_listing_found_nothing() {
    let file_info = block_fi(&[("", "", true)]);
    let mut list_path_options = opts("b");
    list_path_options.marker = "a".to_string();
    let (n, error) = list_path_options.find_first_part(&file_info);
    assert_eq!(n, 0);
    assert!(error.is_some(), "file not found");
}

#[test]
fn block_info_is_read_back_from_the_metadata_key_of_its_number() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", true)]);
    let metacache_block_info = get_metacache_block_info(&file_info, 1).unwrap();
    assert_eq!((metacache_block_info.first.as_str(), metacache_block_info.last.as_str(), metacache_block_info.eos), ("g", "m", true));
    let missing = get_metacache_block_info(&file_info, 2);
    assert!(format!("{:#}", missing.err().unwrap()).contains("unexpected EOF"));
    let mut bad = FileInfo::default();
    bad.metadata.insert("x-s3lite-internal--metacache-part-0".to_string(), "not json".to_string());
    assert!(get_metacache_block_info(&bad, 0).is_err(), "corrupt block info is an error, not a panic");
}

#[test]
fn block_ranges_answer_whether_a_prefix_lies_before_or_after_them() {
    let metacache_block = MetacacheBlock { first: "d".to_string(), last: "m".to_string(), ..Default::default() };
    assert!(!metacache_block.past_prefix(""), "no prefix: never past");
    assert!(metacache_block.past_prefix("a"), "the block starts after the prefix");
    assert!(!metacache_block.past_prefix("d"), "the block starts with the prefix");
    assert!(!metacache_block.past_prefix("e"));
    assert!(!metacache_block.ended_prefix(""));
    assert!(metacache_block.ended_prefix("a"), "the block's last name sorts after the prefix");
    assert!(!metacache_block.ended_prefix("m"));
}

#[test]
fn block_info_serializes_with_short_keys_and_eos_only_when_set() {
    let metacache_block = MetacacheBlock { n: 3, first: "a".to_string(), last: "b".to_string(), ..Default::default() };
    let kv = metacache_block.header_kv();
    assert_eq!(kv.get("x-s3lite-internal--metacache-part-3").map(String::as_str), Some(r#"{"f":"a","l":"b"}"#));
    let other_metacache_block = MetacacheBlock { n: 0, eos: true, ..Default::default() };
    assert_eq!(other_metacache_block.header_kv().values().next().unwrap(), r#"{"f":"","l":"","eos":true}"#);
}

#[test]
fn an_object_directory_that_is_a_delete_marker_is_hidden_unless_the_listing_is_versioned() {
    let mut list_path_options = opts("b");
    assert!(!skip(&list_path_options, live("d/")), "an object directory that is not a delete marker is an object");
    assert!(skip(&list_path_options, deleted("d/")), "hidden like a directory");
    list_path_options.versioned = true;
    assert!(!skip(&list_path_options, deleted("d/")), "versioned listings show it, and a delete marker below a directory name is not dropped as deleted");
}

#[test]
fn a_directory_is_not_an_object_whose_versions_could_all_be_free_versions() {
    let mut list_path_options = opts("b");
    list_path_options.include_directories = true;
    list_path_options.incl_deleted = true;
    assert!(!skip(&list_path_options, dir("a/")));
}

#[test]
fn a_replication_config_alone_asks_the_env_whether_to_skip() {
    let entry = Arc::new(FakeEnv::default());
    let mut list_path_options = opts("b");
    list_path_options.host = Some(entry.clone());
    list_path_options.replication.config = Some(Default::default());
    assert!(!skip(&list_path_options, live("replicated")));
    assert_eq!(*entry.trigger_calls.lock().unwrap(), vec!["replicated".to_string()]);
}

#[tokio::test]
async fn an_unlimited_gather_keeps_everything() {
    let list_path_options = opts("b");
    let (res, error) = gather(&list_path_options, (0..30).map(|n| live(&format!("e{n:02}"))).collect()).await;
    assert_eq!(res.len(), 30);
    assert!(is_eof(&error.unwrap()));
}

#[tokio::test]
async fn gather_remembers_the_last_skipped_name_only_while_it_has_too_few_results() {
    let mut list_path_options = opts("b");
    list_path_options.limit = 2;
    let (res, _) = gather(&list_path_options, vec![dir("a/"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "c/", "fewer results than the limit: the skipped name is the marker to resume at");
    let (res, _) = gather(&list_path_options, vec![live("a"), live("b"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "enough results: skipped names no longer matter");
    list_path_options.limit = 0;
    let (res, _) = gather(&list_path_options, vec![live("a"), dir("c/")]).await;
    assert_eq!(res.last_skipped_entry, "", "without a limit nothing is remembered");
}

#[tokio::test]
async fn entries_that_arrive_after_the_listing_was_given_up_are_ignored() {
    env();
    let list_path_options = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = list_path_options.gather_results(&context, receiver);
    context.cancel();
    let (_, error) = f().await;
    assert!(error.is_some());
    sender.send(live("late-1")).await.unwrap();
    sender.send(live("late-2")).await.unwrap();
    drop(sender);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await; // the collector drains and drops what came late
}

#[tokio::test]
async fn nobody_is_told_the_results_of_a_listing_whose_context_ended_before_its_input() {
    env();
    let list_path_options = opts("b");
    let context = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(8);
    let f = list_path_options.gather_results(&context, receiver);
    sender.send(live("a")).await.unwrap();
    context.cancel();
    drop(sender);
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    let (res, error) = f().await;
    assert!(res.entries.is_empty() && error.is_some(), "the cancellation, not the results");
}

#[test]
fn damaged_and_unusual_block_descriptions_are_searched_through() {
    let part = |n: usize, json: &str| (format!("x-s3lite-internal--metacache-part-{n}"), json.to_string());
    let info = |parts: &[(usize, &str)]| {
        let mut file_info = FileInfo::default();
        file_info.metadata.extend(parts.iter().map(|(n, json)| part(*n, json)));
        file_info
    };
    let mut list_path_options = opts("b");
    list_path_options.marker = "a".to_string();

    // a block description that is not JSON does not settle anything; the next block is looked at
    let (n, error) = list_path_options.find_first_part(&info(&[(0, "not json"), (1, r#"{"f":"a","l":"c"}"#)]));
    assert_eq!((n, error.is_none()), (1, true));
    // the last block of a stream with an empty first name: the last name is looked at
    let (n, error) = list_path_options.find_first_part(&info(&[(0, r#"{"f":"","l":"zz","eos":true}"#)]));
    assert_eq!((n, error.is_none()), (0, true));
    // an empty block that is not the end of the stream settles nothing
    let (n, error) = list_path_options.find_first_part(&info(&[(0, r#"{"f":"","l":""}"#)]));
    assert_eq!(n, -1);
    assert!(format!("{:#}", error.unwrap()).contains("unexpected EOF"));
}

#[test]
fn the_search_for_the_first_block_prints_its_steps_when_the_host_has_debug_output_on() {
    let file_info = block_fi(&[("a", "f", false), ("g", "m", false), ("n", "z", true)]);
    let mut list_path_options = opts("b");
    list_path_options.host = Some(Arc::new(DebugHost));
    list_path_options.marker = "k".to_string();
    assert_eq!(list_path_options.find_first_part(&file_info).0, 1);
    list_path_options.marker = "zz".to_string();
    assert!(is_eof(&list_path_options.find_first_part(&file_info).1.unwrap()));
    list_path_options.marker = "n0".to_string();
    assert_eq!(list_path_options.find_first_part(&block_fi(&[("a", "f", false)])).0, -1);
}

#[tokio::test]
async fn a_collector_that_dies_ends_the_listing_with_an_error_instead_of_leaving_it_waiting() {
    env();
    let mut list_path_options = opts("b");
    list_path_options.lifecycle = Some(Arc::new(Default::default())); // makes the host hook decide about every entry
    let (sender, receiver) = tokio::sync::mpsc::channel(4);
    let f = list_path_options.gather_results(&ctx(), receiver);
    sender.send(live("panic-entry")).await.unwrap(); // the hook of the shared host panics on this name
    drop(sender);
    let (res, error) = f().await;
    assert!(res.entries.is_empty());
    assert!(error.is_some(), "no results and an error: the collector is gone");
}

#[test]
fn formatted_debug_output_is_printed_only_when_the_host_asks_for_it() {
    let quiet = opts("b");
    quiet.debugf("listing %s", &[&"quietly"]);
    let mut loud = opts("b");
    loud.host = Some(Arc::new(DebugHost));
    loud.debugf("listing %s of %d entries", &[&"loudly", &3]);
    loud.debugln(&[&"and a line"]);
}
