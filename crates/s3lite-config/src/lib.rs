//! s3lite-config (rank R2): the server configuration core. It depends on `s3lite-gostd`, `s3lite-kernel` and
//! `s3lite-s3client` (for the `set::StringSet` type that is part of the public API) and on utility crates; it has no
//! knowledge of the logger, HTTP servers, KMS, events or any application context.
//!
//! # Public contract
//!
//! Downstream crates import exactly the modules below. The tree mirrors the monolith (`internal::config`, `pkg`), so
//! the application crate `s3lite-services` keeps the old paths alive with `pub use s3lite_config::internal::config::*;` (plus the sub-trees
//! that stayed in the root, see below) and `pub use s3lite_config::pkg::{console, quick};`. Item names keep the
//! spelling of the ported packages (`LookupConfig`, `SetKVS`, `DefaultKVS`, ...); fallible functions return
//! `anyhow::Result`; user-facing errors are [`Err`](internal::config::Err) values (message, action, hint) wrapped in
//! `anyhow::Error`. Error texts are not a wire contract; the key names, sub-system names, defaults and environment
//! variable names are.
//!
//! ## `internal::config`: the model
//! * [`KV`](internal::config::KV), [`KVS`](internal::config::KVS) (ordered key/value list, `Get`, `Set`, `Lookup`,
//!   `Delete`, `Keys`, `String` in the `k=v k2="two words"` text form; JSON `[{"key","value"}]`, an empty list is
//!   `null` like Go's nil slice) and [`Config`](internal::config::Config) (`sub-system -> target -> KVS`).
//! * Parsing and printing: `SetKVS` (`mc admin config set` text, quoting, implicit `enable=on`, non-optional keys),
//!   `GetKVS`, `DelKVS`, `ReadConfig`, `DelFrom`, `GetSubSys`, `ParseConfigTargetID`, `Merge`/`MergeWith` (defaults,
//!   renamed sub-systems, deleted keys), `New`, `Clone`, `RedactSensitiveInfo`, `GetSubsysInfo` with
//!   `SubsysInfo::{WriteTo, AddEnvString}`, `ResolveConfigParam` / `GetResolvedConfigParams` (env > store > default)
//!   and `GetAvailableTargets` (store plus `S3LITE_<SUBSYS>_<KEY>_<target>` environment variables).
//! * Validation: `CheckValidKeys` (function and method), `LookupSite`, `LookupWorm`, `ParseBool`/`BoolFlag`,
//!   `ParseTrustedProxies`, the UI errors `Err*` with `ErrorToErr` / `FmtError`.
//! * Registries (process-wide, written once at start-up by the server): `RegisterDefaultKVS` / `DefaultKVS`,
//!   `RegisterHelpSubSys` / `HelpSubSysMap`, `RegisterHelpDeprecatedSubSys`; the sub-system name sets `SubSystems`,
//!   `SubSystemsDynamic`, `SubSystemsSingleTargets`, `NotifySubSystems`, `LambdaSubSystems`, `LoggerSubSystems`.
//! * TLS material: `ParsePublicCertFile`, `LoadX509KeyPair` (legacy encrypted PEM keys via `S3LITE_CERT_PASSWD`),
//!   `DecryptLegacyPEM`, `EnsureCertAndKey`, `CertificateText`.
//! * File shapes: `ServerConfig`, `ServerConfigV1`, `ServerConfigCommon`, `Opts`.
//!
//! ## `internal::config::{api, batch, browser, callhome, compress, drive, heal, ilm, scanner, storageclass, subnet}`
//! Each has `DefaultKVS`, `Help`, a `Config` value and `LookupConfig(&KVS)` that applies the environment overrides
//! (`S3LITE_API_REQUESTS_MAX`, ...) over the stored values over the defaults and validates the result. The runtime
//! `Config` values of the dynamic sub-systems have their own lock (`Update`, accessors). `storageclass` also owns
//! parity validation (`ValidateParity`, `DefaultParityBlocks`), `SetLogOnceHook` (see below) and `SetStorageClass`;
//! `compress` owns `SetCompressionConfig`. `subnet` is parsed for compatibility only: it never contacts a service.
//!
//! ## `pkg`
//! * [`quick`](pkg::quick): versioned JSON/YAML config files on disk (tab indented, HTML-escaped like Go, `.old`
//!   backup, 0600 files in 0700 directories, Go-style decode errors) or in etcd (`LoadConfig`, `SaveConfig`,
//!   `GetVersion`, `New`, `Config::{Load, Save, Diff, DeepDiff}`, `FormatJSONSyntaxError`).
//! * [`console`](pkg::console): colored console printing (`Print*`, `Info*`, `Error*`, `Debug*`, `Fatal*`,
//!   `SetColor`, `Colorize`); `Fatal*` exits the process with status 1.
//!
//! # What stayed in the root crate, and why
//! `internal::config::{dns, etcd, identity, lambda, notify, policy}` and `internal::config::crypto` import higher
//! crates (HTTP, the logger, KMS, events, the identity providers, etcd) and move with them in later waves; they use
//! this crate through the re-export of `s3lite-services` (`crate::internal::config::...`). `config::crypto` needs the KMS, so it stays
//! with `s3lite-crypto`'s wave.
//!
//! # Cut edges
//! * `storageclass` logged through the logger. The logger sits above this crate, so [`LogOnceFn`] /
//!   [`SetLogOnceHook`](internal::config::storageclass::SetLogOnceHook) is the injection point: the root installs the
//!   logger's `LogOnceIf` in `bootstrap::init_all`; without a hook the message goes to stderr.
//! * The sub-system name constants, `SanitizeValue`, `HasSpace` (from `s3lite-madmin`) and the two default
//!   credential constants (from `s3lite-auth`) are private copies in this crate (`madmin.rs`, `internal/auth.rs`),
//!   because `s3lite-madmin` is ranked after this crate. The root test `tests/config_madmin_parity.rs` pins every
//!   value against the originals. The public names are `config::Default`, `config::SubSystems`, ... as before.
//!
//! # Global state
//! The registries named above, the console theme and color switch, and the storage-class log hook. (The Go
//! per-sub-system locks `configLock`, `configMu`, ... and `siteLK` guarded no data of their own; `Update` takes
//! `&mut self`, so the borrow rules replace them and they are gone.) None of it is reachable from another crate except
//! through the items named here. Tests that read the environment hold `s3lite_kernel::pkg::env::LockSetEnv()`.
//!
//! # Known behaviours kept from the ported code
//! The deprecated scanner settings (`delay`, `max_wait`, `cycle`) are validated but the speed preset that follows
//! overwrites them; `S3LITE_DELETE_CLEANUP_INTERVAL` and `_S3LITE_OBJECT_MAX_VERSIONS` are read only when the key has
//! no value in the stored KVS; std `Duration` fields of `Config` structs serialize as `{secs, nanos}`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod madmin;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
