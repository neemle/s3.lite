//! Bucket event notifications: the rules of a bucket pick the targets, the arguments become the event.
use anyhow::Result;
use crate::env::xml;
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_iam::IamStoreSlots;
use s3lite_kernel::domain::kernel::arn;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_notify::internal::event::target;
use s3lite_notify_svc::event_notifier::new_event_notifier;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ReplicationStateSlots;
use s3lite_request_auth::sigv4_verify::region;
use s3lite_service_core::cmd::{AppState, BucketMetadata, BucketMetadataStore, EventArgs, send_event_to};
use s3lite_service_core::cmd::hub_ports::{
    NotificationRules, NotificationTargets, RemoteTargetAdministration, TierConfigEditing,
};
use s3lite_types::cmd::{HTTPRangeSpecMethods, ObjectInfo};
use std::collections::HashMap;
use std::sync::Arc;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::event;
use s3lite_ctx::Ctx;

// A notification target that keeps what it was sent.
struct RecordingTarget {
    id: event::TargetID,
    saved: parking_lot::Mutex<Vec<event::Event>>,
}

impl RecordingTarget {
    fn new(name: &str) -> Arc<RecordingTarget> {
        Arc::new(RecordingTarget { id: event::TargetID { id: name.to_string(), name: "webhook".to_string() }, saved: parking_lot::Mutex::new(Vec::new()) })
    }
}

impl event::Target for RecordingTarget {
    fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    fn is_active(&self) -> Result<bool> {
        Ok(true)
    }

    fn save(&self, event: event::Event) -> Result<()> {
        self.saved.lock().push(event);
        Ok(())
    }

    fn send_from_store(&self, _key: s3lite_services::internal::store::Key) -> Result<()> {
        Ok(())
    }

    fn close(&self) -> Result<()> {
        Ok(())
    }

    fn store(&self) -> Option<&dyn s3lite_services::internal::store::Store<event::Event>> {
        None
    }
}

fn own_state() -> &'static AppState {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    app.cells.cfg.api_config.mu.write().sync_events = true;
    *app.cells.rt.srv_endpoint.write() = "http://node-1:9000".to_string();
    app
}

fn put_args(bucket: &str, name: &str) -> EventArgs {
    EventArgs {
        event_name: event::OBJECT_CREATED_PUT,
        bucket_name: bucket.to_string(),
        object: ObjectInfo {
            bucket: bucket.to_string(),
            name: name.to_string(),
            size: 5,
            e_tag: "etag".to_string(),
            content_type: "text/plain".to_string(),
            version_id: "v1".to_string(),
            user_defined: HashMap::from([("X-Amz-Meta-Colour".to_string(), "red".to_string()), (s3lite_services::internal::http::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY.to_string(), "secret".to_string()), ("x-minio-internal-note".to_string(), "hidden".to_string())]),
            ..Default::default()
        },
        req_params: HashMap::from([("principalId".to_string(), "alice".to_string()), ("region".to_string(), "eu-west-1".to_string())]),
        resp_elements: HashMap::from([("requestId".to_string(), "req-1".to_string()), ("nodeId".to_string(), "node-7".to_string()), ("content-length".to_string(), "5".to_string())]),
        host: "client.example".to_string(),
        user_agent: "agent/1".to_string(),
    }
}

