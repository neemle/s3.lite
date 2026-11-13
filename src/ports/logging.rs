//! Log-sink port. Replaces Go `logger.Target` (internal/logger/targets.go).
use crate::internal::logger::target::loggertypes as types;
use crate::vendor::context::Context;
use crate::prelude::*;

// Target is the entity that we will receive
// a single log entry and Send it to the log target
//
//	e.g. Send the log to a http server
#[async_trait::async_trait]
pub trait LogSink: Send + Sync {
    fn String(&self) -> String;
    fn Endpoint(&self) -> String;
    fn Stats(&self) -> types::TargetStats;
    async fn Init(&self, ctx: &Context) -> Result<()>;
    fn IsOnline(&self, ctx: &Context) -> bool;
    fn Cancel(&self);
    fn Send(&self, ctx: &Context, entry: &dyn std::any::Any) -> Result<()>;
    fn Type(&self) -> types::TargetType;
    // as_any - needed for the `.(*http.Target)` type assertion in updateHTTPTargets
    fn as_any(&self) -> &dyn std::any::Any;
}
