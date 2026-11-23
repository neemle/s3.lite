//! Panic paths: bucket configuration documents come straight from the network, so malformed, truncated, hostile or
//! oddly encoded input must come back as an error and never unwind. Each parser is fed the same corpus.
use crate::common::{Targets, tid};
use s3lite_bucket_rules::domain::bucket_rules::{cors, replication, versioning};
use s3lite_bucket_rules::internal::bucket::encryption::parse_bucket_sse_config;
use s3lite_bucket_rules::internal::bucket::lifecycle::parse_lifecycle_config;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_bucket_rules::internal::event::{parse_arn, parse_target_id, parse_config, parse_name};
use s3lite_testkit::catch_panic;

/// Malformed inputs every parser has to survive; none of them is a valid configuration for any root element.
fn corpus() -> Vec<Vec<u8>> {
    let deep = nested(5000);
    vec![
        Vec::new(),
        b"   ".to_vec(),
        b"<".to_vec(),
        b"<?xml".to_vec(),
        b"<<<<>>>>".to_vec(),
        b"</Rule>".to_vec(),
        b"<Rule><ID>unterminated".to_vec(),
        b"<Rule></Other>".to_vec(),
        b"\xff\xfe\x00<\x00".to_vec(),
        vec![0xC3, 0x28, 0xA0, 0xA1, 0xE2, 0x28, 0xA1],
        b"<!DOCTYPE x [<!ENTITY a \"&a;&a;&a;\">]><x>&a;</x>".to_vec(),
        b"<x>&#xFFFFFFFF;&#0;&bogus;</x>".to_vec(),
        b"<![CDATA[never closed".to_vec(),
        b"\0\0\0\0".to_vec(),
        deep.into_bytes(),
        "<Status>\u{0}\u{1}\u{7f}</Status>".as_bytes().to_vec(),
    ]
}

fn nested(depth: usize) -> String {
    format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth))
}

fn assert_errors_without_panicking<T>(name: &str, parse: impl Fn(&[u8]) -> anyhow::Result<T>) {
    for (i, input) in corpus().iter().enumerate() {
        let outcome =
            catch_panic(|| parse(input)).unwrap_or_else(|message| panic!("{name} panicked on corpus[{i}]: {message}"));
        assert!(outcome.is_err(), "{name} accepted corpus[{i}] {:?}", String::from_utf8_lossy(input));
    }
}

#[test]
fn lifecycle_parser_never_panics() {
    assert_errors_without_panicking("lifecycle", |document| parse_lifecycle_config(document));
}

#[test]
fn replication_parser_never_panics() {
    assert_errors_without_panicking("replication", |document| {
        let config = replication::parse_config(&mut &*document)?;
        anyhow::ensure!(!config.rules.is_empty(), "no rule in the document");
        Ok(config)
    });
}

#[test]
fn versioning_parser_never_panics() {
    assert_errors_without_panicking("versioning", |document| versioning::parse_config(&mut &*document));
}

#[test]
fn object_lock_parsers_never_panic() {
    assert_errors_without_panicking("lock config", |document| lock::parse_object_lock_config(&mut &*document));
    assert_errors_without_panicking("lock legal hold", |document| lock::parse_object_legal_hold(&mut &*document));
    assert_errors_without_panicking("lock retention", |document| {
        let object_retention = lock::parse_object_retention(&mut &*document)?;
        anyhow::ensure!(object_retention.mode.valid(), "no retention in the document");
        Ok(object_retention)
    });
}

#[test]
fn cors_parser_never_panics() {
    assert_errors_without_panicking("cors", |document| cors::parse_bucket_cors_config(document));
}

#[test]
fn bucket_encryption_parser_never_panics() {
    assert_errors_without_panicking("sse", |document| parse_bucket_sse_config(document));
}

#[test]
fn notification_parser_never_panics() {
    let targets = Targets::of(&[tid("1", "webhook")]);
    assert_errors_without_panicking("notification", |document| {
        let config = parse_config(document, "", &targets)?;
        anyhow::ensure!(!config.queue_list.is_empty(), "no queue in the document");
        Ok(config)
    });
}

#[test]
fn identifier_parsers_never_panic_on_hostile_strings() {
    let hostile = [
        "",
        ":",
        "::::::",
        "arn:minio:sqs:::::",
        "arn:minio:sqs:a:b:c:d:e:f",
        "\u{0}",
        "é:ü",
        "s3:",
        &"a:".repeat(10_000),
    ];
    for test_hostile in hostile {
        let outcomes = catch_panic(|| (parse_arn(test_hostile).is_ok(), parse_target_id(test_hostile).is_ok(), parse_name(test_hostile).is_ok()));
        assert!(outcomes.is_ok(), "{:?}", outcomes);
    }
}

#[test]
fn reader_failures_are_errors_not_panics() {
    struct Broken;
    impl std::io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "reset by peer"))
        }
    }
    assert!(catch_panic(|| parse_lifecycle_config(Broken).is_err()).unwrap());
    assert!(catch_panic(|| replication::parse_config(&mut Broken).is_err()).unwrap());
    assert!(catch_panic(|| lock::parse_object_lock_config(&mut Broken).is_err()).unwrap());
    assert!(catch_panic(|| cors::parse_bucket_cors_config(Broken).is_err()).unwrap());
    assert!(catch_panic(|| parse_bucket_sse_config(Broken).is_err()).unwrap());
}

/// A stack overflow aborts the process instead of unwinding, so this runs every parser on a small stack (the size of a
/// runtime worker thread) with a document nested far deeper than any limit; surviving it is the assertion.
#[test]
fn very_deep_documents_do_not_exhaust_the_stack() {
    let doc = nested(200_000);
    let targets = Targets::of(&[]);
    let worker = std::thread::Builder::new().stack_size(1 << 20).spawn(move || {
        let doc_bytes = doc.as_bytes();
        
        parse_lifecycle_config(doc_bytes).is_err()
            && cors::parse_bucket_cors_config(doc_bytes).is_err()
            && parse_bucket_sse_config(doc_bytes).is_err()
            && versioning::parse_config(&mut &*doc_bytes).is_err()
            && lock::parse_object_lock_config(&mut &*doc_bytes).is_err()
            && replication::parse_config(&mut &*doc_bytes).map(|config| config.rules.is_empty()).unwrap_or(true)
            && parse_config(doc_bytes, "", &targets).map(|config| config.queue_list.is_empty()).unwrap_or(true)
    });
    assert!(worker.unwrap().join().expect("no parser may unwind"), "no parser accepts a 200000 level document");
}
