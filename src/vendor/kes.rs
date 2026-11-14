//! vendor shim `kes` (owner: G4) -- stand-in for github.com/minio/kms-go/kes (sentinel errors only;
//! the client lives in `crate::kms_go::kes`).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::vendor::errors::SentinelErr;

// Sentinel errors returned by the KES server.
pub static ErrSealed: SentinelErr = SentinelErr::new("system is sealed");
pub static ErrUnsealed: SentinelErr = SentinelErr::new("system is unsealed");
pub static ErrNotAllowed: SentinelErr = SentinelErr::new("prohibited by policy");
pub static ErrKeyNotFound: SentinelErr = SentinelErr::new("key does not exist");
pub static ErrKeyExists: SentinelErr = SentinelErr::new("key already exists");
pub static ErrPolicyNotFound: SentinelErr = SentinelErr::new("policy does not exist");
pub static ErrIdentityNotFound: SentinelErr = SentinelErr::new("identity does not exist");
pub static ErrDecrypt: SentinelErr = SentinelErr::new("decryption failed: ciphertext is not authentic");
pub static ErrUnauthorized: SentinelErr = SentinelErr::new("unauthorized");
