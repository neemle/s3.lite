use super::{load_plain, reported_when::app};
use crate::MetricsGroupOpts;
use crate::internal::logger::{
    self, Target,
    target::loggertypes::{TARGET_HTTP, TargetStats, TargetType},
};
use s3lite_ctx::Ctx;
use std::{process::Command, sync::Arc};

struct Webhook {
    name: &'static str,
    endpoint: &'static str,
    online: bool,
    stats: TargetStats,
}

#[async_trait::async_trait]
impl Target for Webhook {
    fn string(&self) -> String {
        self.name.into()
    }
    fn endpoint(&self) -> String {
        self.endpoint.into()
    }
    fn stats(&self) -> TargetStats {
        self.stats.clone()
    }
    async fn initialize(&self, _: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }
    fn is_online(&self, _: &Ctx) -> bool {
        self.online
    }
    fn cancel(&self) {}
    fn deliver_entry(&self, _: &Ctx, _: &dyn std::any::Any) -> anyhow::Result<()> {
        Ok(())
    }
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[test]
fn system_and_audit_webhooks_publish_queue_and_delivery_statistics() {
    const CHILD: &str = "S3LITE_METRICS_LOG_TARGETS_TEST_CHILD";
    const TEST: &str =
        "metrics_v3::tests::log_targets::system_and_audit_webhooks_publish_queue_and_delivery_statistics";
    if std::env::var_os(CHILD).is_none() {
        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        return;
    }

    logger::SYSTEM_TARGETS.set(vec![Arc::new(Webhook {
        name: "system",
        endpoint: "https://system-log.example.invalid",
        online: true,
        stats: TargetStats {
            queue_length: 2,
            total_messages: 13,
            failed_messages: 1,
        },
    })]);
    logger::AUDIT_TARGETS.set(vec![Arc::new(Webhook {
        name: "audit",
        endpoint: "https://audit-log.example.invalid",
        online: false,
        stats: TargetStats {
            queue_length: 5,
            total_messages: 21,
            failed_messages: 3,
        },
    })]);
    let app = app();
    let webhook = load_plain(app, "/logger/webhook");
    let audit = load_plain(app, "/audit");
    for (name, state, id, endpoint, queue, total, failed) in [
        (
            "system",
            1.0,
            "sys_http_0",
            "https://system-log.example.invalid",
            2.0,
            13.0,
            1.0,
        ),
        (
            "audit",
            0.0,
            "audit_http_1",
            "https://audit-log.example.invalid",
            5.0,
            21.0,
            3.0,
        ),
    ] {
        for (metric, value) in [
            ("queue_length", queue),
            ("total_messages", total),
            ("failed_messages", failed),
        ] {
            let target = webhook.values[metric]
                .iter()
                .find(|sample| sample.labels["name"] == name)
                .unwrap();
            assert_eq!(target.labels["endpoint"], endpoint);
            assert_eq!(target.value, value, "{name} {metric}");
        }
        for (metric, value) in [
            ("target_queue_length", queue),
            ("total_messages", total),
            ("failed_messages", failed),
        ] {
            let target = audit.values[metric]
                .iter()
                .find(|sample| sample.labels["target_id"] == id)
                .unwrap();
            assert_eq!(target.value, value, "{id} {metric}");
        }
        let v2 = s3lite_rt::block_on(crate::get_webhook_metrics(app).get_value());
        let online = v2
            .iter()
            .find(|metric| metric.description.name == "online" && metric.variable_labels["name"] == name)
            .unwrap();
        assert_eq!(online.value, state);
        let v2 = s3lite_rt::block_on(crate::get_notification_metrics(app, MetricsGroupOpts::default()).get_value());
        let stat = v2
            .iter()
            .find(|metric| {
                metric.description.name == "failed_messages"
                    && metric.variable_labels.get("target_id").is_some_and(|s| s == id)
            })
            .unwrap();
        assert_eq!(stat.value, failed);
    }
}
