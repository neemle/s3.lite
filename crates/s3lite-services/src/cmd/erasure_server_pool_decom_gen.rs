//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/erasure-server-pool-decom_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

impl PoolDecommissionInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 16);
        output = self.encode_fields_1(output)?;
        output = self.encode_fields_2(output)?;
        Ok(output)
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "st");
        output = msgp::append_go_time(output, self.start_time.clone());
        output = msgp::append_string(output, "ss");
        output = msgp::append_int64(output, self.start_size as i64);
        output = msgp::append_string(output, "ts");
        output = msgp::append_int64(output, self.total_size as i64);
        output = msgp::append_string(output, "cs");
        output = msgp::append_int64(output, self.current_size as i64);
        output = msgp::append_string(output, "cmp");
        output = msgp::append_bool(output, self.complete);
        output = msgp::append_string(output, "fl");
        output = msgp::append_bool(output, self.failed);
        output = msgp::append_string(output, "cnl");
        output = msgp::append_bool(output, self.canceled);
        output = msgp::append_string(output, "bkts");
        output = msgp::append_array_of(output, self.queued_buckets.iter(), |output, item| Ok(msgp::append_string(output, item)))?;
        output = msgp::append_string(output, "dbkts");
        output = msgp::append_array_of(output, self.decommissioned_buckets.iter(), |output, item| Ok(msgp::append_string(output, item)))?;
        output = msgp::append_string(output, "bkt");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "pfx");
        output = msgp::append_string(output, &self.prefix);
        Ok(output)
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Result<Vec<u8>> {
        output = msgp::append_string(output, "obj");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "id");
        output = msgp::append_int64(output, self.items_decommissioned as i64);
        output = msgp::append_string(output, "idf");
        output = msgp::append_int64(output, self.items_decommission_failed as i64);
        output = msgp::append_string(output, "bd");
        output = msgp::append_int64(output, self.bytes_done as i64);
        output = msgp::append_string(output, "bf");
        output = msgp::append_int64(output, self.bytes_failed as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_DECOMMISSION_INFO_FIELDS)
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_go_time_bytes), &["StartTime"])
    }

    fn decode_field_start_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_size, msgp::read_int64_bytes), &["StartSize"])
    }

    fn decode_field_total_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total_size, msgp::read_int64_bytes), &["TotalSize"])
    }

    fn decode_field_current_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.current_size, msgp::read_int64_bytes), &["CurrentSize"])
    }

    fn decode_field_complete<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.complete, msgp::read_bool_bytes), &["Complete"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed, msgp::read_bool_bytes), &["Failed"])
    }

    fn decode_field_canceled<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.canceled, msgp::read_bool_bytes), &["Canceled"])
    }

    fn decode_field_queued_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.queued_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["QueuedBuckets"])
    }

    fn decode_field_decommissioned_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.decommissioned_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["DecommissionedBuckets"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_prefix<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.prefix, msgp::read_string_bytes), &["Prefix"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_items_decommissioned<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommissioned, msgp::read_int64_bytes), &["ItemsDecommissioned"])
    }

    fn decode_field_items_decommission_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.items_decommission_failed, msgp::read_int64_bytes), &["ItemsDecommissionFailed"])
    }

    fn decode_field_bytes_done<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_done, msgp::read_int64_bytes), &["BytesDone"])
    }

    fn decode_field_bytes_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes_failed, msgp::read_int64_bytes), &["BytesFailed"])
    }
}

