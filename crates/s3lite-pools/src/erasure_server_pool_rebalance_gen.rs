//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/erasure-server-pool-rebalance_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use anyhow::Result;
use crate::erasure_server_pool_rebalance::{RebalanceInfo, RebalanceMeta, RebalanceStats, Rstats};
use crate::pool_admin_types::RebalanceMetrics;
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_msgp as msgp;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;

impl RebalanceInfo {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 3);
        output = msgp::append_string(output, "startTs");
        output = msgp::append_go_time(output, self.start_time.clone());
        output = msgp::append_string(output, "stopTs");
        output = msgp::append_go_time(output, self.end_time.clone());
        output = msgp::append_string(output, "status");
        output = self.status.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REBALANCE_INFO_FIELDS)
    }

    fn decode_field_start_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.start_time, msgp::read_go_time_bytes), &["StartTime"])
    }

    fn decode_field_end_time<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.end_time, msgp::read_go_time_bytes), &["EndTime"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.status.unmarshal_msg(bytes), &["Status"])
    }
}

const REBALANCE_INFO_FIELDS: &[msgp::FieldDecoder<RebalanceInfo>] = &[
    msgp::FieldDecoder { name: "startTs", bit: 0, decode: RebalanceInfo::decode_field_start_time },
    msgp::FieldDecoder { name: "stopTs", bit: 0, decode: RebalanceInfo::decode_field_end_time },
    msgp::FieldDecoder { name: "status", bit: 0, decode: RebalanceInfo::decode_field_status },
];

impl RebalanceMeta {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "stopTs");
        output = msgp::append_go_time(output, self.stopped_at.clone());
        output = msgp::append_string(output, "id");
        output = msgp::append_string(output, &self.id);
        output = msgp::append_string(output, "pf");
        output = msgp::append_float64(output, self.percent_free_goal as f64);
        output = msgp::append_string(output, "rss");
        output = msgp::append_array_of(output, self.pool_stats.iter(), |output, item| msgp::append_option_of(output, item.as_ref(), |output, value| value.marshal_msg(output)))?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REBALANCE_META_FIELDS)
    }

    fn decode_field_stopped_at<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.stopped_at, msgp::read_go_time_bytes), &["StoppedAt"])
    }

    fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_string_bytes), &["ID"])
    }

    fn decode_field_percent_free_goal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.percent_free_goal, msgp::read_float64_bytes), &["PercentFreeGoal"])
    }

    fn decode_field_pool_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.pool_stats, |bytes, slot| msgp::read_option_into(bytes, slot, |bytes, slot| slot.unmarshal_msg(bytes))), &["PoolStats"])
    }
}

const REBALANCE_META_FIELDS: &[msgp::FieldDecoder<RebalanceMeta>] = &[
    msgp::FieldDecoder { name: "stopTs", bit: 0, decode: RebalanceMeta::decode_field_stopped_at },
    msgp::FieldDecoder { name: "id", bit: 0, decode: RebalanceMeta::decode_field_id },
    msgp::FieldDecoder { name: "pf", bit: 0, decode: RebalanceMeta::decode_field_percent_free_goal },
    msgp::FieldDecoder { name: "rss", bit: 0, decode: RebalanceMeta::decode_field_pool_stats },
];

impl RebalanceMetrics {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(msgp::append_map_header(bytes, 0))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REBALANCE_METRICS_FIELDS)
    }
}

const REBALANCE_METRICS_FIELDS: &[msgp::FieldDecoder<RebalanceMetrics>] = &[];

