//! s3lite-http (rank R3): the HTTP plumbing of the server. It depends on `s3lite-gostd`, `s3lite-kernel` and
//! `s3lite-config` (for `LoadX509KeyPair` / `TlsCertificate` and the trusted-proxy list) and on utility crates; it has
//! no knowledge of the logger, hashing, crypto, events or any application context.
//!
//! # Public contract
//!
//! Downstream crates import exactly the modules below. The tree mirrors the monolith (`internal::{http, rest,
//! mcontext, handlers, deadlineconn}`, `pkg::certs`), so the application crate `s3lite-services` keeps the old paths alive with one-line
//! re-exports (`pub use s3lite_http::internal::http;`, ..., `pub use s3lite_http::pkg::certs;`). Item names keep the
//! spelling of the ported packages; fallible functions return `anyhow::Result`. Error texts are not a wire
//! contract; header names, status codes, the `Retry-After`/`Connection` answers of a draining server and the
//! environment variable names are.
//!
//! ## `internal::http`
//! * Server: [`NewServer`](internal::http::NewServer)`(addrs)` builds a [`Server`](internal::http::Server) that
//!   listens on several addresses; configure with `UseFallback` (a tower service, e.g. an `axum::Router`, that answers
//!   what no surface and no front service claims), `UseSurfaces`, `UseTLSConfig`, `UseIdleTimeout`, `UseReadTimeout`,
//!   `UseReadHeaderTimeout`, `UseWriteTimeout`, `UseBaseContext`, `UseCustomLogger`, `UseTCPOptions`. `Init(ctx,
//!   listen_err_callback)` binds the addresses (a bad address is reported through the callback, `Init` fails only
//!   when none could be bound) and returns the `serve` future; `GetRequestCount()` is the number of requests in
//!   flight; `Shutdown()` closes the listening sockets (new connections are refused) and makes every later request on
//!   existing connections answer `503` with `Connection: close` and `Retry-After: 60`; a second `Shutdown`, or one
//!   before `Init`, returns "http: Server closed". HTTP/1 and (over TLS with ALPN) HTTP/2 are served; a fallback
//!   service that panics is answered with 500 (or the connection is cut when the reply already started) and the
//!   server keeps serving. A request that switches protocols takes its connection over through
//!   `ConnMeta::take_upgrade` (`UpgradedConn`). `ConnState` callbacks see `New -> Active -> Idle -> Closed`. `SetSrvVersion` / `SetDeploymentID` fill
//!   the process-wide `GlobalSrvVersion` / `GlobalDeploymentID` that the root reads for response headers and logs.
//! * Listeners and dialing: `newHTTPListener`, `httpListener` (`AcceptConn`, `Close`, `Addr`, `Addrs`), `TCPOptions`
//!   (user timeout, buffer sizes, no-delay, VRF interface, idle timeout), `IdleConn` (strict idle limit while waiting
//!   for a request, rolling limits while serving), `CheckPortAvailability`, `net_Dialer`, `DialContextWithLookupHost`
//!   (custom name lookup, IPs tried in order), `NewInternodeDialContext`.
//! * Client side: `ConnSettings` builds the transports of the node (`getDefaultTransport`,
//!   `NewInternodeHTTPTransport`, `NewCustomHTTPProxyTransport`, `NewHTTPTransportWithTimeout`,
//!   `NewHTTPTransportWithClientCerts`, `NewRemoteTargetHTTPTransport`); `RoundTripper` (with `HttpRequest`,
//!   `HttpResponse`, `reqBody`, `DefaultTransport`) is defined in `s3lite-kernel` and re-exported here; `Transport`
//!   implements it (buffered with gzip decoding, `RoundTripStream` for a streamed request, `RoundTripStreaming` for
//!   both bodies streamed); `WithUserAgent`; the adapter `restAdapter` (for `rest::NewClient`). `NewClientConfig`,
//!   `RootsClientConfig` and `serverTls` map `crypto/tls` configurations onto rustls; `goErrType` and
//!   `goTlsConnectError` give TLS failures the text of Go's `crypto/tls`.
//! * Observation: `RequestRecorder` (sizes, optional body) and `ResponseStats` (status, sizes, time to first byte,
//!   optional body; a response writer reports into it through `note_header` / `note_write`), shared with the trace
//!   context.
//! * Names: the S3 and internode header / parameter constants (`ContentMD5`, `AmzRequestID`, `SrvDeploymentID`, ...).
//!   `ContentMD5` stays here on purpose: `s3lite-hash` and the S3 handlers read it from this module.
//!
//! ## `internal::rest`
//! The internode REST client: `NewClient(url, round_tripper, auth)`, `Call` / `CallWithHTTPMethod`, `Close`,
//! `IsOnline`, `LastConn`, `LastError`, `MarkOffline`. Requests carry `Authorization: Bearer <auth()>` and
//! `X-Minio-Time`; a non-200 answer is an error carrying (at most `MaxErrResponseSize` bytes of) the body; transport
//! failures are [`NetworkError`](internal::rest::NetworkError). With a `HealthCheckFn` a network failure (or a `412`)
//! takes the client offline and a background task probes with exponential back-off (200 ms .. 30 s) until the check
//! succeeds; offline calls fail fast with the recorded cause. A panicking `HealthCheckFn` counts as a failed probe.
//! `GetRPCStats` reports the process-wide error and dial counters. `impl RoundTripper for reqwest::Client` lives here
//! (orphan rule: the trait is this crate's).
//!
//! ## `internal::handlers`
//! Source-address trust and reverse proxying: `ConfigureSourceIPTrust()` reads `S3LITE_API_TRUSTED_PROXIES` (unset:
//! forwarded headers from any peer are believed; `none`/`off`: from nobody; a list of addresses and CIDR blocks: only
//! from listed peers and loopback, read right to left; a malformed list fails closed with an error). `GetSourceIP`,
//! `GetSourceIPRaw`, `GetSourceIPFromHeaders`, `GetSourceScheme`, `TrustsForwardedHeaders` (all take a `SourceReq`:
//! the headers, the peer address, the TLS flag and the host); `Forwarder`
//! (`NewForwarder`, `ServeHTTP`) relays a request upstream with the `X-Real-IP` / `X-Forwarded-*` headers rewritten
//! under the same policy. Call `ConfigureSourceIPTrust` after the environment files are loaded and never while serving.
//!
//! ## `internal::mcontext`, `internal::deadlineconn`, `pkg::certs`
//! `TraceCtxt` (per-request trace data shared with the recorders); `DeadlineConn` (a conn wrapper that renews a rolling
//! read/write deadline at most every 250 ms and honours explicit deadlines, `New`, `WithReadDeadline`,
//! `WithWriteDeadline`); `certs::{NewManager, Manager, NewCertificate, Certificate, GetRootCAs, CertPool}`: a
//! certificate manager that serves several key pairs (picked by SNI, else by local address, else the first), reloads
//! them periodically (`UpdateReloadDuration`), on demand (`Reload`) and on a signal (`ReloadOnSignal`), and keeps the
//! old certificate when a reload fails.
//!
//! # Hooks the root must install
//! The logger sits above this crate, so the REST client reports through two process-wide sinks (first installation
//! wins, later calls return `false`; without a sink the text goes to stderr):
//! * [`SetLogOnceHook`](internal::rest::SetLogOnceHook)`(fn(&Context, subsystem, &Error, id))`: install
//!   `logger::LogOnceIf(ctx, subsystem, err, id, &[])`;
//! * [`SetLogEventHook`](internal::rest::SetLogEventHook)`(fn(&Context, subsystem, msg, &[&dyn Display]))`: install
//!   `logger::Event`.
//!
//! The root does this in `bootstrap::init_all`. A sink that panics reaches the reporting caller; the sink slots are
//! never poisoned.
//!
//! # Global state
//! `GlobalSrvVersion`, `GlobalDeploymentID` (set once at start-up), the trust policy of `internal::handlers`
//! (`sourceIPPolicy`, `trustedProxies`; replaced by `ConfigureSourceIPTrust`), the RPC counters behind `GetRPCStats`,
//! the two log sinks, and the flag behind `certs::sighupReloadsCerts`. No other process-wide state.
//!
//! # Panics
//! A handler that panics is isolated per request and per connection (see the server above); panics in callbacks the
//! crate invokes (connection state callbacks, dial lookups, certificate loaders, health checks, log sinks, wrapped
//! conns) either reach the caller or end only the task that ran them; no lock of the crate is ever poisoned
//! (`parking_lot`), so the next call works. `exponentialBackoffWait` panics on a unit above one hour on purpose.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
