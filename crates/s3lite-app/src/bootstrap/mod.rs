//! Composition-root bootstrap: Rust has no life-before-main, so every Go `func init()` of the original program is
//! called here, once, in Go package-initialisation order (dependencies first, `internal/init` first of all, then the
//! `cmd` package files in filename order). `init_all` reads as the wiring plan of the process: process-wide hooks,
//! log sinks, the environments of the library crates (the adapters of their ports), the typed-error registry and the
//! package initialisers.
//! Go package-level variable initialisers are Rust `Lazy`/`LazyLock` statics; the ones whose Go `init()` body only
//! fills a variable are forced here so a bad env value fails at boot, not later.
#![warn(unused_must_use)]

use s3lite_services::cmd::HostPorts;
use s3lite_api::internal;
use s3lite_api::prelude::Error;
use s3lite_ctx::Ctx;

use crate::cmd::App;

/// Runs every Go `init()` equivalent. The process entry calls it exactly once, before anything else.
pub(crate) fn init_all(app: App) {
    install_process_hooks();
    install_log_sinks(app);
    run_package_inits(app);
}

/// Go prints the goroutine stack and exits on an unrecovered panic. This port isolates panics per request and per task
/// (a panic never ends the process), so this hook is the one place every panic is reported with its stack, wherever
/// it is caught later: the default message and location, then the backtrace (unless RUST_BACKTRACE already prints it).
fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        if std::env::var_os("RUST_BACKTRACE").is_none() {
            eprintln!("stack of the panic above:\n{backtrace}");
        }
        s3lite_rt::supervisor::note_panic_backtrace(backtrace);
    }));
}

/// Process-wide hooks: the panic reporter and the TLS crypto provider.
fn install_process_hooks() {
    install_panic_hook();
    s3lite_tlskit::install_default_crypto_provider();
}

/// What the supervisor of the runtime reports (a panic of a background task, a restart).
fn log_supervisor_message(message: &str) {
    internal::logger::error("%s", &[&message]);
}

/// What the REST client of the HTTP crate reports once per distinct error.
fn log_rest_error_once(ctx: &Ctx, subsystem: &str, err: &Error, id: &str) {
    internal::logger::log_once_if(ctx, subsystem, err, id, &[]);
}

/// What the hash crate reports about a failure it cannot return.
fn log_hash_error(err: Error) {
    internal::logger::error("%s", &[&format!("hash: {err:#}")]);
}

/// The lower crates sit below the logger: hand each the sink it reports through.
fn install_log_sinks(app: App) {
    s3lite_rt::supervisor::set_log_sink(log_supervisor_message);
    // s3lite-config cannot see the logger (it sits above it): hand it the "log once" sink.
    internal::config::install_hooks();
    // s3lite-http sits below the logger: hand its REST client the "log once" and event sinks.
    s3lite_http::internal::rest::set_log_once_hook(log_rest_error_once);
    s3lite_http::internal::rest::set_log_event_hook(internal::logger::event);
    // s3lite-hash sits at the logger's rank: hand it the sink for its internal errors.
    internal::hash::set_log_if_hook(log_hash_error);
    // s3lite-logger cannot see the HTTP layer: hand it the deployment ID, source IP and response statistics readers.
    internal::logger::install_hooks(HostPorts::of(app));
}

/// The Go `init()` of every package and of the `cmd` files, in the order Go runs them.
fn run_package_inits(app: App) {
    // main.go: `_ "internal/init"` -- MUST be first (TZ=UTC).
    internal::init::init();
    init_internal_packages();
    init_cmd_files(app);
}

/// internal/* packages (dependency order).
fn init_internal_packages() {
    internal::jwt::init(); // internal/jwt/parser.go
    let _ = &*internal::dsync::LOCK_RETRY_MIN_INTERVAL; // internal/dsync/drwmutex.go
    let _ = &*internal::dsync::DSYNC_LOG;
    internal::config::identity::openid::ecdsa_sha3_contrib::init(); // ecdsa-sha3_contrib.go
    internal::config::identity::openid::rsa_sha3_contrib::init(); // rsa-sha3_contrib.go
    let _ = &*internal::s3select::PARQUET_SUPPORT; // internal/s3select/select.go
}

/// cmd package: init() of each file, in filename order.
fn init_cmd_files(app: App) {
    use s3lite_services::cmd::COMPRESS_OPTS;
    use s3lite_types::cmd::XL_VERSION_CURRENT;

    use s3lite_xl_storage::cmd::ALIGNED_BUF;
    use s3lite_services::cmd::{metrics, metrics_resource, metrics_v2};
    crate::cmd::common_main::init(app); // common-main.go

    // metacache-set.go: gob.Register -- not applicable in Rust.
    metrics_resource::init_metrics_resource(app); // metrics-resource.go
    metrics_v2::init_metrics_v2(app); // metrics-v2.go
    metrics::init_metrics(app); // metrics.go
    let _ = &*COMPRESS_OPTS; // object-api-utils.go
    let _ = &*XL_VERSION_CURRENT; // xl-storage-format-v2.go
    let _ = &*ALIGNED_BUF; // xl-storage.go
}

#[cfg(test)]
mod tests;
