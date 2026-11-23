use crate::internal::logger::target::loggertypes as types;
use crate::internal::logger::LogSink;
use s3lite_ctx::Ctx;

/// A log target that answers or not.
pub(super) struct Sink {
    pub(super) name: &'static str,
    pub(super) endpoint: &'static str,
    pub(super) online: bool,
}

#[async_trait::async_trait]
impl LogSink for Sink {
    fn string(&self) -> String {
        self.name.to_string()
    }

    fn endpoint(&self) -> String {
        self.endpoint.to_string()
    }

    fn stats(&self) -> types::TargetStats {
        types::TargetStats::default()
    }

    async fn initialize(&self, _ctx: &Ctx) -> anyhow::Result<()> {
        Ok(())
    }

    fn is_online(&self, _ctx: &Ctx) -> bool {
        self.online
    }

    fn cancel(&self) {}

    fn deliver_entry(&self, _ctx: &Ctx, _entry: &dyn std::any::Any) -> anyhow::Result<()> {
        Ok(())
    }

    fn type_(&self) -> types::TargetType {
        types::TARGET_HTTP
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
