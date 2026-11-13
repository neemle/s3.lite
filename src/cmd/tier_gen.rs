//! PORT OF go-src/cmd/tier_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): TierConfigMgr: map with Rust type PLRwLock<HashMap<String, madmin::TierConfig>>
