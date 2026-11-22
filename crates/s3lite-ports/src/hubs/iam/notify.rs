//! Announcing a change of the IAM data to the peers (and to site replication) after it was written.
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;

#[async_trait::async_trait]
pub trait IamChangeNotifier: Send + Sync {
    async fn notify_for_user(&self, ctx: &Ctx, access_key: &str, is_temp: bool);
    async fn notify_for_service_account(&self, ctx: &Ctx, access_key: &str);
    async fn notify_for_group(&self, ctx: &Ctx, group: &str);
}
