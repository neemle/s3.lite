//! Composition-root bootstrap: Rust has no life-before-main, so every Go `func init()` of the
//! original program is called here, once, in Go package-initialisation order (dependencies first,
//! `internal/init` first of all, then the `cmd` package files in filename order).
//! Go package-level variable initialisers are Rust `Lazy`/`LazyLock` statics; the ones whose Go
//! `init()` body only fills a variable are forced here so a bad env value fails at boot, not later.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

use std::sync::Once;

pub mod env_apply;
pub mod env_server;
pub mod env_spec;
pub mod metacache_env;
pub mod console_env;
pub mod gateway_env;
pub mod types_env;
pub mod rpc_client_env;
pub mod xl_storage_env;
pub mod erasure_env;

static INIT_ALL: Once = Once::new();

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

/// Runs every Go `init()` equivalent exactly once.
pub fn init_all() {
    INIT_ALL.call_once(|| {
        install_panic_hook();
        s3lite_rt::supervisor::set_log_sink(|msg| crate::internal::logger::Error("%s", &[&msg]));
        // s3lite-config cannot see the logger (it sits above it): hand it the "log once" sink.
        crate::internal::config::install_hooks();
        // s3lite-http sits below the logger: hand its REST client the "log once" and event sinks.
        s3lite_http::internal::rest::SetLogOnceHook(|ctx, subsystem, err, id| crate::internal::logger::LogOnceIf(ctx, subsystem, err, id, &[]));
        s3lite_http::internal::rest::SetLogEventHook(crate::internal::logger::Event);
        // s3lite-hash sits at the logger's rank: hand it the sink for its internal errors.
        crate::internal::hash::SetLogIfHook(|err| crate::internal::logger::Error("%s", &[&format!("hash: {err:#}")]));
        // s3lite-logger cannot see the HTTP layer: hand it the deployment ID, source IP and response statistics readers.
        crate::internal::logger::install_hooks();
        // Rust-only: rustls 0.23 cannot pick a process-level CryptoProvider when both `ring` and
        // `aws-lc-rs` are compiled in (reqwest + tokio-rustls), so install one explicitly.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

        // Typed errors that must survive &Error -> Error re-wrapping (anyhow::Error is not Clone).
        // s3lite-types reads the process-wide server state (port, host, TLS, pools, ...) through a hook.
        types_env::install_server_env();
        // s3lite-rpc-client reads the transport, token, grid managers and drive timeout through a hook as well.
        rpc_client_env::install_rpc_client_env();
        // s3lite-metacache reads the debug switch, the object layer and the bucket configuration through a hook.
        metacache_env::install_metacache_env();
        // s3lite-console reads the error mapper, boot time, endpoint, build and usage of the root through a hook.
        console_env::install_console_env();
        // s3lite-gateway-ftp reads the listener settings, trace pipe and IAM system of the root through a hook.
        gateway_env::install_gateway_env();
        // s3lite-xl-storage (the local drive) reads the drive config, node name, trace bus, ... and calls the scanner and walker back.
        xl_storage_env::install_xl_storage_env();
        // s3lite-erasure (the object engine) reads the drive timeout, the storage adapters and the tracker store of the root.
        erasure_env::install_erasure_env();
        crate::cmd::registerErrorCloners();
        // site-replication errors (the type lives in the root, the registry in s3lite-types).
        crate::cmd::registerCloneableTyped::<crate::cmd::SRError>();
        register_typed_error_cloners();
        // batch replicate: lets the S3 client snowball writer read the object readers of the job (was never registered, small objects were dropped).
        crate::cmd::registerSnowballContentResolver();

        // main.go: `_ "internal/init"` -- MUST be first (TZ=UTC).
        crate::internal::init::init();

        // internal/* packages (dependency order).
        crate::internal::jwt::init(); // internal/jwt/parser.go
        let _ = &*crate::internal::dsync::lockRetryMinInterval; // internal/dsync/drwmutex.go
        let _ = &*crate::internal::dsync::dsyncLog;
        crate::internal::grid::init_handlers(); // internal/grid/handlers.go
        crate::internal::handlers::init(); // internal/handlers/proxy.go
        crate::internal::config::identity::openid::ecdsa_sha3_contrib::init(); // ecdsa-sha3_contrib.go
        crate::internal::config::identity::openid::rsa_sha3_contrib::init(); // rsa-sha3_contrib.go
        let _ = &*crate::internal::s3select::parquetSupport; // internal/s3select/select.go

        // cmd package: init() of each file, in filename order.
        crate::cmd::common_main::init(); // common-main.go
        let _ = &*crate::cmd::hashPathCutSet; // data-usage-cache.go
        crate::cmd::globals::init(); // globals.go
        // metacache-set.go: gob.Register -- not applicable in Rust.
        crate::cmd::metrics_resource::init_metrics_resource(); // metrics-resource.go
        crate::cmd::metrics_v2::init_metrics_v2(); // metrics-v2.go
        crate::cmd::metrics::init_metrics(); // metrics.go
        let _ = &*crate::cmd::compressOpts; // object-api-utils.go
        crate::cmd::os_instrumented::init(); // os-instrumented.go
        let _ = &*crate::cmd::xlVersionCurrent; // xl-storage-format-v2.go
        let _ = &*crate::cmd::alignedBuf; // xl-storage.go
    });
}

/// Typed errors that `toAPIErrorCode` / `errors.Is` match on and that cross `&Error` -> `Error` copies: an unregistered type is
/// reduced to its message and falls through to InternalError (e.g. `mc event add` with an unknown ARN, an invalid IAM policy).
/// Lives in the composition root because the types belong to many modules.
fn register_typed_error_cloners() {
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrInvalidFilterName>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrFilterNamePrefix>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrFilterNameSuffix>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrInvalidFilterValue>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrDuplicateEventName>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrUnsupportedConfiguration>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrDuplicateQueueConfiguration>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrUnknownRegion>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrARNNotFound>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrInvalidARN>();
    crate::cmd::registerCloneableTyped::<crate::internal::event::ErrInvalidEventName>();
    crate::cmd::registerCloneableTyped::<crate::internal::config::lambda::event::ErrUnknownRegion>();
    crate::cmd::registerCloneableTyped::<crate::internal::config::lambda::event::ErrARNNotFound>();
    crate::cmd::registerCloneableTyped::<crate::internal::config::lambda::event::ErrInvalidARN>();
    crate::cmd::registerCloneableTyped::<crate::s3_client::pkg::tags::Error>();
    crate::cmd::registerCloneableTyped::<crate::internal::crypto::Error>();
    crate::cmd::registerCloneableTyped::<crate::internal::kms::Error>();
    crate::cmd::registerCloneableTyped::<crate::cmd::batchReplicationJobError>();
    crate::cmd::registerCloneableTyped::<crate::pkg::policy::Error>();
    crate::cmd::registerCloneableTyped::<crate::internal::bucket::versioning::Error>();
    crate::cmd::registerCloneableTyped::<crate::internal::bucket::replication::Error>();
    crate::cmd::registerCloneableTyped::<crate::internal::bucket::lifecycle::Error>();
}
