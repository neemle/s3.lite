//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/local-locker_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]

use s3lite_service_core::cmd::LocalLockMap;
use s3lite_service_core::cmd::LockRequesterInfo;
use s3lite_service_core::cmd::LockStats;
use anyhow::Result;
pub fn local_lock_map_marshal_msg(value: &LocalLockMap, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    msgp::append_map_of(output, value.iter(), |output, key| Ok(msgp::append_string(output, key)), |output, value| msgp::append_array_of(output, value.iter(), |output, item| item.marshal_msg(output)))
}

pub fn local_lock_map_unmarshal_msg<'a>(value: &mut LocalLockMap, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_map_into(bytes, value, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| msgp::read_array_into(bytes, slot, |bytes, slot| slot.unmarshal_msg(bytes))), &["localLockMap"])
}

impl LockRequesterInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 9);
        output = msgp::append_string(output, "Name");
        output = msgp::append_string(output, &self.name);
        output = msgp::append_string(output, "Writer");
        output = msgp::append_bool(output, self.writer);
        output = msgp::append_string(output, "UID");
        output = msgp::append_string(output, &self.uid);
        output = msgp::append_string(output, "Timestamp");
        output = msgp::append_int64(output, self.timestamp as i64);
        output = msgp::append_string(output, "TimeLastRefresh");
        output = msgp::append_int64(output, self.time_last_refresh as i64);
        output = msgp::append_string(output, "Source");
        output = msgp::append_string(output, &self.source);
        output = msgp::append_string(output, "Group");
        output = msgp::append_bool(output, self.group);
        output = msgp::append_string(output, "Owner");
        output = msgp::append_string(output, &self.owner);
        output = msgp::append_string(output, "Quorum");
        output = msgp::append_int(output, self.quorum as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LOCK_REQUESTER_INFO_FIELDS)
    }

    fn decode_field_name<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.name, msgp::read_string_bytes), &["Name"])
    }

    fn decode_field_writer<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.writer, msgp::read_bool_bytes), &["Writer"])
    }

    fn decode_field_uid<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.uid, msgp::read_string_bytes), &["UID"])
    }

    fn decode_field_timestamp<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.timestamp, msgp::read_int64_bytes), &["Timestamp"])
    }

    fn decode_field_time_last_refresh<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.time_last_refresh, msgp::read_int64_bytes), &["TimeLastRefresh"])
    }

    fn decode_field_source<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.source, msgp::read_string_bytes), &["Source"])
    }

    fn decode_field_group<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.group, msgp::read_bool_bytes), &["Group"])
    }

    fn decode_field_owner<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.owner, msgp::read_string_bytes), &["Owner"])
    }

    fn decode_field_quorum<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.quorum, msgp::read_int_bytes), &["Quorum"])
    }
}

const LOCK_REQUESTER_INFO_FIELDS: &[msgp::FieldDecoder<LockRequesterInfo>] = &[
    msgp::FieldDecoder { name: "Name", bit: 0, decode: LockRequesterInfo::decode_field_name },
    msgp::FieldDecoder { name: "Writer", bit: 0, decode: LockRequesterInfo::decode_field_writer },
    msgp::FieldDecoder { name: "UID", bit: 0, decode: LockRequesterInfo::decode_field_uid },
    msgp::FieldDecoder { name: "Timestamp", bit: 0, decode: LockRequesterInfo::decode_field_timestamp },
    msgp::FieldDecoder { name: "TimeLastRefresh", bit: 0, decode: LockRequesterInfo::decode_field_time_last_refresh },
    msgp::FieldDecoder { name: "Source", bit: 0, decode: LockRequesterInfo::decode_field_source },
    msgp::FieldDecoder { name: "Group", bit: 0, decode: LockRequesterInfo::decode_field_group },
    msgp::FieldDecoder { name: "Owner", bit: 0, decode: LockRequesterInfo::decode_field_owner },
    msgp::FieldDecoder { name: "Quorum", bit: 0, decode: LockRequesterInfo::decode_field_quorum },
];

impl LockStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "Total");
        output = msgp::append_int(output, self.total as i64);
        output = msgp::append_string(output, "Writes");
        output = msgp::append_int(output, self.writes as i64);
        output = msgp::append_string(output, "Reads");
        output = msgp::append_int(output, self.reads as i64);
        output = msgp::append_string(output, "LockQueue");
        output = msgp::append_int(output, self.lock_queue as i64);
        output = msgp::append_string(output, "LocksAbandoned");
        output = msgp::append_int(output, self.locks_abandoned as i64);
        output = msgp::append_string(output, "LastCleanup");
        output = msgp::append_option_with(output, self.last_cleanup.as_ref(), |output, value| msgp::append_go_time(output, value.clone()));
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, LOCK_STATS_FIELDS)
    }

    fn decode_field_total<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total, msgp::read_int_bytes), &["Total"])
    }

    fn decode_field_writes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.writes, msgp::read_int_bytes), &["Writes"])
    }

    fn decode_field_reads<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.reads, msgp::read_int_bytes), &["Reads"])
    }

    fn decode_field_lock_queue<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.lock_queue, msgp::read_int_bytes), &["LockQueue"])
    }

    fn decode_field_locks_abandoned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.locks_abandoned, msgp::read_int_bytes), &["LocksAbandoned"])
    }

    fn decode_field_last_cleanup<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.last_cleanup, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_go_time_bytes)), &["LastCleanup"])
    }
}

const LOCK_STATS_FIELDS: &[msgp::FieldDecoder<LockStats>] = &[
    msgp::FieldDecoder { name: "Total", bit: 0, decode: LockStats::decode_field_total },
    msgp::FieldDecoder { name: "Writes", bit: 0, decode: LockStats::decode_field_writes },
    msgp::FieldDecoder { name: "Reads", bit: 0, decode: LockStats::decode_field_reads },
    msgp::FieldDecoder { name: "LockQueue", bit: 0, decode: LockStats::decode_field_lock_queue },
    msgp::FieldDecoder { name: "LocksAbandoned", bit: 0, decode: LockStats::decode_field_locks_abandoned },
    msgp::FieldDecoder { name: "LastCleanup", bit: 0, decode: LockStats::decode_field_last_cleanup },
];
