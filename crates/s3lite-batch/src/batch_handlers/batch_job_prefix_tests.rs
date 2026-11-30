//! How the prefix field of a job is read: one prefix as a string, or several as a list.
#![warn(unused_must_use)]

use super::*;

#[test]
fn one_prefix_written_as_a_string_becomes_a_list_of_one() {
    let prefixes: BatchJobPrefix = serde_json::from_str("\"photos/2023/\"").expect("a prefix given as a string");
    assert_eq!(prefixes.prefixes(), vec!["photos/2023/".to_string()], "the job walks the one prefix it was given");
}

#[test]
fn several_prefixes_keep_the_order_they_were_named_in() {
    let prefixes: BatchJobPrefix = serde_json::from_str("[\"b/\",\"a/\"]").expect("prefixes given as a list");
    assert_eq!(prefixes.prefixes(), vec!["b/".to_string(), "a/".to_string()], "the submitter decides the order the prefixes are walked in");
}

#[test]
fn no_prefix_at_all_stays_no_prefix() {
    let prefixes: BatchJobPrefix = serde_json::from_str("[]").expect("an empty list of prefixes");
    assert!(prefixes.prefixes().is_empty(), "an empty list names no prefix, so the whole bucket is taken");
    assert!(BatchJobPrefix::default().prefixes().is_empty(), "a job that says nothing about prefixes names none");
}

#[test]
fn a_prefix_that_is_neither_a_string_nor_a_list_is_refused() {
    let error = serde_json::from_str::<BatchJobPrefix>("5").expect_err("a number is not a prefix");
    assert!(error.to_string().contains("untagged enum Raw"), "the submitter is told which shape was expected: {error}");
}

#[test]
fn the_prefixes_of_a_job_are_written_back_as_the_list_they_are() {
    let prefixes = BatchJobPrefix(vec!["a/".to_string()]);
    assert_eq!(serde_json::to_string(&prefixes).expect("a prefix list is writable"), "[\"a/\"]", "a job saved with its prefixes keeps them as a list");
}
