//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use s3lite_msgp as msgp;
use crate::cmd::{LocalLockMap, LockRequesterInfo};
use anyhow::Result;

pub fn local_lock_map_marshal_msg(value: &LocalLockMap, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    msgp::append_map_of(output, value.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| msgp::append_array_of(output, value.iter(), |output, item| item.marshal_msg(output)))
}

pub fn local_lock_map_unmarshal_msg<'a>(value: &mut LocalLockMap, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_map_into(bytes, value, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_array_into(bytes, slot, |bytes, slot| slot.unmarshal_msg(bytes))), &["localLockMap"])
}

// ===== HAND-PORTED (kept by scripts/msgp_gen.py when it regenerates this file) =====
s3lite_grid::impl_round_tripper_msgp!(LockRequesterInfo);