impl RebalanceStats {
    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "ifs");
        output = msgp::append_uint64(output, self.init_free_space as u64);
        output = msgp::append_string(output, "ic");
        output = msgp::append_uint64(output, self.init_capacity as u64);
        output = msgp::append_string(output, "bus");
        output = msgp::append_array_with(output, self.buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "rbs");
        output = msgp::append_array_with(output, self.rebalanced_buckets.iter(), |output, item| msgp::append_string(output, item));
        output = msgp::append_string(output, "bu");
        output = msgp::append_string(output, &self.bucket);
        output = msgp::append_string(output, "ob");
        output = msgp::append_string(output, &self.object);
        output = msgp::append_string(output, "no");
        output = msgp::append_uint64(output, self.num_objects as u64);
        output = msgp::append_string(output, "nv");
        output = msgp::append_uint64(output, self.num_versions as u64);
        output = msgp::append_string(output, "bs");
        output = msgp::append_uint64(output, self.bytes as u64);
        output = msgp::append_string(output, "par");
        output = msgp::append_bool(output, self.participating);
        output = msgp::append_string(output, "inf");
        output = self.info.marshal_msg(output)?;
        Ok(output)
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, REBALANCE_STATS_FIELDS)
    }

    fn decode_field_init_free_space<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.init_free_space, msgp::read_uint64_bytes), &["InitFreeSpace"])
    }

    fn decode_field_init_capacity<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.init_capacity, msgp::read_uint64_bytes), &["InitCapacity"])
    }

    fn decode_field_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["Buckets"])
    }

    fn decode_field_rebalanced_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_array_into(bytes, &mut self.rebalanced_buckets, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes)), &["RebalancedBuckets"])
    }

    fn decode_field_bucket<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bucket, msgp::read_string_bytes), &["Bucket"])
    }

    fn decode_field_object<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.object, msgp::read_string_bytes), &["Object"])
    }

    fn decode_field_num_objects<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.num_objects, msgp::read_uint64_bytes), &["NumObjects"])
    }

    fn decode_field_num_versions<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.num_versions, msgp::read_uint64_bytes), &["NumVersions"])
    }

    fn decode_field_bytes<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.bytes, msgp::read_uint64_bytes), &["Bytes"])
    }

    fn decode_field_participating<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.participating, msgp::read_bool_bytes), &["Participating"])
    }

    fn decode_field_info<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.info.unmarshal_msg(bytes), &["Info"])
    }
}

const REBALANCE_STATS_FIELDS: &[msgp::FieldDecoder<RebalanceStats>] = &[
    msgp::FieldDecoder { name: "ifs", bit: 0, decode: RebalanceStats::decode_field_init_free_space },
    msgp::FieldDecoder { name: "ic", bit: 0, decode: RebalanceStats::decode_field_init_capacity },
    msgp::FieldDecoder { name: "bus", bit: 0, decode: RebalanceStats::decode_field_buckets },
    msgp::FieldDecoder { name: "rbs", bit: 0, decode: RebalanceStats::decode_field_rebalanced_buckets },
    msgp::FieldDecoder { name: "bu", bit: 0, decode: RebalanceStats::decode_field_bucket },
    msgp::FieldDecoder { name: "ob", bit: 0, decode: RebalanceStats::decode_field_object },
    msgp::FieldDecoder { name: "no", bit: 0, decode: RebalanceStats::decode_field_num_objects },
    msgp::FieldDecoder { name: "nv", bit: 0, decode: RebalanceStats::decode_field_num_versions },
    msgp::FieldDecoder { name: "bs", bit: 0, decode: RebalanceStats::decode_field_bytes },
    msgp::FieldDecoder { name: "par", bit: 0, decode: RebalanceStats::decode_field_participating },
    msgp::FieldDecoder { name: "inf", bit: 0, decode: RebalanceStats::decode_field_info },
];

pub fn rstats_marshal_msg(value: &Rstats, bytes: Vec<u8>) -> Result<Vec<u8>> {
    let output = bytes;
    msgp::append_array_of(output, value.iter(), |output, item| msgp::append_option_of(output, item.as_ref(), |output, value| value.marshal_msg(output)))
}

pub fn rstats_unmarshal_msg<'a>(value: &mut Rstats, bytes: &'a [u8]) -> Result<&'a [u8]> {
    msgp::wrap(msgp::read_array_into(bytes, value, |bytes, slot| msgp::read_option_into(bytes, slot, |bytes, slot| slot.unmarshal_msg(bytes))), &["rstats"])
}
