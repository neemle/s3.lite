//! s3lite-idp (rank R4): the identity providers and policy plugins of the server configuration. It depends on
//! `s3lite-kernel`, `s3lite-s3client` (the `set::StringSet` of the
//! public API), `s3lite-config` (KV/KVS model), `s3lite-auth` (credentials, JWT), `s3lite-ldap` (LDAP client),
//! `s3lite-policy` (policy `Args`) and `s3lite-admin-types` (admin DTOs). It does not know the HTTP
//! crate, the crypto crate, the event system or any application code.
//!
//! # Public contract
//!
//! The tree mirrors the monolith (`internal::config::{identity, policy}`), so the application crate `s3lite-services` keeps the old paths
//! alive with `pub use s3lite_idp::internal::config::{identity, policy};`. Item names keep the spelling of the ported
//! Go packages. Every `LookupConfig` / `Lookup` merges the stored KVS with the environment (environment first).
//!
//! ## `identity::openid` (OpenID Connect)
//! * **Lookup**: [`LookupConfig`](internal::config::identity::openid::LookupConfig) builds a `Config` from the
//!   `identity_openid` KVS: one provider per enabled target (explicit `enable`, else any of client id, secret or
//!   config URL set), unique client ids, discovery document fetched from `config_url`, `scopes` replacing the
//!   document's scopes, the JWKS fetched from its `jwks_uri` into `pubKeys`. A provider with `role_policy` gets the
//!   role ARN `arn:minio:iam:<region>::role/<base64url(sha1(client_id))>`, a provider without it registers under
//!   `DummyRoleARN` (at most one allowed, `claim_name` default `policy`). A `vendor=keycloak` provider is created
//!   from `keycloak_admin_url` / `keycloak_realm`.
//! * **Validate**: `Config::Validate` verifies an ID token (ES256/384/512, RS256/384/512 and the SHA3 variants; the key
//!   is selected by the `kid` header); an unknown kid or a failed verification triggers one JWKS refresh and a second
//!   attempt; `aud` must contain the client id, else `azp` must; `exp` is replaced by `now + dsecs` when a duration
//!   (900 s to 365 d) was requested; with `claim_userinfo=on` the user-info endpoint is queried (POST, bearer token)
//!   and its claims are added without overwriting token claims.
//! * **Queries**: `GetConfigList`, `GetConfigInfo`, `GetSettings` (hashed client secrets), `GetRoleInfo`,
//!   `GetIAMPolicyClaimName`, `GetUserIDClaim`, `GetUserReadableClaim`, `ProviderEnabled`, `LookupUser`,
//!   `GetDefaultExpiration` (`S3LITE_STS_DURATION` wins over the requested seconds).
//! * **Keys**: `JWKS::DecodePublicKey` (RSA, EC P-224/256/384/521, Ed25519 as `OKP` + `alg: EdDSA`), `crypto_PublicKey`
//!   (`to_jwt_key` feeds the `jwt_v4` verifiers). `ecdsa_sha3_contrib::init` / `rsa_sha3_contrib::init` register
//!   the SHA3 signing methods (called by the root at start-up).
//! * **Keycloak** (`provider::KeycloakProvider`, the only vendor): client-credentials login at the token endpoint, user
//!   lookup at `<admin>/realms/<realm>/users/<id>` (the user id cannot leave that directory); 404 yields a disabled
//!   user, 401 yields `ErrAccessTokenExpired`, which `Config::LookupUser` answers with one new login and a retry.
//!
//! ## `identity::ldap`
//! `Lookup` builds the LDAP configuration (server, TLS settings with the legacy-compatible cipher list, bind, user and
//! group search settings, STS trusted proxies) and validates it against the directory. `Config::Bind`
//! (lookup bind, user search, user bind, group search) marks credential failures with `IsAuthError`; DN helpers
//! (`GetValidatedDNForUsername`, `GetValidatedDNWithGroups`, `GetValidatedGroupDN`, `IsLDAPUserDN`,
//! `IsLDAPGroupDN`, `QuickNormalizeDN`, `DecodeDN`), `GetNonEligibleUserDistNames`, `LookupGroupMemberships`,
//! `GetExpiryDuration` (900 s to 365 d, default 1 h), `GetConfigList` / `GetConfigInfo`, the v33 `LegacyConfig`
//! migration.
//!
//! ## `identity::plugin` (AuthN) and `identity::tls`
//! `LookupConfig(kvs, transport, closeRespFn, region)` validates the plugin endpoint with an empty POST and derives the
//! role ARN `idmp-<role_id | base64url(sha1(url))>`. `AuthNPlugin::Authenticate` POSTs to the endpoint with the `token`
//! query parameter and the `Authorization` header: 200 gives user, validity (900 s to 365 d) and claims, 403 the
//! failure reason, anything else an error. `Metrics` reports the last whole minute plus reachability; the periodic
//! health check (HEAD every 60 s) ends with the shutdown token. `tls::Lookup` reads the STS TLS switches (disabled
//! unless `S3LITE_IDENTITY_TLS_ENABLE` is set).
//!
//! ## `policy::{plugin, opa}`
//! `plugin::LookupConfig(config, closeRespFn)` (the AuthZ plugin, `enable_http2`) and `opa::LookupConfig(kvs, transport,
//! closeRespFn)` validate the endpoint with one POST of an empty body; `AuthZPlugin::IsAllowed` POSTs
//! `{"input": <policy args>}` and reads a boolean `result` or a nested `{"result": {"allow": bool}}`. The plugin treats
//! a non-2xx status, a response over 1 MiB, a missing decision and an answer later than one minute as errors. The
//! deprecated `opa` sub-system only supplies the endpoint (its `Args` are copied into the AuthZ plugin by the caller)
//! and reads the legacy `S3LITE_IAM_OPA_*` variables before the current ones; `opa::Args` is also the OPA part of the
//! v33 configuration file.
//!
//! # Cut edges
//! * `identity::ldap` -> crypto: the TLS cipher lists `TLSCiphers*` live in `s3lite_tlskit` (the crypto crate re-exports
//!   them).
//! * `config::policy` -> http: `plugin::LookupConfig` took an `xhttp::ConnSettings` only to overwrite its
//!   `EnableHTTP2` from the configuration; the parameter is gone (the two callers in the root stopped passing it).
//! * The legacy `VerifyKey` entry point of the former `jwtgo` shim (RSA only) is deleted with the shim; the `jwt_v4`
//!   verifiers (`to_jwt_key`) are the only verification path.
//! * Nothing in the server needs the OPA connector itself (`Opa`, `opa::new`, its decision decoding) or a
//!   `login_with_user` of a vendor provider; they are gone.
//!
//! # Global state
//! The `DefaultKVS`/`Help` statics and `DummyRoleARN` (immutable), the SHA3 signing-method registrations and the
//! per-process `publicKeys` map of a `Config` (a `parking_lot::RwLock`, shared between clones). The environment is
//! read through `s3lite_kernel::pkg::env`; tests that set variables hold its `LockSetEnv()`.
//!
//! # Panic behaviour (pinned by `tests/it/panics.rs`)
//! A close hook that panics reaches the caller (nothing shields it, as in Go); every lock is a `parking_lot` lock, so
//! neither the plugin statistics nor the key map is poisoned, and the plugin and `LookupConfig` work on the next call.
//!
//! # Known behaviours kept from the ported code
//! `Validate` accepts the 12 RS/ES/SHA3 algorithms only (an EdDSA token verifies in the `jwt_v4` library but is not a
//! valid ID token); the OPA connector does not look at the HTTP status; Keycloak `LoginWithClientID` stores whatever
//! token the response decodes to (an error document yields an empty token, so the next lookup reports the expired
//! token); an unsupported vendor reports the text `Unsupported vendor keycloak`; the STS TLS settings are off unless the
//! environment enables them.
//!
//! # Bugs found by the tests
//! `PopulatePublicKey` with an unknown role ARN panicked (`unwrap` on the missing provider, Go: nil dereference); it
//! returns an error. `Config::LookupUser` panicked for a role whose provider has no vendor (`unwrap` of the absent
//! vendor provider, Go: call on a nil interface); it now reports an enabled user, as its comment states.
#![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod internal;
pub mod pkg;
mod prelude;
pub(crate) use s3lite_s3client as s3_client;

#[cfg(test)]
mod it_tests;
