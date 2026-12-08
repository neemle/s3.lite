//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
#[cfg(test)]
use super::*;
#[cfg(test)]
use crate::prelude::*;

// MANUAL(msgp_gen): SRStats: integer int64 with Rust type Arc<AtomicI64>

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====

#[cfg(test)]
mod tests;
