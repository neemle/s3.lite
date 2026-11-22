//! PORT OF go-src/cmd/consolelogger.go (205 lines)
#![warn(unused_must_use)]
use std::sync::Arc;
use s3lite_service_core::cmd::DEFAULT_LOG_BUFFER_COUNT;
use s3lite_service_core::cmd::HTTPConsoleLoggerSys;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::RingRing;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use s3lite_admin_types;
use s3lite_admin_types::logger::log;
use crate::internal::logger;
use s3lite_logsink::internal::logger::target::console;
use s3lite_logsink::internal::logger::target::loggertypes as types;
use s3lite_kernel::domain::kernel::pubsub;
use s3lite_kernel::domain::kernel::net as xnet;






/// NewConsoleLogger - creates new HTTPConsoleLoggerSys with all nodes subscribed to
/// the console logging pub sub system
pub fn new_console_logger(_ctx: &Ctx, writer: Box<dyn std::io::Write + Send + Sync>) -> Arc<HTTPConsoleLoggerSys> {
    Arc::new(HTTPConsoleLoggerSys {
        total_messages: AtomicI64::new(0),
        failed_messages: AtomicI64::new(0),
        rw_mutex: parking_lot::RwLock::new(()),
        pubsub: pubsub::new::<log::Info, admin_types::LogMask>(8),
        console: console::new(writer),
        node_name: parking_lot::Mutex::new(String::new()),
        log_buf: parking_lot::Mutex::new(RingRing::new(DEFAULT_LOG_BUFFER_COUNT)),
    })
}


// Target interface (logger::Target): forwards to the inherent methods above.
#[async_trait::async_trait]
impl logger::Target for HTTPConsoleLoggerSys {
    fn string(&self) -> String {
        HTTPConsoleLoggerSys::string(self)
    }
    fn endpoint(&self) -> String {
        HTTPConsoleLoggerSys::endpoint(self)
    }
    fn stats(&self) -> types::TargetStats {
        HTTPConsoleLoggerSys::stats(self)
    }
    async fn initialize(&self, ctx: &Ctx) -> Result<()> {
        HTTPConsoleLoggerSys::initialize(self, ctx)
    }
    fn is_online(&self, ctx: &Ctx) -> bool {
        HTTPConsoleLoggerSys::is_online(self, ctx)
    }
    fn cancel(&self) {
        HTTPConsoleLoggerSys::cancel(self)
    }
    fn deliver_entry(&self, ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        self.send_entry(ctx, entry)
    }
    fn type_(&self) -> types::TargetType {
        HTTPConsoleLoggerSys::type_(self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}