const POOL_DECOMMISSION_INFO_FIELDS: &[msgp::FieldDecoder<PoolDecommissionInfo>] = &[
    msgp::FieldDecoder { name: "st", bit: 0, decode: PoolDecommissionInfo::decode_field_start_time },
    msgp::FieldDecoder { name: "ss", bit: 0, decode: PoolDecommissionInfo::decode_field_start_size },
    msgp::FieldDecoder { name: "ts", bit: 0, decode: PoolDecommissionInfo::decode_field_total_size },
    msgp::FieldDecoder { name: "cs", bit: 0, decode: PoolDecommissionInfo::decode_field_current_size },
    msgp::FieldDecoder { name: "cmp", bit: 0, decode: PoolDecommissionInfo::decode_field_complete },
    msgp::FieldDecoder { name: "fl", bit: 0, decode: PoolDecommissionInfo::decode_field_failed },
    msgp::FieldDecoder { name: "cnl", bit: 0, decode: PoolDecommissionInfo::decode_field_canceled },
    msgp::FieldDecoder { name: "bkts", bit: 0, decode: PoolDecommissionInfo::decode_field_queued_buckets },
    msgp::FieldDecoder { name: "dbkts", bit: 0, decode: PoolDecommissionInfo::decode_field_decommissioned_buckets },
    msgp::FieldDecoder { name: "bkt", bit: 0, decode: PoolDecommissionInfo::decode_field_bucket },
    msgp::FieldDecoder { name: "pfx", bit: 0, decode: PoolDecommissionInfo::decode_field_prefix },
    msgp::FieldDecoder { name: "obj", bit: 0, decode: PoolDecommissionInfo::decode_field_object },
    msgp::FieldDecoder { name: "id", bit: 0, decode: PoolDecommissionInfo::decode_field_items_decommissioned },
    msgp::FieldDecoder { name: "idf", bit: 0, decode: PoolDecommissionInfo::decode_field_items_decommission_failed },
    msgp::FieldDecoder { name: "bd", bit: 0, decode: PoolDecommissionInfo::decode_field_bytes_done },
    msgp::FieldDecoder { name: "bf", bit: 0, decode: PoolDecommissionInfo::decode_field_bytes_failed },
];

impl PoolStatus {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_int(output, self.id as i64);
        output = msgp::append_string(output, "cl");
        output = msgp::append_string(output, &self.cmd_line);
        output = msgp::append_string(output, "lu");
        output = msgp::append_go_time(output, self.last_update.clone());
        output = msgp::append_string(output, "dec");
        output = msgp::append_option_of(output, self.decommission.as_ref(), |output, value| value.marshal_msg(output))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_STATUS_FIELDS)
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_int_bytes), &["ID"])
    }

    fn decode_field_cmd_line<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cmd_line, msgp::read_string_bytes), &["CmdLine"])
    }

    fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_go_time_bytes), &["LastUpdate"])
    }

    fn decode_field_decommission<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.decommission, |bytes, slot| slot.unmarshal_msg(bytes)), &["Decommission"])
    }
}

const POOL_STATUS_FIELDS: &[msgp::FieldDecoder<PoolStatus>] = &[
    msgp::FieldDecoder { name: "id", bit: 0, decode: PoolStatus::decode_field_id },
    msgp::FieldDecoder { name: "cl", bit: 0, decode: PoolStatus::decode_field_cmd_line },
    msgp::FieldDecoder { name: "lu", bit: 0, decode: PoolStatus::decode_field_last_update },
    msgp::FieldDecoder { name: "dec", bit: 0, decode: PoolStatus::decode_field_decommission },
];

impl PoolMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 2);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "pls");
        output = msgp::append_array_of(output, self.pools.iter(), |output, item| item.marshal_msg(output))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_META_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_pools<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.pools, |bytes, slot| slot.unmarshal_msg(bytes)), &["Pools"])
    }
}

const POOL_META_FIELDS: &[msgp::FieldDecoder<PoolMeta>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: PoolMeta::decode_field_version },
    msgp::FieldDecoder { name: "pls", bit: 0, decode: PoolMeta::decode_field_pools },
];

impl PoolSpaceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "Free");
        output = msgp::append_int64(output, self.free as i64);
        output = msgp::append_string(output, "Total");
        output = msgp::append_int64(output, self.total as i64);
        output = msgp::append_string(output, "Used");
        output = msgp::append_int64(output, self.used as i64);
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_SPACE_INFO_FIELDS)
    }

    fn decode_field_free<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.free, msgp::read_int64_bytes), &["Free"])
    }

    fn decode_field_total<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.total, msgp::read_int64_bytes), &["Total"])
    }

    fn decode_field_used<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.used, msgp::read_int64_bytes), &["Used"])
    }
}

const POOL_SPACE_INFO_FIELDS: &[msgp::FieldDecoder<PoolSpaceInfo>] = &[
    msgp::FieldDecoder { name: "Free", bit: 0, decode: PoolSpaceInfo::decode_field_free },
    msgp::FieldDecoder { name: "Total", bit: 0, decode: PoolSpaceInfo::decode_field_total },
    msgp::FieldDecoder { name: "Used", bit: 0, decode: PoolSpaceInfo::decode_field_used },
];
