//! s3lite-policy (rank R2): the IAM and bucket policy engine, a port of the Go `policy` package (v3.16.1). It
//! depends on `s3lite-kernel` only (string sets and wildcard matching); `cargo test -p s3lite-policy` builds
//! nothing above R1.
//!
//! # Public contract
//!
//! Downstream crates import exactly the items below from `domain::policy`. The tree mirrors the layout the code
//! had in the monolith, so the application crate `s3lite-services` keeps the old path alive with one line
//! (`pub use s3lite_policy::domain::policy;`). Item names keep the spelling of the Go package (`IsAllowed`,
//! `ParseConfig`, `NewActionSet`, ...); fallible functions return `anyhow::Result` whose error downcasts to
//! [`Error`](domain::policy::Error) (`Errorf`), and the error texts follow Go.
//!
//! * **Policies**: [`Policy`](domain::policy::Policy) (`Decide` -> `Decision`, `IsAllowed`, `IsAllowedActions`,
//!   `Merge`, `MarshalJSON` / `UnmarshalJSON`, `Validate` / `ValidateStrict`), `MergePolicies`,
//!   `IsAllowedSerial` / `IsAllowedPar`, `ParseConfig` / `ParseConfigStrict` (read, decode and validate a document),
//!   `DefaultPolicies` (the canned policies), [`Args`](domain::policy::Args) (the request: account, groups, action,
//!   bucket, object, condition values, claims, owner flag) with `GetValuesFromClaims` / `GetPoliciesFromClaims`
//!   over the [`ClaimsLookup`](domain::policy::ClaimsLookup) trait.
//! * **Statements**: `Statement` and the constructors `NewStatement`, `NewStatementWithNotResource`,
//!   `NewStatementWithNotAction`; `SetLegacyBucketResourceMatch` is the one process-wide switch (also read once from
//!   the environment variable named in its docs): with it off, an object-only grant such as `bucket/*` no longer
//!   authorises sensitive bucket-level writes.
//! * **Bucket policies**: `BucketPolicy`, `BPStatement`, `BucketPolicyArgs`, `Principal` / `NewPrincipal`,
//!   `ParseBucketPolicyConfig`.
//! * **Names and sets**: `Action`, `AdminAction`, `KMSAction`, `STSAction`, `TableAction`, `VectorsAction`
//!   (`Copy` newtypes over `&'static str`; parsed strings are interned), the generated constants
//!   (`GetObjectAction`, `HealAdminAction`, ...), the `Supported*Actions` lists, `ActionSet` / `NewActionSet`,
//!   `Resource` / `ResourceSet` (`ParseResource`, `NewResource`, `NewResourceSet`, `${aws:username}` style
//!   variables), `ID`, `Effect` (`Allow`, `Deny`), `IAMActionConditionKeyMap`.
//! * **`condition`**: keys (`Key`, `KeyName`, `KeySet`, the key name constants), operator names, `Value` /
//!   `ValueSet`, `Function` / `Functions` with one constructor per operator (`NewStringEqualsFunc`,
//!   `newIPAddressFunc`, ...), request value lookup and the JSON forms of all of them.
//! * **`gojson`** (re-exported): the Go `encoding/json` emulation the codecs sit on (`unmarshal_node`, `valid`,
//!   `go_quote`, `marshal_string`, `Dec`, ...). It is public because `condition` and the policy types share it; no
//!   other crate should need it.
//!
//! # Behaviour that callers rely on
//! * Evaluation is deny-first: any matching `Deny` statement wins, then the owner flag, then a matching `Allow`;
//!   no match is `NoDecision` and the caller decides.
//! * JSON decoding follows Go: case-insensitive field names, lenient string lists, first error wins; the strict
//!   parsers (`ParseConfigStrict`, `ParseBucketPolicyConfig`) also reject unknown fields and trailing tokens.
//! * Hostile input never panics: an empty request value list leaves a policy variable unexpanded (Go panics),
//!   malformed date values are parse errors, and the JSON scanner stops at 1000 levels of nesting (Go: 10000; the
//!   decoded tree is walked recursively and must fit a 2 MiB worker stack). tests/it/panics.rs holds these cases.
//!
//! # Global state
//! Only two process-wide items exist: the string interner behind `Action::from(&str)` (leaks each distinct string
//! once) and the legacy bucket-resource switch above.
//!
//! # Generated code
//! `tables.rs`, `constants_gen.rs` and `condition/keynames_gen.rs` are generated from the Go constants by
//! `scripts/go_policy/gen_rust_tables.py`; the differential test `tests/it/go_diff.rs` replays
//! `tests/fixtures/go_policy` (cases and Go results) against them.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
#![warn(unused_must_use)]

pub mod domain;
mod prelude;
#[cfg(test)]
mod tests;
