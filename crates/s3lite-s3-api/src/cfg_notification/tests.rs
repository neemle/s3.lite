//! The bucket notification configuration operations: what a request may store on a bucket, and what a stored
//! configuration is answered as when the target it names is gone.

use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptNotifier, ScriptPolicy, ScriptedObjects, headers, request_with_notifier};
use crate::errors::from_code;
use s3lite_services::internal::store;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_XML;
use s3s::dto::{Event, FilterRule, FilterRuleName, NotificationConfigurationFilter, QueueConfiguration, S3KeyFilter, TopicConfiguration};
use s3s::S3ErrorCode;
use std::sync::Arc;

/// The request of a notification operation over a process state where the bucket exists, the bucket metadata system is
/// the double and the event notifier holds no targets; the test keeps both doubles it passed.
fn asked<T>(
    api: &str,
    method: http::Method,
    uri: &str,
    input: T,
    meta: ScriptMetadata,
    notifier: ScriptNotifier,
) -> (S3Request<T>, Arc<ScriptMetadata>, Arc<ScriptNotifier>) {
    let script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    let (request, _objects, meta, notifier) = request_with_notifier(api, ("bucket", ""), method, uri, headers(&[]), input, script, ScriptPolicy::default(), meta, notifier);
    (request, meta, notifier)
}

/// The input of a PutBucketNotificationConfiguration over the given configuration.
fn put(configuration: NotificationConfiguration) -> PutBucketNotificationConfigurationInput {
    PutBucketNotificationConfigurationInput {
        bucket: "bucket".to_string(),
        expected_bucket_owner: None,
        notification_configuration: configuration,
        skip_destination_validation: None,
    }
}

/// The input of a GetBucketNotificationConfiguration of "bucket".
fn get() -> GetBucketNotificationConfigurationInput {
    GetBucketNotificationConfigurationInput { bucket: "bucket".to_string(), expected_bucket_owner: None }
}

/// A queue configuration naming `arn` and asking for the given events.
fn queue(arn: &str, events: &[&str]) -> QueueConfiguration {
    QueueConfiguration {
        events: events.iter().map(|name| Event::from(name.to_string())).collect(),
        filter: None,
        id: None,
        queue_arn: arn.to_string(),
    }
}

/// The ARN of a vendor-style queue target: region, id and name of the target.
const TARGET_ARN: &str = "arn:s3lite:sqs::primary:webhook";

struct RegisteredQueue(event::TargetID);

impl event::Target for RegisteredQueue {
    fn id(&self) -> event::TargetID {
        self.0.clone()
    }

    fn is_active(&self) -> anyhow::Result<bool> {
        Ok(true)
    }

    fn save(&self, _: event::Event) -> anyhow::Result<()> {
        unreachable!("reading the configuration does not deliver events")
    }

    fn send_from_store(&self, _: store::Key) -> anyhow::Result<()> {
        unreachable!("reading the configuration does not deliver events")
    }

    fn close(&self) -> anyhow::Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        None
    }
}

#[test]
fn an_empty_configuration_is_stored_and_handed_to_the_notifier() {
    let (request, meta, notifier) = asked(
        "PutBucketNotificationConfiguration",
        http::Method::PUT,
        "/bucket?notification",
        put(NotificationConfiguration::default()),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    s3lite_rt::block_on(Adapter.put_bucket_notification_configuration(request)).expect("an empty configuration clears the notification of the bucket");
    assert_eq!(*meta.calls.lock(), vec![format!("update bucket {BUCKET_NOTIFICATION_CONFIG}")]);
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].1, BUCKET_NOTIFICATION_CONFIG);
    assert_eq!(*notifier.rules.lock(), vec!["bucket".to_string()], "the rules of the bucket are replaced by the empty map");
}

