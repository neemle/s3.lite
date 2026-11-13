//! Composition-root bootstrap: Rust has no life-before-main, so every Go `func init()` of the
//! original program is called here, once, in Go package-initialisation order (dependencies first,
//! `internal/init` first of all, then the `cmd` package files in filename order).
//! Go package-level variable initialisers are Rust `Lazy`/`LazyLock` statics; the ones whose Go
//! `init()` body only fills a variable are forced here so a bad env value fails at boot, not later.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]

use std::sync::Once;

pub mod env_apply;
pub mod env_server;
pub mod env_spec;

static INIT_ALL: Once = Once::new();

/// Runs every Go `init()` equivalent exactly once.
pub fn init_all() {
    INIT_ALL.call_once(|| {
        // Rust-only: rustls 0.23 cannot pick a process-level CryptoProvider when both `ring` and
        // `aws-lc-rs` are compiled in (reqwest + tokio-rustls), so install one explicitly.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

        // Typed errors that must survive &Error -> Error re-wrapping (anyhow::Error is not Clone).
        crate::cmd::registerErrorCloners();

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
