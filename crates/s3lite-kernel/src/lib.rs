//! s3lite-kernel (rank R1): small, dependency-light helpers shared by every layer above it. It depends only
//! on the R0 crates `s3lite-sysio` and `s3lite-gostd` (the latter without its heavy client features) and on
//! utility crates; it has no knowledge of storage, IAM, HTTP servers or configuration.
//!
//! # Public contract
//!
//! Downstream crates may import exactly the modules below. The tree mirrors the layout the code had in the
//! monolith (`domain::kernel`, `internal`, `pkg`), so the root crate keeps the old paths alive with one-line
//! facades (`pub use s3lite_kernel::domain::kernel;`, `pub use s3lite_kernel::internal::ioutil;`, ...). Item
//! names keep the spelling of the ported packages (`ParseHost`, `IoCloser`, ...); fallible functions return `anyhow::Result`; the error
//! texts of the ported functions are part of the behaviour (tests pin them). Nothing here is `async` unless
//! the item says so, and nothing spawns a task unless the item says so.
//!
//! ## `domain::kernel`
//! * Identifiers and parsing: [`arn`](domain::kernel::arn) (IAM role ARNs: `NewIAMRoleARN`, `Parse`),
//!   [`amztime`](domain::kernel::amztime) (AWS date formats: `Parse`, `ParseHeader`, `ParseReplicationTS`,
//!   `ISO8601Format`/`ISO8601Parse`), [`net`](domain::kernel::net) (URL parser and printer `URL`,
//!   `Host`, `Port`, `SplitHostPort`, `JoinHostPort`, and the network-error classifiers `IsConnRefusedErr`,
//!   `IsConnResetErr`, `IsNetworkOrHostDown`), [`url`](domain::kernel::url) (query/path escaping),
//!   [`ellipses`](domain::kernel::ellipses) (`{1...4}` / `{a,b}` argument expansion),
//!   [`wildcard`](domain::kernel::wildcard) (`Match`, `MatchSimple`, `MatchAsPatternPrefix`, `Has`),
//!   [`mimedb`](domain::kernel::mimedb) (extension to content type), [`xtime`](domain::kernel::xtime)
//!   (durations with `d`/`w` units), [`words`](domain::kernel::words) (edit distance),
//!   [`set`](domain::kernel::set) (`StringSet`), [`trie`](domain::kernel::trie), [`color`](domain::kernel::color)
//!   (terminal colors with a process-wide off switch).
//! * Concurrency and buffers: [`once`](domain::kernel::once) (`Init`: run-until-success, `Singleton`),
//!   [`lsync`](domain::kernel::lsync) (`LRWMutex`, a cancellable try-lock RW mutex with `GetLock`/`GetRLock`
//!   and a `DRLocker`), [`pubsub`](domain::kernel::pubsub) (`PubSub<T, M>` with mask-filtered subscribers, JSON
//!   pumps and a subscriber limit; needs a tokio runtime), [`workers`](domain::kernel::workers) (ticket pool),
//!   [`cachevalue`](domain::kernel::cachevalue) (TTL cache with last-good and no-wait refresh, sync and async
//!   update functions), [`bpool`](domain::kernel::bpool) (`BytePoolCap`, `Pool<T>`),
//!   [`ringbuffer`](domain::kernel::ringbuffer) (blocking/non-blocking byte ring buffer),
//!   [`dynamic_timeouts`](domain::kernel::dynamic_timeouts) (adaptive timeouts), [`randreader`](domain::kernel::randreader)
//!   (infinite pseudo-random reader).
//! * Time shims `goduration`, `gotime`, `time` are re-exported from `s3lite-gostd` (they live there).
//!
//! ## `internal`
//! * [`ioutil`](internal::ioutil): the `io` stand-ins (`IoCloser`, `IoReadCloser`, `IoWriter`,
//!   `IoWriteCloser`, `io_ReadFull`, `io_CopyBuffer`, `io_Pipe`), `WaitPipe`, `Copy`, `CopyAligned`, `AppendFile`,
//!   `ReadFile`, `HardLimitReader`, `SkipReader`, `LimitedWriter`, `WriteOnClose`, `NopCloser`, the O_DIRECT block
//!   pools and `WithDeadline`/`DeadlineWorker`/`DeadlineWriter`. A panic inside work run by `WithDeadline` is
//!   converted into an error; at most `maxDeadlineWorkPanicStacks` stack traces are written to stderr.
//! * [`init`](internal::init): `init()` forces the process time zone to UTC.
//! * [`bucket::bandwidth`](internal::bucket::bandwidth): per-bucket replication bandwidth throttling: `Monitor`
//!   (`NewMonitor`, `GetReport`, `SetBandwidthLimit`, `DeleteBucket`, ...), the `MonitoredReader` that paces a
//!   reader, and the `BucketBandwidthReport` / `Details` report types (moved here from the root crate so grid,
//!   replication and the cluster stems share one leaf).
//! * [`net`](internal::net): `GetInterfaceNetStats` and the `NetDevLine` counter type (moved here from
//!   `madmin`; the wire names are frozen, `madmin` re-exports it).
//!
//! ## `panics`
//! The single `catch_unwind` of the code base: `guarded`, `join_result`, `spawn_isolated`, `supervise`,
//! `TaskPanic`, `TaskError`, `panic_message`. Callers that run callbacks or tasks use these to turn a panic into
//! an error value (needs `panic = "unwind"`).
//!
//! ## `pkg`
//! * [`env`](pkg::env): environment lookup with `env://` / `env+tls://` remote values (`Get`, `GetInt`,
//!   `GetDuration`, `LookupEnv`, `List`, global on/off switch, root CA registration).
//! * [`os`](pkg::os): `IsNotExist`, `IsExist`, `IsPermission`, `IsTimeout` over `anyhow` chains.
//! * [`sync`](pkg::sync): `errgroup` (`WithNErrs`, `Go`, `Wait`; tasks run on tokio, panics become errors).
//!
//! # Global state
//! The only process-wide state is: the color switch (`color::TurnOn/TurnOff`), the environment switch and
//! root CAs of `pkg::env`, the pubsub byte-buffer source `pubsub::GetByteBuffer`, the O_DIRECT block pools
//! of `ioutil`, and the panic counter of `ioutil::WithDeadline`. None of it is reachable from another crate
//! except through the items named here.
//!
//! # Platform notes
//! `internal::ioutil::append_file_windows`, `read_file_noatime_notsupported`, `internal::init::init_darwin_amd64`
//! and the non-Linux `GetInterfaceNetStats` are compiled only on their platforms; they are listed as exempt
//! (with reasons) in `arch/coverage/s3lite-kernel.json`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub mod domain;
pub mod internal;
pub mod panics;
pub mod pkg;
mod prelude;