#[tokio::test]
async fn the_event_carries_the_object_the_request_and_the_server() {
    let app = own_state();
    let mut args = put_args("photos", "a b/c*.txt");
    args.object.mod_time = utc_now();
    let sequencer = format!("{:X}", args.object.mod_time.unix_nanos());
    let event = args.to_event(app, true);

    assert_eq!(event.event_name, event::OBJECT_CREATED_PUT);
    assert_eq!(event.aws_region, "eu-west-1");
    assert_eq!(event.user_identity.principal_id, "alice");
    assert_eq!(event.s3.bucket.name, "photos");
    assert_eq!(event.s3.bucket.owner_identity.principal_id, "alice");
    assert!(event.s3.bucket.arn.ends_with("photos"));
    assert_eq!(event.s3.object.key, s3lite_urlkit::s3_escape("a b/c*.txt"));
    assert_eq!(event.s3.object.sequencer, sequencer, "an object with a modification time is ordered by it");
    assert_eq!((event.s3.object.size, event.s3.object.e_tag.as_str(), event.s3.object.content_type.as_str(), event.s3.object.version_id.as_str()), (5, "etag", "text/plain", "v1"));
    assert_eq!(event.s3.object.user_metadata.get("X-Amz-Meta-Colour").map(String::as_str), Some("red"));
    assert!(!event.s3.object.user_metadata.keys().any(|key| key.to_lowercase().starts_with("x-minio-internal")), "internal metadata is not reported");
    assert_eq!(event.response_elements["x-amz-request-id"], "req-1");
    assert_eq!(event.response_elements["x-amz-id-2"], "node-7");
    assert_eq!(event.response_elements["content-length"], "5");
    assert_eq!(event.response_elements["x-minio-origin-endpoint"], "http://node-1:9000");
    assert_eq!((event.source.host.as_str(), event.source.user_agent.as_str()), ("client.example", "agent/1"));

    let unescaped = args.to_event(app, false);
    assert_eq!(unescaped.s3.object.key, "a b/c*.txt");
}

#[tokio::test]
async fn an_event_without_modification_time_is_ordered_by_its_own_time_and_a_removal_names_only_the_version() {
    let app = own_state();
    *app.cells.rt.srv_endpoint.write() = String::new();
    let mut args = put_args("photos", "key");
    args.resp_elements.remove("content-length");
    let event = args.to_event(app, true);
    assert!(!event.s3.object.sequencer.is_empty());
    assert!(!event.response_elements.contains_key("content-length"));
    assert!(event.response_elements["x-minio-origin-endpoint"].starts_with("http"), "without a configured endpoint the first local address is reported");

    for removal in [event::OBJECT_REMOVED_DELETE, event::OBJECT_REMOVED_DELETE_MARKER_CREATED, event::OBJECT_REMOVED_NO_OP] {
        args.event_name = removal;
        let removed = args.to_event(app, true);
        assert_eq!((removed.s3.object.key.as_str(), removed.s3.object.version_id.as_str()), ("key", "v1"));
        assert_eq!((removed.s3.object.size, removed.s3.object.e_tag.as_str(), removed.s3.object.content_type.as_str()), (0, "", ""));
        assert!(removed.s3.object.user_metadata.is_empty());
    }
}

#[tokio::test]
async fn an_event_reaches_only_the_targets_the_rules_of_its_bucket_select() {
    let app = own_state();
    let ctx = Ctx::background();
    let notifier = new_event_notifier(&ctx, app);
    let (webhook, other) = (RecordingTarget::new("hook"), RecordingTarget::new("other"));
    notifier.target_list().add_entry(vec![webhook.clone(), other.clone()]).unwrap();
    assert!(notifier.target_list().add_entry(vec![webhook.clone()]).is_err(), "a target is registered once");
    let region = app.cells.cfg.site.read().region();
    let mut arns = notifier.get_arn_list();
    arns.sort();
    let mut expected = vec![other.id.to_arn(&region).string(), webhook.id.to_arn(&region).string()];
    expected.sort();
    assert_eq!(arns, expected);
    assert_eq!(notifier.targets().len(), 2);

    notifier.add_rules_map("photos", event::new_rules_map(&[event::OBJECT_CREATED_PUT], "*.txt", webhook.id.clone()));
    notifier.deliver_entry(put_args("photos", "notes.txt"));
    notifier.deliver_entry(put_args("photos", "image.png"));
    notifier.deliver_entry(put_args("videos", "notes.txt"));
    let mut removal = put_args("photos", "notes.txt");
    removal.event_name = event::OBJECT_REMOVED_DELETE;
    notifier.deliver_entry(removal);
    assert_eq!(webhook.saved.lock().len(), 1, "only the created text object of the bucket with rules matches");
    assert_eq!(webhook.saved.lock()[0].s3.object.key, "notes.txt");
    assert!(other.saved.lock().is_empty());

    notifier.add_rules_map("photos", event::RulesMap::new());
    notifier.deliver_entry(put_args("photos", "notes.txt"));
    assert_eq!(webhook.saved.lock().len(), 1, "an empty rules map removes the rules of the bucket");

    notifier.add_rules_map("photos", event::new_rules_map(&[event::OBJECT_CREATED_PUT], "*", webhook.id.clone()));
    notifier.remove_notification("photos");
    notifier.deliver_entry(put_args("photos", "notes.txt"));
    assert_eq!(webhook.saved.lock().len(), 1);

    notifier.remove_all_bucket_targets();
    assert!(notifier.targets().is_empty());
}

