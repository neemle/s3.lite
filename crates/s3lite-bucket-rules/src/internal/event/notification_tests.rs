use super::*;
use crate::internal::pubsub::Maskable;
use std::collections::HashMap;
use std::io::{self, Read};
use std::sync::Arc;

fn target(key: &str) -> TargetID {
    parse_target_id(key).unwrap()
}

#[test]
fn event_names_and_destination_identifiers_keep_their_serialized_values() {
    let created = parse_name("s3:ObjectCreated:Put").unwrap();
    assert_eq!(created, OBJECT_CREATED_PUT);
    assert_eq!(created.to_string(), "s3:ObjectCreated:Put");
    assert_eq!(created.expand(), [created]);
    assert_eq!(OBJECT_CREATED_ALL.expand().len(), 8);
    assert_eq!(OBJECT_REMOVED_ALL.expand().len(), 4);
    assert_eq!(OBJECT_SCANNER_ALL.expand().len(), 3);
    assert!(EVERYTHING.expand().contains(&created));
    assert_eq!(EVERYTHING.mask().count_ones(), (OBJECT_SINGLE_TYPES_END.0 - 1) as u32);
    assert_eq!(Name::default().string(), "");
    let json = serde_json::to_string(&created).unwrap();
    assert_eq!(serde_json::from_str::<Name>(&json).unwrap(), created);
    assert!(serde_json::from_str::<Name>(r#""s3:ObjectCreated:Unknown""#).is_err());
    assert!(serde_json::from_str::<Name>("7").is_err());
    let id = target("archiver:webhook");
    let arn = id.to_arn("eu-west-3");
    assert_eq!(id.to_string(), "archiver:webhook");
    assert_eq!(arn.to_string(), "arn:s3lite:sqs:eu-west-3:archiver:webhook");
    assert_eq!(parse_arn(&arn.string()).unwrap(), arn);
    let serialized = serde_json::to_string(&arn).unwrap();
    assert_eq!(serde_json::from_str::<ARN>(&serialized).unwrap(), arn);
    for invalid in [
        "arn:aws:sqs::queue:name",
        "arn:s3lite:sqs:queue:name",
        "arn:s3lite:sqs:::webhook",
        "arn:s3lite:sqs::queue:",
    ] {
        assert_eq!(
            parse_arn(invalid).unwrap_err().to_string(),
            format!("invalid ARN '{invalid}'")
        );
    }
    assert!(serde_json::from_str::<ARN>(r#""queue""#).is_err());
    assert!(serde_json::from_str::<ARN>("[]").is_err());
    assert!(ARN::default().string().is_empty());
    let incomplete = ARN {
        target_id: TargetID {
            name: "webhook".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(incomplete.to_string(), "arn:s3lite:sqs:::webhook");
    let regional = ARN {
        region: "eu-west-3".into(),
        ..Default::default()
    };
    assert_eq!(regional.to_string(), "arn:s3lite:sqs:eu-west-3::");
    assert_eq!(
        serde_json::from_str::<TargetID>(&serde_json::to_string(&id).unwrap()).unwrap(),
        id
    );
    assert!(serde_json::from_str::<TargetID>(r#""queue:webhook:extra""#).is_err());
    assert!(serde_json::from_str::<TargetID>("2").is_err());
}

#[test]
fn event_records_omit_optional_object_fields_and_sort_metadata() {
    let mut event = Event {
        event_name: OBJECT_CREATED_PUT,
        request_parameters: HashMap::from([("z".into(), "later".into()), ("a".into(), "first".into())]),
        ..Default::default()
    };
    event.s3.object = Object {
        key: "archive/report.csv".into(),
        size: 15,
        user_metadata: HashMap::from([("z-team".into(), "storage".into()), ("a-class".into(), "audit".into())]),
        ..Default::default()
    };
    assert_eq!(Maskable::mask(&event), OBJECT_CREATED_PUT.mask());
    let json = serde_json::to_string(&event).unwrap();
    assert!(json.contains(r#""eventName":"s3:ObjectCreated:Put""#));
    assert!(json.contains(r#""requestParameters":{"a":"first","z":"later"}"#));
    assert!(json.contains(r#""userMetadata":{"a-class":"audit","z-team":"storage"}"#));
    assert!(!json.contains("eTag"));
    assert_eq!(serde_json::from_str::<Event>(&json).unwrap().s3.object, event.s3.object);
    event.s3.object.size = 0;
    assert!(!serde_json::to_string(&event).unwrap().contains("\"size\""));
}

#[test]
fn matching_rules_union_targets_and_remove_only_the_requested_subscriptions() {
    assert_eq!(new_pattern("archive/", ".csv"), "archive/*.csv");
    assert_eq!(new_pattern("archive/*", "*.csv"), "archive/*.csv");
    assert_eq!(new_pattern("", ".json"), "*.json");
    assert_eq!(new_pattern("", ""), "");
    let archive = target("archive:webhook");
    let audit = target("audit:kafka");
    let mut targets = new_target_id_set(&[archive.clone(), audit.clone(), archive.clone()]);
    assert_eq!(targets.len(), 2);
    assert!(targets.remove(&audit));
    assert!(targets.contains(&archive));

    let mut rules = Rules::new();
    rules.add_entry("archive/*.csv", archive.clone());
    rules.add_entry("archive/*.csv", audit.clone());
    rules.add_entry("system/*", audit.clone());
    assert_eq!(rules.duplicate(), rules);
    assert_eq!(
        rules.match_("archive/report.csv"),
        new_target_id_set(&[archive.clone(), audit.clone()])
    );
    assert!(!rules.match_simple("archive/report.json"));
    assert!(rules.match_simple("system/report.json"));
    assert!(rules.remove("system/*").is_some());

    let mut config = new_rules_map(&[OBJECT_CREATED_ALL], "archive/*.csv", archive.clone());
    let audit_subscription = new_rules_map(&[OBJECT_CREATED_PUT, OBJECT_REMOVED_DELETE], "", audit.clone());
    config.add_entry(audit_subscription.duplicate());
    assert!(config.contains_key(&OBJECT_REMOVED_DELETE));
    config.add(&[OBJECT_CREATED_PUT], "archive/*.csv", audit.clone());
    assert_eq!(config.match_(OBJECT_CREATED_PUT, "archive/report.csv").len(), 2);
    assert_eq!(
        config.match_(OBJECT_CREATED_PUT, "archive/report.json"),
        new_target_id_set(&[audit.clone()])
    );
    assert!(config.match_simple(OBJECT_CREATED_COPY, "archive/report.csv"));
    assert!(!config.match_simple(OBJECT_RESTORE_POST, "archive/report.csv"));
    assert!(config.match_(OBJECT_RESTORE_POST, "archive/report.csv").is_empty());
    let audited_archive = new_rules_map(&[OBJECT_CREATED_PUT], "archive/*.csv", audit);
    config.remove_entries(&audit_subscription);
    config.remove_entries(&audited_archive);
    assert_eq!(
        config.match_(OBJECT_CREATED_PUT, "archive/report.csv"),
        new_target_id_set(&[archive])
    );
    assert!(!config.match_simple(OBJECT_REMOVED_DELETE, "archive/report.csv"));
    assert!(config.remove(&OBJECT_CREATED_COPY).is_some());
}

struct Targets(TargetIDSet);

impl TargetLookup for Targets {
    fn exists(&self, id: &TargetID) -> bool {
        self.0.contains(id)
    }
}

const NOTIFICATION_XML: &str = "<NotificationConfiguration";

fn document(queues: &str, namespace: &str) -> String {
    format!("{NOTIFICATION_XML}{namespace}>{queues}</NotificationConfiguration>")
}

fn queue(arn: &str, body: &str) -> String {
    format!("<QueueConfiguration><Id>send</Id><Queue>{arn}</Queue>{body}</QueueConfiguration>")
}

fn filter_rule(name: &str, value: &str) -> String {
    format!("<FilterRule><Name>{name}</Name><Value>{value}</Value></FilterRule>")
}

fn filter(rules: &str) -> String {
    format!("<Filter><S3Key>{rules}</S3Key></Filter>")
}

fn parse(xml: &str, region: &str, targets: &dyn TargetLookup) -> anyhow::Result<Config> {
    parse_config(&mut xml.as_bytes() as &mut dyn Read, region, targets)
}

const CREATE_EVENT: &str = "<Event>s3:ObjectCreated:Put</Event>";
const ARCHIVE_ARN: &str = "arn:s3lite:sqs::archive:webhook";

#[test]
fn notification_configuration_checks_targets_and_builds_prefix_and_suffix_rules() {
    let archive = target("archive:webhook");
    let audit = target("audit:kafka");
    let targets = Arc::new(Targets(new_target_id_set(&[archive.clone(), audit.clone()])));
    let targets_ref = &targets;
    let restricted = format!(
        "{}{}",
        filter_rule("prefix", "archive/"),
        filter_rule("suffix", ".json")
    );
    let first = queue(ARCHIVE_ARN, &format!("{CREATE_EVENT}{}", filter(&restricted)));
    let second = queue(
        "arn:s3lite:sqs:eu-west-3:audit:kafka",
        "<Event>s3:ObjectRemoved:Delete</Event>",
    );
    let config = parse(&document(&format!("{first}{second}"), ""), "eu-west-3", &targets_ref).unwrap();
    assert_eq!(config.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");
    assert_eq!(config.queue_list[0].arn.region, "eu-west-3");
    let map = config.to_rules_map();
    assert_eq!(
        map.match_(OBJECT_CREATED_PUT, "archive/report.json"),
        new_target_id_set(&[archive])
    );
    assert!(!map.match_simple(OBJECT_CREATED_PUT, "archive/report.csv"));
    assert_eq!(
        map.match_(OBJECT_REMOVED_DELETE, "user/entry"),
        new_target_id_set(&[audit])
    );
    let encoded = quick_xml::se::to_string(&config).unwrap();
    assert!(encoded.contains("<FilterRule><Name>suffix</Name><Value>.json</Value></FilterRule>"));
    assert_eq!(encoded.matches("<Filter>").count(), 1);
    assert_eq!(parse(&encoded, "eu-west-3", &targets_ref).unwrap(), config);
    let empty = parse(&document("", " xmlns=\"urn:custom\""), "", &targets_ref).unwrap();
    assert!(empty.queue_list.is_empty());
    assert_eq!(empty.xmlns, "urn:custom");
}

#[test]
fn notification_errors_keep_validation_order_and_reject_duplicate_queues() {
    let targets = Targets(new_target_id_set(&[target("archive:webhook")]));
    let good = queue(ARCHIVE_ARN, CREATE_EVENT);
    let regional = queue("arn:s3lite:sqs:eu-west-3:archive:webhook", CREATE_EVENT);
    let invalid_name = filter(&filter_rule("directory", "archive/"));
    let prefixes = filter(&format!(
        "{}{}",
        filter_rule("prefix", "first/"),
        filter_rule("prefix", "second/")
    ));
    let suffixes = filter(&format!(
        "{}{}",
        filter_rule("suffix", ".json"),
        filter_rule("suffix", ".log")
    ));
    for (body, diagnostic) in [
        (queue(ARCHIVE_ARN, ""), "missing event name"),
        (queue(ARCHIVE_ARN, &CREATE_EVENT.repeat(2)), "duplicate event name"),
        (queue(ARCHIVE_ARN, &invalid_name), "invalid filter name 'directory'"),
        (queue(ARCHIVE_ARN, &prefixes), "more than one prefix"),
        (queue(ARCHIVE_ARN, &suffixes), "more than one suffix"),
        (format!("{good}{regional}"), "duplicate queue configuration"),
        (format!("{good}{good}"), "duplicate queue configuration"),
        ("<TopicConfiguration><Topic>arn:aws:sns:eu-west-3:123456789012:audit</Topic></TopicConfiguration>".into(), "topic or cloud function configuration"),
        ("<CloudFunctionConfiguration><CloudFunction>arn:aws:lambda:eu-west-3:123456789012:function:audit</CloudFunction></CloudFunctionConfiguration>".into(), "topic or cloud function configuration"),
    ] {
        let rejected = parse(&document(&body, ""), "eu-west-3", &targets).unwrap_err();
        assert!(rejected.to_string().contains(diagnostic), "{body}: {rejected}");
        assert_eq!(is_event_error(&rejected), !diagnostic.starts_with("missing"));
    }
    assert!(parse(&document(&regional, ""), "", &targets).is_ok());
    let wrong_region = parse(&document(&regional, ""), "eu-central-1", &targets).unwrap_err();
    assert_eq!(wrong_region.to_string(), "unknown region 'eu-west-3'");
    assert!(is_event_error(&wrong_region));
    for allowed_regional_form in [good, regional] {
        let error = parse(
            &document(&allowed_regional_form, ""),
            "eu-west-3",
            &Targets(TargetIDSet::default()),
        )
        .unwrap_err();
        assert!(is_event_error(&error) && error.is::<ErrARNNotFound>());
        assert!(error.to_string().ends_with("not found"));
    }
    assert!(parse("<NotificationConfiguration><QueueConfiguration>", "", &targets).is_err());
}

#[test]
fn notification_parser_passes_through_read_failures_and_classifies_public_errors() {
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("notification configuration unavailable"))
        }
    }
    let targets: &dyn TargetLookup = &Targets(TargetIDSet::default());
    let failure = parse_config(&mut Unreadable as &mut dyn Read, "", targets).unwrap_err();
    assert_eq!(failure.to_string(), "notification configuration unavailable");
    assert!(!is_event_error(&failure));
    for error in [
        parse_arn("wrong-arn").unwrap_err(),
        parse_name("s3:ObjectCreated:Unknown").unwrap_err(),
        ErrInvalidFilterValue {
            filter_value: "unknown filter".into(),
        }
        .into(),
    ] {
        assert!(is_event_error(&error));
        assert!(error.to_string().starts_with("invalid"));
    }
}

#[test]
fn a_notification_arn_of_another_vendor_name_names_the_setting_that_reads_it() {
    let message = crate::internal::event::parse_arn("arn:acme:sqs::1:webhook").unwrap_err().to_string();
    assert!(message.starts_with("invalid ARN 'arn:acme:sqs::1:webhook' (") && message.contains("VENDOR_COMPAT=acme"), "{message}");
}
