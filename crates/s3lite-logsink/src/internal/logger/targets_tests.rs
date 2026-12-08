use super::{
    AUDIT_TARGETS, Config, SYSTEM_TARGETS, Target, http, init_kafka_targets_with, kafka, types,
    update_audit_kafka_targets, update_audit_webhooks, update_http_targets, update_http_webhooks,
};
use crate::domain::kernel::roundtrip::{HttpRequest, HttpResponse, ReqBody, RoundTripper};
use crate::pkg::net::parse_httpurl;
use s3lite_ctx::Ctx;
use serde_json::{Value, json};
use std::any::Any;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;
use tokio::sync::mpsc;

fn webhook_config(name: &str) -> http::Config {
    http::Config {
        enabled: true,
        name: name.into(),
        endpoint: Some(parse_httpurl("https://collector.example/logs").unwrap()),
        queue_size: 8,
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }
}

struct RecordedWebhook(mpsc::UnboundedSender<Value>);

#[async_trait::async_trait]
impl RoundTripper for RecordedWebhook {
    async fn round_trip_streaming(&self, _: ::http::Request<ReqBody>) -> anyhow::Result<::http::Response<ReqBody>> {
        unreachable!("webhook sends a buffered payload")
    }

    async fn round_trip(&self, request: HttpRequest) -> anyhow::Result<HttpResponse> {
        self.0.send(serde_json::from_slice(request.body())?)?;
        Ok(::http::Response::new(bytes::Bytes::new()))
    }
}

struct RegisteredSink {
    name: String,
    kind: types::TargetType,
    cancelled: Option<std_mpsc::Sender<()>>,
    initialized: AtomicBool,
}

#[async_trait::async_trait]
impl Target for RegisteredSink {
    fn string(&self) -> String {
        self.name.clone()
    }
    fn endpoint(&self) -> String {
        "registered sink".into()
    }
    fn stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }
    async fn initialize(&self, _: &Ctx) -> anyhow::Result<()> {
        self.initialized.store(true, Ordering::Relaxed);
        Ok(())
    }
    fn is_online(&self, _: &Ctx) -> bool {
        self.initialized.load(Ordering::Relaxed)
    }
    fn cancel(&self) {
        if let Some(cancelled) = self.cancelled.as_ref() {
            cancelled.send(()).unwrap();
        }
    }
    fn deliver_entry(&self, _: &Ctx, _: &dyn Any) -> anyhow::Result<()> {
        Ok(())
    }
    fn type_(&self) -> types::TargetType {
        self.kind
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn updating_webhooks_retains_other_sinks_and_drains_the_replaced_queue() {
    let context = Ctx::background().child();
    let _cancel_on_exit = context.to_token().drop_guard();
    let registry = s3lite_logger::internal::logger::new_targets_list();
    let original = http::new(webhook_config("registry-reload")).unwrap();
    let unrelated = http::new(webhook_config("removed-webhook")).unwrap();
    let kafka: Arc<dyn Target> = kafka::new(kafka::Config::default());
    let (cancelled, cancelled_receiver) = std_mpsc::channel();
    let registered = Arc::new(RegisteredSink {
        name: "registered webhook".into(),
        kind: types::TARGET_HTTP,
        cancelled: Some(cancelled),
        initialized: AtomicBool::new(true),
    });
    registry.set(vec![registered, unrelated, original.clone(), kafka.clone()]);
    let pending_entry = json!({"event": "queued before reload"});
    original
        .deliver_entry(context.to_token(), pending_entry.clone())
        .unwrap();

    let (events, mut delivered) = mpsc::unbounded_channel();
    let configs = HashMap::from([
        (
            "enabled".into(),
            http::Config {
                transport: Some(Arc::new(RecordedWebhook(events))),
                ..webhook_config("registry-reload")
            },
        ),
        (
            "invalid".into(),
            http::Config {
                enabled: true,
                ..Default::default()
            },
        ),
        (
            "disk-error".into(),
            http::Config {
                queue_dir: std::env::current_exe().unwrap().to_str().unwrap().into(),
                ..webhook_config("unusable-queue")
            },
        ),
        ("disabled".into(), http::Config::default()),
    ]);
    let errors = update_http_targets(&context, &configs, &registry).await;

    let current = registry.get();
    let migrated = tokio::time::timeout(Duration::from_secs(5), delivered.recv()).await;
    let independent_sink_cancelled = cancelled_receiver.recv_timeout(Duration::from_secs(5));
    for target in &current {
        target.cancel();
    }
    {
        let _lock = http::LOG_CH_LOCK.lock();
        http::LOG_CH_BUFFERS.lock().remove(&original.name());
    }
    assert_eq!(errors.len(), 2);
    assert!(errors[0].to_string().contains("endpoint"));
    assert!(
        errors[1]
            .to_string()
            .contains("unable to initialize the queue store of s3lite-http-unusable-queue")
    );
    assert_eq!(current.len(), 3);
    assert!(current[..2].iter().any(|target| target.string() == "registry-reload"));
    assert!(Arc::ptr_eq(&current[2], &kafka));
    assert_eq!(migrated.unwrap(), Some(pending_entry));
    independent_sink_cancelled.unwrap();
}

#[tokio::test]
async fn system_and_audit_updates_publish_to_their_own_registries() {
    let context = Ctx::background().child();
    let _cancel_on_exit = context.to_token().drop_guard();
    let system_configs = HashMap::from([("system".into(), webhook_config("system-registry"))]);
    let audit_configs = HashMap::from([("audit".into(), webhook_config("audit-registry"))]);
    assert!(update_http_webhooks(&context, &system_configs).await.is_empty());
    assert!(update_audit_webhooks(&context, &audit_configs).await.is_empty());

    let kafka_configs = Config {
        audit_kafka: HashMap::from([
            (
                "invalid".into(),
                kafka::Config {
                    enabled: true,
                    ..Default::default()
                },
            ),
            ("disabled".into(), kafka::Config::default()),
        ]),
        ..Default::default()
    };
    let errors = update_audit_kafka_targets(&context, &kafka_configs).await;
    let system = SYSTEM_TARGETS.get();
    let audit = AUDIT_TARGETS.get();
    update_http_webhooks(&context, &HashMap::new()).await;
    update_audit_webhooks(&context, &HashMap::new()).await;
    update_audit_kafka_targets(&context, &Config::default()).await;

    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].to_string(), "no broker address found");
    assert_eq!(
        system.iter().map(|target| target.string()).collect::<Vec<_>>(),
        ["system-registry"]
    );
    assert_eq!(
        audit.iter().map(|target| target.string()).collect::<Vec<_>>(),
        ["kafka", "audit-registry"]
    );
}

#[tokio::test]
async fn kafka_registry_initializes_enabled_targets_before_returning_them() {
    let context = Ctx::background();
    let enabled = kafka::Config {
        enabled: true,
        topic: "audit-archive".into(),
        ..Default::default()
    };
    let configs = HashMap::from([
        ("enabled".into(), enabled),
        ("disabled".into(), kafka::Config::default()),
    ]);

    let (targets, errors) = init_kafka_targets_with(&context, &configs, |config| {
        Arc::new(RegisteredSink {
            name: config.topic,
            kind: types::TARGET_KAFKA,
            cancelled: None,
            initialized: AtomicBool::new(false),
        })
    })
    .await;

    assert!(errors.is_empty());
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].string(), "audit-archive");
    assert_eq!(targets[0].type_(), types::TARGET_KAFKA);
    assert!(targets[0].is_online(&context));
}
