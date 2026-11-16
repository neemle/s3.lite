//! s3lite-auth (rank R2): credentials and JSON Web Tokens, the authentication vocabulary of the server.
//! The crate depends only on the R0/R1 crates `s3lite-gostd` and `s3lite-kernel` (plus RustCrypto
//! utilities); it knows nothing about IAM stores, HTTP, policies or configuration.
//!
//! # Public contract
//!
//! Downstream crates may import exactly the three modules below. The application crate `s3lite-services` keeps the old paths alive
//! with a one-line re-export (`pub use s3lite_auth as auth;` in its `domain`, which `internal::{auth, jwt,
//! jwt_v4}` re-export again). Names keep the spelling of the ported Go packages; fallible functions return
//! `anyhow::Result`. Signature V2/V4 request verification and the HTTP-facing JWT glue still live in the
//! root crate (`cmd`), they build on the items listed here.
//!
//! ## [`auth`] (Go `internal/auth`)
//! * [`auth::Credentials`]: access key, secret key, session token, expiry, status, parent user, groups, claims.
//!   JSON wire names are frozen (`accessKey`, `secretKey`, `sessionToken`, `expiration`, `status`,
//!   `parentUser`, `groups`, `claims`, `name`, `description`, `comment`; empty values are omitted).
//!   Methods: `IsValid`, `IsExpired`, `IsTemp`, `IsServiceAccount`, `IsImpliedPolicy`, `Equal`
//!   (constant-time secret comparison), `String`/`Display`.
//! * Constructors: `CreateCredentials`, `GetNewCredentials`, `GetNewCredentialsWithMetadata`,
//!   `CreateNewCredentialsWithMetadata` (with a session token when a token secret is given),
//!   `AnonymousCredentials`, `DefaultCredentials`, `GenerateCredentials`, `GenerateAccessKey`,
//!   `GenerateSecretKey` (accept any `io::Read` as the random source).
//! * Validation: `IsAccessKeyValid`, `IsSecretKeyValid`, `ContainsReservedChars`, the length constants
//!   and the sentinel errors `ErrInvalidAccessKeyLength`, ... , `ErrInvalidDuration`.
//! * Session tokens: `JWTSignWithAccessKey` (HS512, claim keys sorted like Go's `json.Marshal` of a map,
//!   byte-identical to the Go server), `ExtractClaims` (verify + decode), `ExpToInt64` (expiry coercion).
//!
//! ## [`jwt`] (Go `internal/jwt`)
//! The fast HS256/HS384/HS512 verifier used for session tokens and STS tokens: `ParseWithClaims`
//! (`MapClaims` plus a key callback), `ParseWithStandardClaims`, the unverified parsers, `MapClaims` /
//! `StandardClaims` with their setters and `Valid`, the HMAC building blocks (`SigningMethodHMAC`,
//! `HashBorrower`, `hmac_New`, `hmac_Equal`) and the small `jwtgo` / `jsonparser` stand-ins. The verifier
//! only accepts HMAC methods; every failure is a [`jwt::jwtgo::ValidationError`] (or the signature error)
//! inside the `anyhow::Error`.
//!
//! ## [`jwt_v4`] (stand-in for `golang-jwt/jwt/v4`)
//! The general purpose JWT library used for OpenID Connect and plugin tokens: `Parser` /
//! `Parse` / `ParseWithClaims` / `ParseUnverified`, `Token` (`SignedString`, `SigningString`), the claims
//! types (`MapClaims`, `RegisteredClaims`, `StandardClaims`, trait `Claims`), the signing methods HS*, RS*,
//! ES* (P-256/P-384/P-521), `EdDSA` and the registry (`RegisterSigningMethod`, `GetSigningMethod`,
//! `GetAlgorithms`) through which downstream crates add their own methods (the SHA3 variants are
//! registered by the OpenID configuration). Keys travel as `&dyn Any`: HMAC takes `Vec<u8>`, `String`,
//! `Box<[u8]>` or `&'static [u8]`; RSA takes `rsa::RsaPublicKey`/`RsaPrivateKey`; ECDSA takes
//! [`jwt_v4::EcdsaPublicKey`]/[`jwt_v4::EcdsaPrivateKey`]; EdDSA takes `ed25519_dalek` keys;
//! [`jwt_v4::PublicKey`] wraps any public key. `IntoKey` converts the common spellings for signing.
//!
//! # Behaviour worth knowing
//! * Time is read from `Timestamp::now()`; there is no clock injection and no clock-skew allowance.
//! * `jwt::ParseWithClaims` and `ParseWithStandardClaims` borrow 64 KiB scratch buffers from a process
//!   wide pool; tokens longer than that are truncated before parsing and then fail to verify.
//! * Panics: nothing in the crate spawns tasks or catches panics. A panicking key callback or claims
//!   decoder unwinds through the parser to the caller and leaves the process wide state (signing method
//!   registry, buffer pool) usable; the buffers of the interrupted call are not returned to the pool.
//!
//! # Global state
//! The signing method registry of `jwt_v4` (`RegisterSigningMethod`), the HMAC signer table and the buffer
//! pool of `jwt` (initialised lazily, never torn down). Nothing else.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub(crate) use s3lite_gostd::vendor;
pub(crate) use s3lite_kernel::domain;
mod prelude;

pub mod auth;
pub mod jwt;
pub mod jwt_v4;
