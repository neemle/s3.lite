//! PORT OF go-src/cmd/metacache_gen.go: MarshalMsg / UnmarshalMsg for the msgp types of the Go file(s), emitted by
//! scripts/msgp_gen.py. Generated-port code mirrors the Go generator output (long bodies by design).
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;

// MANUAL(msgp_gen): metacache: Rust type name collides with the metacache module (hand port needed)
// MANUAL(msgp_gen): scanStatus: Rust alias: fields are encoded inline
