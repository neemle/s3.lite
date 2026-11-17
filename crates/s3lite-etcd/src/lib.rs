//! s3lite-etcd (rank R4): everything the server does with etcd. It depends on `s3lite-gostd` (the etcd v3 gateway
//! client `vendor::etcd`, contexts, errors, JWT), `s3lite-kernel`, `s3lite-config` (the KV/KVS model of the `etcd`
//! sub-system and the TLS material loader), `s3lite-http` (the TLS client configuration) and `s3lite-logger` (the
//! `etcd` log subsystem). It has no knowledge of IAM, buckets, the object layer or any other application context.
//!
//! # Public contract
//!
//! The tree mirrors the monolith, so the application crate `s3lite-services` keeps every old path alive with one-line re-exports
//! (`pub use s3lite_etcd::pkg::etcd;`, `pub use s3lite_etcd::internal::config::{dns, etcd};`,
//! `pub use s3lite_etcd::cmd::*;`). Item names keep the spelling of the ported Go packages; fallible functions return
//! `anyhow::Result`; error texts are not a wire contract, the stored keys and values are.
//!
//! ## `pkg::etcd::clientv3`
//! The `clientv3` surface the server uses, over the gateway client of gostd (etcd v3 gRPC gateway, HTTP/1.1 + JSON on
//! the client port, no gRPC stack). `New(Config)` fails like `clientv3.New` with a dial timeout when no endpoint
//! answers ("context deadline exceeded"). `Get` / `Put` / `Delete` take the options `WithPrefix`, `WithLimit`,
//! `WithKeysOnly`, `WithLease`, ...; `Grant` / `Revoke` / `KeepAliveOnce` / `KeepAlive` manage leases; `Watch` streams
//! events. Several endpoints fail over in order; `Username` / `Password` authenticate once and the token is re-issued
//! when the server calls it invalid. Every call goes through the **namespaced** view of the client: the key prefix
//! installed with `namespace::New{KV,Lease,Watcher}` is added to every key sent and removed from every key returned.
//! `Client::into_vendor()` hands the same namespaced view to the code that stores the client process-wide.
//!
//! ## `internal::config::etcd` (the `etcd` configuration sub-system)
//! Keys `endpoints`, `path_prefix`, `coredns_path` (default `/skydns`), `client_cert`, `client_cert_key`; environment
//! `S3LITE_ETCD_ENDPOINTS`, `S3LITE_ETCD_PATH_PREFIX`, `S3LITE_ETCD_COREDNS_PATH`, `S3LITE_ETCD_CLIENT_CERT`,
//! `S3LITE_ETCD_CLIENT_CERT_KEY` (environment beats stored values). `DefaultKVS`, `Help`, `Enabled(kvs)`,
//! `LookupConfig(kvs, root_cas)` (unknown keys are an error; no endpoints means disabled; https endpoints get a TLS
//! configuration that speaks HTTP/1.1 with the server's backward-compatible cipher list, a client certificate is
//! installed only when both the certificate and its key are set), `parseEndpoints`, `New(Config)` (no client when
//! disabled; otherwise a client whose KV, lease and watch handles carry `path_prefix`).
//!
//! ## `internal::config::dns` (the bucket DNS store)
//! The `Store` trait (`Put`, `Get`, `Delete`, `List`, `DeleteRecord`, `Close`, `String`) and its two implementations:
//! * `NewCoreDNS(config, options)`: records in etcd in the CoreDNS/SkyDNS layout. A bucket `b` of domain
//!   `example.com` with address `10.0.0.1` is the key `<coredns_path>/com/example/b/10.0.0.1` (labels reversed, the
//!   path cleaned as `path.Join` does) holding the JSON record `{"host","port"(number),"ttl","creationDate"}`; the
//!   other fields of `SrvRecord` are omitted when empty. `Put` removes the bucket's old records first and rolls back
//!   the record it was writing when the write fails. Ports are stripped from the domain addresses. Options:
//!   `DomainNames`, `DomainIPs`, `DomainPort`, `CoreDNSPath`. Entries directly below the domain (the server's own
//!   address) are not buckets and are skipped by `List`.
//! * `NewOperatorDNS(endpoint, options)`: the Kubernetes operator webhook. `Put` / `Delete` POST to the endpoint with
//!   the query parameters `bucket` and `delete` added (keys sorted); the answer 409 is `ErrBucketConflict`, a text
//!   containing "invalid bucket name" is `ErrInvalidBucketName`, anything else but 200 is `Error`. `Authentication`
//!   adds an HS512 bearer token (issuer = user name, subject = `S3LITE_DNS_WEBHOOK_ENDPOINT`, signed with the password);
//!   `RootCAs` sets the trust anchors. `Get` / `List` / `DeleteRecord` are not implemented by design.
//! * `msgPath` / `msgUnPath` / `dnsJoin`: the key layout helpers.
//!
//! ## `cmd` (the etcd stem of the `cmd` package)
//! `saveKeyEtcd` (with an optional `options { ttl }`: a lease is granted and the key bound to it),
//! `saveKeyEtcdWithTTL`, `readKeyEtcd` (a missing key, or an answer for another key, is `ConfigError::NotFound`),
//! `deleteKeyEtcd`, `etcdErrToErr` ("etcd is unreachable ..." for a deadline, "unexpected error ..." otherwise),
//! `errEtcdUnreachable`. Four items of other `cmd` stems live here to cut the back edge, and `cmd` re-exports
//! them: `defaultContextTimeout` (30 s), `etcdLogIf` / `etcdLogOnceIf` (the `etcd` log subsystem),
//! `ConfigError::NotFound`, `options`.
//!
//! ## Known quirks kept for Go parity (pinned by tests)
//! * `parseEndpoints` rejects `http` after `https` but accepts `https` after `http`.
//! * The operator token's `exp` is `15 * time.Minute` in nanoseconds used as a unix time, i.e. it never expires.
//! * A certificate or key alone (without its partner) is ignored.
//! * Panics: the crate has none of its own; a panicking user callback (a DNS or operator option) propagates to the
//!   caller and leaves no global state behind (there is none: the crate keeps no process-wide state).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod cmd;
pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
