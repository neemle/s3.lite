//! AuthCtx: what authentication and authorization read (AppState design, lane 2).
//!
//! It borrows the contexts every check needs: the IAM state (IAM system, active credentials, auth plugins), the
//! reloadable configuration (site region, API config, KMS), the bucket systems (bucket policy) and what the IAM system
//! reports to (peer notification, site replication). Functions below the handlers take an `AuthCtx` instead of
//! reading the process state.
#![warn(unused_must_use)]





use super::super::*;