//! Narrow ports of the bucket event notifier (DOS-114): what the request paths, the bucket metadata loader, the admin API and the metrics
//! ask of the notifier without naming it. The notifier (`EventNotifier`) lives in the notification service crate, above this one, and
//! implements them; `EventNotifierHandle` is the slot trait of the process state (`NotifyState::event_notifier`).
//!
//! Why seams (§302.1): the slot is read by crates below the notification service (S3 API, bucket metadata, metrics, admin API) and the
//! notifier needs the process state, so the dependency is inverted across a layer boundary; each trait has >= 2 consumers.
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::lowered::EventArgs;
use s3lite_bucket_types::bucket_meta_types::BucketMetadata;
use s3lite_host_ports::hub_any::HubAny;
use s3lite_s3client::pkg::set;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::event;
use anyhow::Result;
use std::sync::Arc;

/// The notification targets as the consumers read and start them.
/// Contract: `target_list` is the one list the notifier delivers to (the same object on every call); `init_bucket_targets` takes the
/// configured targets over and starts their workers, once, when the object layer is up.
pub trait NotificationTargets: Send + Sync {
    fn target_list(&self) -> Arc<event::TargetList>;
    fn targets(&self) -> Vec<Arc<dyn event::Target>>;
    fn get_arn_list(&self) -> Vec<String>;
    fn init_bucket_targets(&self) -> Result<()>;
}

/// The bucket notification rules and the delivery of an event along them.
/// Contract: a rules map replaces the previous one of the bucket (an empty one removes it); `deliver_entry` sends to the targets whose
/// rules match, synchronously when the API configuration says so.
pub trait NotificationRules: Send + Sync {
    fn set(&self, bucket: &str, metadata: &BucketMetadata);
    fn add_rules_map(&self, bucket_name: &str, rules_map: event::RulesMap);
    fn remove_notification(&self, bucket_name: &str);
    fn remove_all_bucket_targets(&self);
    fn deliver_entry(&self, args: EventArgs);
}

/// The slot trait of `NotifyState::event_notifier`.
pub trait EventNotifierHandle: HubAny + NotificationTargets + NotificationRules + Send + Sync {}
impl<T: HubAny + NotificationTargets + NotificationRules + Send + Sync> EventNotifierHandle for T {}
