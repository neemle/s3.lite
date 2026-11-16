//! Composition-root bootstrap: Rust has no life-before-main, so every Go `func init()` of the original program is
//! called here, once, in Go package-initialisation order (dependencies first, `internal/init` first of all, then the
//! `cmd` package files in filename order). `init_all` reads as the wiring plan of the process: process-wide hooks,
//! log sinks, the environments of the library crates (the adapters of their ports), the typed-error registry and the
//! package initialisers.
//! Go package-level variable initialisers are Rust `Lazy`/`LazyLock` statics; the ones whose Go `init()` body only
//! fills a variable are forced here so a bad env value fails at boot, not later.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

use std::sync::Once;

use s3lite_api::cmd::{registerSnowballContentResolver, SRError};
use s3lite_types::cmd::{registerCloneableTyped, registerErrorCloners};
use s3lite_api::{internal, pkg, s3_client};

use crate::adapters;

static INIT_ALL: Once = Once::new();

/// Runs every Go `init()` equivalent exactly once.
pub fn init_all() {
    INIT_ALL.call_once(|| {
        install_process_hooks();
        install_log_sinks();
        install_envs();
        register_typed_errors();
        run_package_inits();
    });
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
    // Rust-only: rustls 0.23 cannot pick a process-level CryptoProvider when both `ring` and
    // `aws-lc-rs` are compiled in (reqwest + tokio-rustls), so install one explicitly.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// The lower crates sit below the logger: hand each the sink it reports through.
fn install_log_sinks() {
    s3lite_rt::supervisor::set_log_sink(|msg| internal::logger::Error("%s", &[&msg]));
    // s3lite-config cannot see the logger (it sits above it): hand it the "log once" sink.
    internal::config::install_hooks();
    // s3lite-http sits below the logger: hand its REST client the "log once" and event sinks.
    s3lite_http::internal::rest::SetLogOnceHook(|ctx, subsystem, err, id| internal::logger::LogOnceIf(ctx, subsystem, err, id, &[]));
    s3lite_http::internal::rest::SetLogEventHook(internal::logger::Event);
    // s3lite-hash sits at the logger's rank: hand it the sink for its internal errors.
    internal::hash::SetLogIfHook(|err| internal::logger::Error("%s", &[&format!("hash: {err:#}")]));
    // s3lite-logger cannot see the HTTP layer: hand it the deployment ID, source IP and response statistics readers.
    internal::logger::install_hooks();
}

/// The environments of the library crates (adapters of their ports) that read the process-wide state.
fn install_envs() {
    // s3lite-types (server state), s3lite-rpc-client (transport, grid), s3lite-metacache (debug switch, object layer,
    // bucket config), s3lite-xl-storage (drive config, trace bus, walker) and s3lite-erasure (drive timeout, storage
    // adapters, tracker store) read the statics of s3lite-services: installed by the crate that owns the statics.
    s3lite_services::envs::install_lower_envs();
    // s3lite-console reads the error mapper, boot time, endpoint, build and usage of the root through a hook.
    adapters::console_env::install_console_env();
    // s3lite-gateway-ftp reads the listener settings, trace pipe and IAM system of the root through a hook.
    adapters::gateway_env::install_gateway_env();
}

/// Typed errors that must survive &Error -> Error re-wrapping (anyhow::Error is not Clone), and the object-reader
/// resolver of the batch-replicate snowball writer.
fn register_typed_errors() {
    registerErrorCloners();
    // site-replication errors (the type lives in the services, the registry in s3lite-types).
    registerCloneableTyped::<SRError>();
    register_typed_error_cloners();
    // batch replicate: lets the S3 client snowball writer read the object readers of the job (was never registered, small objects were dropped).
    registerSnowballContentResolver();
}

/// The Go `init()` of every package and of the `cmd` files, in the order Go runs them.
fn run_package_inits() {
    // main.go: `_ "internal/init"` -- MUST be first (TZ=UTC).
    internal::init::init();
    init_internal_packages();
    init_cmd_files();
}

/// internal/* packages (dependency order).
fn init_internal_packages() {
    internal::jwt::init(); // internal/jwt/parser.go
    let _ = &*internal::dsync::lockRetryMinInterval; // internal/dsync/drwmutex.go
    let _ = &*internal::dsync::dsyncLog;
    internal::grid::init_handlers(); // internal/grid/handlers.go
    internal::handlers::init(); // internal/handlers/proxy.go
    internal::config::identity::openid::ecdsa_sha3_contrib::init(); // ecdsa-sha3_contrib.go
    internal::config::identity::openid::rsa_sha3_contrib::init(); // rsa-sha3_contrib.go
    let _ = &*internal::s3select::parquetSupport; // internal/s3select/select.go
}

/// cmd package: init() of each file, in filename order.
fn init_cmd_files() {
    use s3lite_services::cmd::compressOpts;
    use s3lite_types::cmd::xlVersionCurrent;
    use s3lite_types::reloc::usage_cache::hashPathCutSet;
    use s3lite_xl_storage::cmd::alignedBuf;
    use s3lite_services::cmd::{app, globals, metrics, metrics_resource, metrics_v2};
    crate::cmd::common_main::init(); // common-main.go
    let _ = &*hashPathCutSet; // data-usage-cache.go
    globals::init(); // globals.go
    // metacache-set.go: gob.Register -- not applicable in Rust.
    metrics_resource::init_metrics_resource(&app().tele); // metrics-resource.go
    metrics_v2::init_metrics_v2(&app().tele); // metrics-v2.go
    metrics::init_metrics(&app().tele); // metrics.go
    let _ = &*compressOpts; // object-api-utils.go
    s3lite_xl_storage::cmd::os_instrumented::init(); // os-instrumented.go
    let _ = &*xlVersionCurrent; // xl-storage-format-v2.go
    let _ = &*alignedBuf; // xl-storage.go
}

/// Typed errors that `toAPIErrorCode` / `errors.Is` match on and that cross `&Error` -> `Error` copies: an unregistered type is
/// reduced to its message and falls through to InternalError (e.g. `mc event add` with an unknown ARN, an invalid IAM policy).
/// Lives in the composition root because the types belong to many modules.
fn register_typed_error_cloners() {
    registerCloneableTyped::<internal::event::ErrInvalidFilterName>();
    registerCloneableTyped::<internal::event::ErrFilterNamePrefix>();
    registerCloneableTyped::<internal::event::ErrFilterNameSuffix>();
    registerCloneableTyped::<internal::event::ErrInvalidFilterValue>();
    registerCloneableTyped::<internal::event::ErrDuplicateEventName>();
    registerCloneableTyped::<internal::event::ErrUnsupportedConfiguration>();
    registerCloneableTyped::<internal::event::ErrDuplicateQueueConfiguration>();
    registerCloneableTyped::<internal::event::ErrUnknownRegion>();
    registerCloneableTyped::<internal::event::ErrARNNotFound>();
    registerCloneableTyped::<internal::event::ErrInvalidARN>();
    registerCloneableTyped::<internal::event::ErrInvalidEventName>();
    registerCloneableTyped::<internal::config::lambda::event::ErrUnknownRegion>();
    registerCloneableTyped::<internal::config::lambda::event::ErrARNNotFound>();
    registerCloneableTyped::<internal::config::lambda::event::ErrInvalidARN>();
    registerCloneableTyped::<s3_client::pkg::tags::Error>();
    registerCloneableTyped::<internal::crypto::Error>();
    registerCloneableTyped::<internal::kms::Error>();
    registerCloneableTyped::<s3lite_api::cmd::batchReplicationJobError>();
    registerCloneableTyped::<pkg::policy::Error>();
    registerCloneableTyped::<internal::bucket::versioning::Error>();
    registerCloneableTyped::<internal::bucket::replication::Error>();
    registerCloneableTyped::<internal::bucket::lifecycle::Error>();
}
