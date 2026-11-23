//! Notification vocabulary: errors, the wire form of events, mutable access to the rule containers and ARN corner cases.
use crate::common::{Targets, tid};
use s3lite_bucket_rules::internal::event::{TargetID, TargetLookup};
use anyhow::anyhow;
use s3lite_bucket_rules::internal::event::{
    ARN, ErrARNNotFound, ErrDuplicateEventName, ErrDuplicateQueueConfiguration,
    ErrFilterNamePrefix, ErrFilterNameSuffix, ErrInvalidARN, ErrInvalidEventName,
    ErrInvalidFilterName, ErrInvalidFilterValue, ErrUnknownRegion, ErrUnsupportedConfiguration,
    Event, Log, Name, OBJECT_CREATED_ALL, OBJECT_CREATED_PUT, Queue, Rules, RulesMap, TargetIDSet,
    arn, errors, event, is_event_error, name, new_target_id_set, parse_arn, parse_config,
    parse_name, rules,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_bucket_rules::internal::pubsub::Maskable;
use std::collections::HashMap;
use std::sync::Arc;

fn queue_with_events(names: &[&str]) -> Queue {
    let mut queue = Queue::default();
    queue.common.events = names.iter().map(|name| parse_name(name).expect("a known event name")).collect();
    queue.arn = parse_arn("arn:minio:sqs::1:webhook").expect("an ARN");
    queue
}

#[test]
fn every_event_error_says_what_it_is_and_is_recognised() {
    let errors: Vec<(anyhow::Error, &str)> = vec![
        (ErrInvalidFilterName { filter_name: "middle".into() }.into(), "invalid filter name 'middle'"),
        (ErrFilterNamePrefix {}.into(), "more than one prefix in filter rule"),
        (ErrFilterNameSuffix {}.into(), "more than one suffix in filter rule"),
        (ErrInvalidFilterValue { filter_value: "..".into() }.into(), "invalid filter value '..'"),
        (ErrDuplicateEventName { event_name: OBJECT_CREATED_PUT }.into(), "duplicate event name 's3:ObjectCreated:Put' found"),
        (ErrUnsupportedConfiguration {}.into(), "topic or cloud function configuration is not supported"),
        (ErrUnknownRegion { region: "mars".into() }.into(), "unknown region 'mars'"),
        (ErrARNNotFound { arn: parse_arn("arn:minio:sqs::1:webhook").expect("an ARN") }.into(), "ARN 'arn:minio:sqs::1:webhook' not found"),
        (ErrInvalidARN { arn: "nonsense".into() }.into(), "invalid ARN 'nonsense'"),
        (ErrInvalidEventName { name: "s3:Nope".into() }.into(), "invalid event name 's3:Nope'"),
    ];
    for (error, message) in errors {
        assert_eq!(error.to_string(), message);
        assert!(is_event_error(&error), "{message}");
    }
    let duplicate: anyhow::Error = ErrDuplicateQueueConfiguration { queue: queue_with_events(&["s3:ObjectCreated:Put"]) }.into();
    assert!(duplicate.to_string().starts_with("duplicate queue configuration <QueueConfiguration>"), "{duplicate}");
    assert!(is_event_error(&duplicate));
    assert!(!is_event_error(&anyhow::anyhow!("something else")));
    assert_eq!(ErrInvalidFilterValue::default().error(), "invalid filter value ''");
}

#[test]
fn events_are_written_with_sorted_maps_and_without_empty_sizes() {
    let mut event = Event { event_name: OBJECT_CREATED_PUT, ..Default::default() };
    event.s3.object.key = "a.txt".into();
    event.s3.object.user_metadata = HashMap::from([("b".to_string(), "2".to_string()), ("a".to_string(), "1".to_string())]);
    event.request_parameters = HashMap::from([("z".to_string(), "1".to_string()), ("y".to_string(), "2".to_string())]);
    let text = serde_json::to_string(&event).expect("serialize");
    assert!(text.find("\"a\":\"1\"").expect("a") < text.find("\"b\":\"2\"").expect("b"), "{text}");
    assert!(text.find("\"y\":\"2\"").expect("y") < text.find("\"z\":\"1\"").expect("z"), "{text}");
    assert!(!text.contains("\"size\""), "a zero size is left out: {text}");
    event.s3.object.size = 7;
    assert!(serde_json::to_string(&event).expect("serialize").contains("\"size\":7"));
    let log = Log { event_name: OBJECT_CREATED_PUT, key: "bucket/a.txt".into(), records: vec![event] };
    let text = serde_json::to_string(&log).expect("serialize");
    assert!(text.starts_with("{\"EventName\":\"s3:ObjectCreated:Put\",\"Key\":\"bucket/a.txt\",\"Records\":["), "{text}");
    let back: Log = serde_json::from_str(&text).expect("deserialize");
    assert_eq!((back.key.as_str(), back.records.len(), back.records[0].s3.object.size), ("bucket/a.txt", 1, 7));
}

#[test]
fn names_and_events_answer_the_mask_query_for_the_pubsub() {
    let event = Event { event_name: OBJECT_CREATED_PUT, ..Default::default() };
    assert_eq!((event.mask(), Maskable::mask(&event)), (OBJECT_CREATED_PUT.mask(), OBJECT_CREATED_PUT.mask()));
    assert_eq!(Maskable::mask(&OBJECT_CREATED_ALL), OBJECT_CREATED_ALL.mask());
}

#[test]
fn unknown_names_print_as_nothing() {
    assert_eq!(Name(999).string(), "");
    assert_eq!(Name(999).to_string(), "");
    assert_eq!(Name(999).expand(), vec![Name(999)]);
}

#[test]
fn the_rule_containers_can_be_changed_through_their_maps() {
    let mut rules = Rules::new();
    rules.insert("a/*".to_string(), new_target_id_set(&[tid("1", "x")]));
    assert!(rules.match_simple("a/b"));
    let mut set = TargetIDSet::default();
    set.insert(tid("2", "x"));
    assert_eq!(set.len(), 1);
    let mut map = RulesMap::default();
    map.insert(OBJECT_CREATED_PUT, rules);
    assert!(map.match_simple(OBJECT_CREATED_PUT, "a/b"));
}

#[test]
fn the_target_lookup_can_be_a_reference_or_an_arc() {
    let targets = Targets::of(&[tid("1", "webhook")]);
    let known = tid("1", "webhook");
    let unknown = tid("2", "webhook");
    assert!(TargetLookup::exists(&&targets, &known) && !TargetLookup::exists(&&targets, &unknown));
    let shared = Arc::new(targets);
    assert!(TargetLookup::exists(&shared, &known) && !TargetLookup::exists(&shared, &unknown));
}

#[test]
fn arns_with_missing_parts_print_and_parse_as_documented() {
    let arn = |id: &str, name: &str, region: &str| ARN { target_id: tid(id, name), region: region.to_string() };
    assert_eq!(arn("", "", "").string(), "");
    assert_eq!(arn("", "", "r").string(), "arn:minio:sqs:r::");
    assert_eq!(arn("i", "", "").string(), "arn:minio:sqs::i:");
    assert_eq!(arn("", "n", "").string(), "arn:minio:sqs:::n");
    assert!(parse_arn("arn:minio:sqs:r::t").is_err(), "no id");
    assert!(parse_arn("arn:minio:sqs:r:i:").is_err(), "no type");
}

#[test]
fn two_queues_differing_only_in_the_region_are_duplicates_when_the_first_has_none() {
    let queue = |arn: &str| {
        format!("<QueueConfiguration><Id>q</Id><Queue>{arn}</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration>")
    };
    let known = Targets::of(&[tid("1", "webhook")]);
    let parse = |first: &str, second: &str| {
        let body = format!("{}{}", queue(first), queue(second));
        parse_config(format!("<NotificationConfiguration>{body}</NotificationConfiguration>").as_bytes(), "", &known)
    };
    let error = parse("arn:minio:sqs::1:webhook", "arn:minio:sqs:us-east-1:1:webhook").expect_err("the same queue twice");
    assert!(error.to_string().contains("duplicate queue configuration"), "{error}");
    let error = parse("arn:minio:sqs:us-east-1:1:webhook", "arn:minio:sqs:us-east-1:1:webhook").expect_err("the same queue twice");
    assert!(error.to_string().contains("duplicate queue configuration"), "{error}");
    parse("arn:minio:sqs:us-east-1:1:webhook", "arn:minio:sqs::1:webhook").expect("a region on the first queue only keeps them apart");
}

#[test]
fn topic_configurations_are_not_supported() {
    let document = "<NotificationConfiguration><TopicConfiguration><Topic>arn:x</Topic></TopicConfiguration></NotificationConfiguration>";
    let error = parse_config(document.as_bytes(), "", &Targets::of(&[])).expect_err("topics are unsupported");
    assert!(error.to_string().contains("not supported"), "{error}");
}

#[test]
fn arns_and_names_in_json_must_be_strings() {
    assert!(serde_json::from_str::<ARN>("42").is_err());
    assert!(serde_json::from_str::<TargetID>("42").is_err());
    assert!(serde_json::from_str::<Name>("42").is_err());
}