#[tokio::test]
async fn the_targets_of_the_server_are_copied_into_the_event_list_once() {
    let app = own_state();
    let notifier = new_event_notifier(&Ctx::background(), app);
    let configured_list = event::new_target_list(&Ctx::background());
    *app.notify.notify_target_list.write() = Some(configured_list.clone());
    notifier.init_bucket_targets().unwrap();
    assert!(notifier.targets().is_empty(), "the server has configured no target");
    let configured = RecordingTarget::new("configured");
    configured_list.add_entry(vec![configured.clone()]).unwrap();
    notifier.init_bucket_targets().unwrap();
    assert_eq!(notifier.targets().len(), 1);
    assert!(notifier.init_bucket_targets().is_err(), "the same target is not added twice");
}

#[tokio::test]
async fn the_notification_configuration_of_a_bucket_is_loaded_with_the_targets_that_exist() {
    let app = own_state();
    let notifier = new_event_notifier(&Ctx::background(), app);
    let target = RecordingTarget::new("hook");
    notifier.target_list().add_entry(vec![target.clone()]).unwrap();

    notifier.set("photos", &BucketMetadata::default());
    assert!(notifier.bucket_rules_map.read().is_empty(), "no notification configuration, no rules");

    let arn = target.id.to_arn(&app.cells.cfg.site.read().region()).string();
    let xml = format!("<NotificationConfiguration><QueueConfiguration><Queue>{arn}</Queue><Event>s3:ObjectCreated:*</Event></QueueConfiguration></NotificationConfiguration>");
    let config = event::parse_config(&mut xml.as_bytes(), &app.cells.cfg.site.read().region(), &notifier.target_list()).unwrap();
    let metadata = BucketMetadata { notification_config: Some(Arc::new(config)), ..Default::default() };
    notifier.set("photos", &metadata);
    assert!(notifier.bucket_rules_map.read().contains_key("photos"));

    // a configuration naming a target that is gone is kept as far as it is valid, and the missing ARN is not logged
    notifier.remove_all_bucket_targets();
    notifier.set("photos", &metadata);
}

#[tokio::test]
async fn an_event_of_a_replica_creation_is_not_published_and_the_sensitive_metadata_is_removed() {
    let app = own_state();
    let target = RecordingTarget::new("hook");
    let notifier = Arc::new(new_event_notifier(&Ctx::background(), app));
    notifier.target_list().add_entry(vec![target.clone()]).unwrap();
    notifier.add_rules_map("photos", event::new_rules_map(&[event::OBJECT_CREATED_PUT], "*", target.id.clone()));
    *app.notify.event_notifier.write() = Some(notifier);

    let mut replica = put_args("photos", "key");
    replica.req_params.insert(s3lite_services::internal::http::SRV_SOURCE_REPLICATION_REQUEST.to_string(), "true".to_string());
    send_event_to(app, replica);
    assert!(target.saved.lock().is_empty());

    send_event_to(app, put_args("photos", "key"));
    let saved = target.saved.lock();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].s3.object.size, 5);
    assert!(!saved[0].s3.object.user_metadata.keys().any(|key| key.eq_ignore_ascii_case(s3lite_services::internal::http::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY)), "the customer key is never reported");
}
