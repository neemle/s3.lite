use super::*;
use crate::internal::store;
use s3lite_types::cmd::ObjectInfo;
use tokio::sync::mpsc;

struct RecordingTarget {
    id: event::TargetID,
    events: mpsc::UnboundedSender<event::Event>,
}

impl event::Target for RecordingTarget {
    fn id(&self) -> event::TargetID {
        self.id.clone()
    }
    fn is_active(&self) -> Result<bool> {
        Ok(true)
    }
    fn save(&self, event: event::Event) -> Result<()> {
        self.events
            .send(event)
            .map_err(|_| anyhow::anyhow!("test lost its event receiver"))
    }
    fn send_from_store(&self, _: store::Key) -> Result<()> {
        panic!("no disk queue configured");
    }
    fn close(&self) -> Result<()> {
        Ok(())
    }
    fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        None
    }
}

#[tokio::test]
async fn configured_targets_receive_only_events_matching_the_bucket_filter() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.cells.rt.srv_endpoint.write() = "http://node.example.invalid:9000".into();
    app.cells.cfg.api_config.mu.write().sync_events = true;
    let ctx = Ctx::background().child();
    let notify = new_event_notifier(&ctx, app);
    app.notify
        .notify_target_list
        .svc_set(Some(event::new_target_list(&ctx)));
    let id = event::TargetID {
        id: "photos".into(),
        name: "webhook".into(),
    };
    let (sender, mut received) = mpsc::unbounded_channel();
    app.notify
        .notify_target_list
        .add_entry(vec![Arc::new(RecordingTarget {
            id: id.clone(),
            events: sender,
        })])
        .unwrap();
    notify.init_bucket_targets().unwrap();
    assert_eq!(notify.targets().len(), 1);
    notify.add_rules_map(
        "photos",
        event::new_rules_map(&[event::OBJECT_CREATED_PUT], "published/*", id),
    );

    let added = |bucket: &str, key: &str| EventArgs {
        event_name: event::OBJECT_CREATED_PUT,
        bucket_name: bucket.into(),
        object: ObjectInfo {
            name: key.into(),
            ..Default::default()
        },
        ..Default::default()
    };
    notify.deliver_entry(added("photos", "drafts/a b.jpg"));
    notify.deliver_entry(added("logs", "published/a b.jpg"));
    assert!(matches!(received.try_recv(), Err(mpsc::error::TryRecvError::Empty)));

    notify.deliver_entry(added("photos", "published/a b.jpg"));
    let result = received.try_recv().unwrap();
    assert_eq!(result.event_name, event::OBJECT_CREATED_PUT);
    assert_eq!(result.s3.bucket.name, "photos");
    assert_eq!(result.s3.object.key, "published%2Fa+b.jpg");
    assert_eq!(
        result.response_elements["x-s3lite-origin-endpoint"],
        "http://node.example.invalid:9000"
    );
    assert!(matches!(received.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
    let duplicate = notify.init_bucket_targets().unwrap_err();
    assert!(duplicate.to_string().contains("already exists"));
    assert_eq!(notify.targets().len(), 1);
    ctx.cancel();
}
