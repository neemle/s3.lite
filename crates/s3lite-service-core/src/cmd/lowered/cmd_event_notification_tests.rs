use super::*;
use crate::cmd::{BucketMetadata, NotificationRules, NotificationTargets};
use parking_lot::Mutex;
use s3lite_time::Timestamp;
use std::sync::Arc;

#[test]
fn object_creation_events_identify_the_bucket_request_and_escaped_object() {
    let app = AppState::new();
    *app.cells.rt.srv_endpoint.write() = "https://storage.example.test".into();
    app.cells.rt.deployment_id_ptr.store(Some(Arc::new("deployment-a".into())));
    let modified = Timestamp::parse_rfc3339("2026-11-30T10:02:00Z").unwrap();
    let args = EventArgs {
        event_name: event::OBJECT_CREATED_PUT,
        bucket_name: "photos".into(),
        object: ObjectInfo {
            name: "travel/a b+.jpg".into(),
            version_id: "null".into(),
            size: 280,
            e_tag: "b7e23ec29af22b0b4e41da31e868d572".into(),
            content_type: "image/jpeg".into(),
            mod_time: modified,
            user_defined: HashMap::from([
                ("x-amz-meta-camera".into(), "compact".into()),
                ("X-S3lite-Internal-actual-size".into(), "280".into()),
            ]),
            ..Default::default()
        },
        req_params: HashMap::from([
            ("region".into(), "eu-west-1".into()),
            ("principalId".into(), "photo-uploader".into()),
        ]),
        resp_elements: HashMap::from([
            ("requestId".into(), "request-a".into()),
            ("nodeId".into(), "node-a".into()),
            ("content-length".into(), "280".into()),
        ]),
        host: "192.0.2.10".into(),
        user_agent: "photo-uploader/1.0".into(),
    };

    let record = args.to_event(&app, true);

    assert_eq!(record.aws_region, "eu-west-1");
    assert_eq!(record.event_name, event::OBJECT_CREATED_PUT);
    assert_eq!(record.s3.bucket.arn, "arn:aws:s3:::photos");
    assert_eq!(record.s3.bucket.owner_identity.principal_id, "photo-uploader");
    assert_eq!(record.user_identity.principal_id, "photo-uploader");
    assert_eq!(record.s3.object.key, "travel%2Fa+b%2B.jpg");
    assert_eq!(record.s3.object.version_id, "null");
    assert_eq!(record.s3.object.sequencer, format!("{:X}", modified.unix_nanos()));
    assert_eq!(record.s3.object.size, 280);
    assert_eq!(record.s3.object.e_tag, args.object.e_tag);
    assert_eq!(record.s3.object.content_type, "image/jpeg");
    assert_eq!(record.s3.object.user_metadata, HashMap::from([("x-amz-meta-camera".into(), "compact".into())]));
    assert_eq!(record.response_elements["x-amz-request-id"], "request-a");
    assert_eq!(record.response_elements["x-amz-id-2"], "node-a");
    assert_eq!(record.response_elements["x-s3lite-deployment-id"], "deployment-a");
    assert_eq!(record.response_elements["x-s3lite-origin-endpoint"], "https://storage.example.test");
    assert_eq!(record.response_elements["content-length"], "280");
    assert_eq!(record.source.host, "192.0.2.10");
    assert_eq!(record.source.user_agent, "photo-uploader/1.0");
}

#[test]
fn object_removal_events_report_the_version_without_upload_metadata() {
    let app = AppState::new();
    *app.cells.rt.srv_host.write() = "storage.example.test".into();
    *app.cells.rt.srv_port.write() = "9000".into();
    for event_name in [event::OBJECT_REMOVED_DELETE, event::OBJECT_REMOVED_DELETE_MARKER_CREATED, event::OBJECT_REMOVED_NO_OP] {
        let args = EventArgs {
            event_name,
            bucket_name: "photos".into(),
            object: ObjectInfo { name: "travel/a b.jpg".into(), version_id: "null".into(), size: 280, ..Default::default() },
            ..Default::default()
        };
        let record = args.to_event(&app, false);
        assert_eq!(record.s3.object.key, "travel/a b.jpg");
        assert_eq!(record.s3.object.version_id, "null");
        assert_eq!(record.s3.object.size, 0);
        assert!(record.s3.object.user_metadata.is_empty());
        assert!(!record.response_elements.contains_key("content-length"));
        assert_eq!(record.response_elements["x-s3lite-origin-endpoint"], "http://storage.example.test:9000");
    }
}

#[derive(Default)]
struct Notifier(Mutex<Vec<EventArgs>>);
s3lite_host_ports::impl_hub_any!(Notifier);

impl NotificationTargets for Notifier {
    fn target_list(&self) -> Arc<event::TargetList> {
        unreachable!("the delivery sender uses the installed rules")
    }

    fn targets(&self) -> Vec<Arc<dyn event::Target>> {
        unreachable!("the delivery sender uses the installed rules")
    }

    fn get_arn_list(&self) -> Vec<String> {
        unreachable!("the delivery sender uses the installed rules")
    }

    fn init_bucket_targets(&self) -> anyhow::Result<()> {
        unreachable!("the notifier is already installed")
    }
}

impl NotificationRules for Notifier {
    fn set(&self, _: &str, _: &BucketMetadata) {
        unreachable!("sending does not change rules")
    }

    fn add_rules_map(&self, _: &str, _: event::RulesMap) {
        unreachable!("sending does not change rules")
    }

    fn remove_notification(&self, _: &str) {
        unreachable!("sending does not change rules")
    }

    fn remove_all_bucket_targets(&self) {
        unreachable!("sending does not change rules")
    }

    fn deliver_entry(&self, args: EventArgs) {
        self.0.lock().push(args);
    }
}

#[test]
fn event_delivery_uses_the_actual_size_and_suppresses_replica_creations() {
    let app = AppState::new();
    let notifier = Arc::new(Notifier::default());
    *app.notify.event_notifier.write() = Some(notifier.clone());
    let event = EventArgs {
        event_name: event::OBJECT_CREATED_PUT,
        bucket_name: "photos".into(),
        object: ObjectInfo {
            name: "travel.jpg".into(),
            size: 90,
            actual_size: Some(280),
            user_defined: HashMap::from([
                (xhttp::AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_KEY.into(), "customer-key".into()),
                ("x-amz-meta-camera".into(), "compact".into()),
            ]),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut replicated = event.clone();
    replicated.req_params.insert(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get().into(), "true".into());

    send_event_to(&app, replicated);
    send_event_to(&app, event);

    let entries = notifier.0.lock();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].object.size, 280);
    assert_eq!(entries[0].object.user_defined, HashMap::from([("x-amz-meta-camera".into(), "compact".into())]));
}