#[test]
fn a_queue_naming_a_target_that_is_not_configured_is_an_invalid_argument() {
    let dto = NotificationConfiguration { queue_configurations: Some(vec![queue(TARGET_ARN, &["s3:ObjectCreated:*"])]), ..Default::default() };
    let (request, meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("the site has no webhook target named primary");
    assert_eq!((error.code().as_str(), error.message(), error.status_code()), ("InvalidArgument", Some("A specified destination ARN does not exist or is not well-formed. Verify the destination ARN."), Some(http::StatusCode::BAD_REQUEST)));
    assert!(meta.calls.lock().is_empty(), "the configuration is checked against the targets before it is stored");
    assert!(meta.written.lock().is_empty());
}

#[test]
fn a_queue_arn_that_is_not_an_arn_is_malformed() {
    let dto = NotificationConfiguration { queue_configurations: Some(vec![queue("not-an-arn", &["s3:ObjectCreated:*"])]), ..Default::default() };
    let (request, meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("a queue is named by an arn:s3lite:sqs document");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.written.lock().is_empty());
}

#[test]
fn a_queue_without_an_event_is_malformed() {
    let dto = NotificationConfiguration { queue_configurations: Some(vec![queue(TARGET_ARN, &[])]), ..Default::default() };
    let (request, _meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("a queue with no event would never be used");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
}

#[test]
fn a_queue_naming_the_same_event_twice_is_refused() {
    let dto = NotificationConfiguration {
        queue_configurations: Some(vec![queue(TARGET_ARN, &["s3:ObjectCreated:Put", "s3:ObjectCreated:Put"])]),
        ..Default::default()
    };
    let (request, _meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("the same event is asked for twice");
    assert_eq!((error.code().as_str(), error.message()), ("InvalidArgument", Some("Configurations overlap. Configurations on the same bucket cannot share a common event type.")));
}

#[test]
fn two_identical_queues_are_refused() {
    let dto = NotificationConfiguration {
        queue_configurations: Some(vec![queue(TARGET_ARN, &["s3:ObjectCreated:*"]), queue(TARGET_ARN, &["s3:ObjectCreated:*"])]),
        ..Default::default()
    };
    let (request, _meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("a queue configuration may appear once");
    assert_eq!((error.code().as_str(), error.message()), ("InvalidArgument", Some("An object key name filtering rule defined with overlapping prefixes, overlapping suffixes, or overlapping combinations of prefixes and suffixes for the same event types.")));
}

#[test]
fn a_filter_rule_with_an_unknown_name_is_refused() {
    let dto = NotificationConfiguration {
        queue_configurations: Some(vec![QueueConfiguration {
            filter: Some(NotificationConfigurationFilter {
                key: Some(S3KeyFilter { filter_rules: Some(vec![FilterRule { name: Some(FilterRuleName::from_static("middle")), value: Some("x".to_string()) }]) }),
            }),
            ..queue(TARGET_ARN, &["s3:ObjectCreated:*"])
        }]),
        ..Default::default()
    };
    let (request, _meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("only a prefix or a suffix filters a key");
    assert_eq!((error.code().as_str(), error.message()), ("InvalidArgument", Some("filter rule name must be either prefix or suffix")));
}

#[test]
fn a_topic_configuration_is_not_supported() {
    let dto = NotificationConfiguration {
        topic_configurations: Some(vec![TopicConfiguration {
            events: vec![Event::from("s3:ObjectCreated:*".to_string())],
            filter: None,
            id: None,
            topic_arn: "arn:aws:sns:us-east-1:1:topic".to_string(),
        }]),
        ..Default::default()
    };
    let (request, _meta, _notifier) = asked("PutBucketNotificationConfiguration", http::Method::PUT, "/bucket?notification", put(dto), ScriptMetadata::default(), ScriptNotifier::default());
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("this server notifies queues only");
    assert_eq!((error.code().as_str(), error.message(), error.status_code()), ("UnsupportedNotification", Some("s3.lite does not support Topic or Cloud Function based notifications."), Some(http::StatusCode::BAD_REQUEST)));
}

#[test]
fn a_metadata_system_that_refuses_the_change_is_an_internal_error() {
    let meta = ScriptMetadata { write_fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, meta, _notifier) = asked(
        "PutBucketNotificationConfiguration",
        http::Method::PUT,
        "/bucket?notification",
        put(NotificationConfiguration::default()),
        meta,
        ScriptNotifier::default(),
    );
    let error = s3lite_rt::block_on(put_bucket_notification_configuration(request)).expect_err("the configuration has to reach the metadata of the bucket");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(meta.written.lock().is_empty());
}

#[test]
fn a_bucket_without_a_configuration_is_answered_empty() {
    let (request, meta, _notifier) = asked(
        "GetBucketNotificationConfiguration",
        http::Method::GET,
        "/bucket?notification",
        get(),
        ScriptMetadata::default(),
        ScriptNotifier::default(),
    );
    let response = s3lite_rt::block_on(Adapter.get_bucket_notification_configuration(request)).expect("a bucket without a notification has an empty one");
    assert_eq!(*meta.calls.lock(), vec!["get_notification_config".to_string()]);
    assert_eq!(response.output.queue_configurations.map_or(0, |queues| queues.len()), 0);
    assert!(response.output.topic_configurations.is_none());
}

#[test]
fn a_stored_queue_whose_target_is_gone_is_left_out_of_the_answer() {
    let stored = event::Config {
        queue_list: vec![event::Queue {
            common: event::Common { events: vec![event::OBJECT_CREATED_PUT], ..Default::default() },
            arn: event::ARN { target_id: event::TargetID { id: "primary".to_string(), name: "webhook".to_string() }, region: String::new() },
        }],
        ..Default::default()
    };
    let meta = ScriptMetadata { notification: Some(stored), ..Default::default() };
    let (request, meta, _notifier) = asked("GetBucketNotificationConfiguration", http::Method::GET, "/bucket?notification", get(), meta, ScriptNotifier::default());
    let response = s3lite_rt::block_on(get_bucket_notification_configuration(request)).expect("an old configuration naming a removed target must not break the answer");
    assert_eq!(response.output.queue_configurations.map_or(0, |queues| queues.len()), 0);
    assert_eq!(*meta.calls.lock(), vec!["get_notification_config".to_string()]);
}

#[test]
fn reading_notifications_keeps_the_registered_queue_and_omits_all_removed_queues() {
    let queue = |id: &str| event::Queue {
        common: event::Common { events: vec![event::OBJECT_CREATED_PUT], ..Default::default() },
        arn: event::ARN {
            target_id: event::TargetID { id: id.to_string(), name: "webhook".to_string() },
            region: String::new(),
        },
    };
    let active = queue("primary");
    let notifier = ScriptNotifier::default();
    notifier.targets.add_entry(vec![Arc::new(RegisteredQueue(active.arn.target_id.clone()))]).unwrap();
    let stored = event::Config {
        queue_list: vec![queue("old-photos"), active, queue("old-reports")],
        ..Default::default()
    };
    let meta = ScriptMetadata { notification: Some(stored), ..Default::default() };
    let (request, _, _) = asked("GetBucketNotificationConfiguration", http::Method::GET, "/bucket?notification", get(), meta, notifier);

    let response = s3lite_rt::block_on(get_bucket_notification_configuration(request)).unwrap();
    let queues = response.output.queue_configurations.expect("the registered queue still exists");
    assert_eq!(queues.iter().map(|queue| queue.queue_arn.as_str()).collect::<Vec<_>>(), [TARGET_ARN]);
}

#[test]
fn a_metadata_system_that_refuses_the_read_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, _meta, _notifier) = asked("GetBucketNotificationConfiguration", http::Method::GET, "/bucket?notification", get(), meta, ScriptNotifier::default());
    let error = s3lite_rt::block_on(get_bucket_notification_configuration(request)).expect_err("the configuration cannot be read without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

