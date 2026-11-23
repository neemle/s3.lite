//! msgp codecs (MarshalMsg / UnmarshalMsg) of the types of go-src/cmd/bucket-stats_gen.go, emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::bucket_stats::{BucketReplicationStat, BucketReplicationStats};
use crate::prelude::Result;
use crate::reloc::usage_cache::msgp;

impl BucketReplicationStat {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 14);
        output = self.encode_fields_1(output);
        output = self.encode_fields_2(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    fn encode_fields_1(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "FailStats");
        output = self.fail_stats.encode_msg(output);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "Latency");
        output = self.latency.encode_msg(output);
        output = msgp::append_string(output, "BandWidthLimitInBytesPerSecond");
        output = msgp::append_int64(output, self.band_width_limit_in_bytes_per_second as i64);
        output = msgp::append_string(output, "CurrentBandwidthInBytesPerSecond");
        output = msgp::append_float64(output, self.current_bandwidth_in_bytes_per_second as f64);
        output = msgp::append_string(output, "lt");
        output = self.xfer_rate_lrg.encode_msg(output);
        output = msgp::append_string(output, "st");
        output = self.xfer_rate_sml.encode_msg(output);
        output = msgp::append_string(output, "PendingSize");
        output = msgp::append_int64(output, self.pending_size as i64);
        output
    }

    fn encode_fields_2(&self, mut output: Vec<u8>) -> Vec<u8> {
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "PendingCount");
        output = msgp::append_int64(output, self.pending_count as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, self.failed_count as i64);
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_REPLICATION_STAT_FIELDS)
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_fail_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.fail_stats.unmarshal_msg(bytes), &["FailStats"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_latency<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.latency.unmarshal_msg(bytes), &["Latency"])
    }

    fn decode_field_band_width_limit_in_bytes_per_second<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.band_width_limit_in_bytes_per_second, msgp::read_int64_bytes), &["BandWidthLimitInBytesPerSecond"])
    }

    fn decode_field_current_bandwidth_in_bytes_per_second<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.current_bandwidth_in_bytes_per_second, msgp::read_float64_bytes), &["CurrentBandwidthInBytesPerSecond"])
    }

    fn decode_field_xfer_rate_lrg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_box_into(bytes, &mut self.xfer_rate_lrg, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateLrg"])
    }

    fn decode_field_xfer_rate_sml<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_box_into(bytes, &mut self.xfer_rate_sml, |bytes, slot| slot.unmarshal_msg(bytes)), &["XferRateSml"])
    }

    fn decode_field_pending_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_size, msgp::read_int64_bytes), &["PendingSize"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_pending_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_count, msgp::read_int64_bytes), &["PendingCount"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }
}

const BUCKET_REPLICATION_STAT_FIELDS: &[msgp::FieldDecoder<BucketReplicationStat>] = &[
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: BucketReplicationStat::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: BucketReplicationStat::decode_field_replica_size },
    msgp::FieldDecoder { name: "FailStats", bit: 0, decode: BucketReplicationStat::decode_field_fail_stats },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: BucketReplicationStat::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: BucketReplicationStat::decode_field_replicated_count },
    msgp::FieldDecoder { name: "Latency", bit: 0, decode: BucketReplicationStat::decode_field_latency },
    msgp::FieldDecoder { name: "BandWidthLimitInBytesPerSecond", bit: 0, decode: BucketReplicationStat::decode_field_band_width_limit_in_bytes_per_second },
    msgp::FieldDecoder { name: "CurrentBandwidthInBytesPerSecond", bit: 0, decode: BucketReplicationStat::decode_field_current_bandwidth_in_bytes_per_second },
    msgp::FieldDecoder { name: "lt", bit: 0, decode: BucketReplicationStat::decode_field_xfer_rate_lrg },
    msgp::FieldDecoder { name: "st", bit: 0, decode: BucketReplicationStat::decode_field_xfer_rate_sml },
    msgp::FieldDecoder { name: "PendingSize", bit: 0, decode: BucketReplicationStat::decode_field_pending_size },
    msgp::FieldDecoder { name: "FailedSize", bit: 0, decode: BucketReplicationStat::decode_field_failed_size },
    msgp::FieldDecoder { name: "PendingCount", bit: 0, decode: BucketReplicationStat::decode_field_pending_count },
    msgp::FieldDecoder { name: "FailedCount", bit: 0, decode: BucketReplicationStat::decode_field_failed_count },
];

impl BucketReplicationStats {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 11);
        output = msgp::append_string(output, "Stats");
        output = msgp::append_map_with(output, self.stats.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "ReplicatedSize");
        output = msgp::append_int64(output, self.replicated_size as i64);
        output = msgp::append_string(output, "ReplicaSize");
        output = msgp::append_int64(output, self.replica_size as i64);
        output = msgp::append_string(output, "Failed");
        output = self.failed.encode_msg(output);
        output = msgp::append_string(output, "ReplicatedCount");
        output = msgp::append_int64(output, self.replicated_count as i64);
        output = msgp::append_string(output, "ReplicaCount");
        output = msgp::append_int64(output, self.replica_count as i64);
        output = msgp::append_string(output, "QStat");
        output = self.q_stat.encode_msg(output);
        output = msgp::append_string(output, "PendingSize");
        output = msgp::append_int64(output, self.pending_size as i64);
        output = msgp::append_string(output, "FailedSize");
        output = msgp::append_int64(output, self.failed_size as i64);
        output = msgp::append_string(output, "PendingCount");
        output = msgp::append_int64(output, self.pending_count as i64);
        output = msgp::append_string(output, "FailedCount");
        output = msgp::append_int64(output, self.failed_count as i64);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, BUCKET_REPLICATION_STATS_FIELDS)
    }

    fn decode_field_stats<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_present_map_into(bytes, &mut self.stats, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["Stats"])
    }

    fn decode_field_replicated_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_size, msgp::read_int64_bytes), &["ReplicatedSize"])
    }

    fn decode_field_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_size, msgp::read_int64_bytes), &["ReplicaSize"])
    }

    fn decode_field_failed<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.failed.unmarshal_msg(bytes), &["Failed"])
    }

    fn decode_field_replicated_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replicated_count, msgp::read_int64_bytes), &["ReplicatedCount"])
    }

    fn decode_field_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.replica_count, msgp::read_int64_bytes), &["ReplicaCount"])
    }

    fn decode_field_q_stat<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.q_stat.unmarshal_msg(bytes), &["QStat"])
    }

    fn decode_field_pending_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_size, msgp::read_int64_bytes), &["PendingSize"])
    }

    fn decode_field_failed_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_size, msgp::read_int64_bytes), &["FailedSize"])
    }

    fn decode_field_pending_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.pending_count, msgp::read_int64_bytes), &["PendingCount"])
    }

    fn decode_field_failed_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.failed_count, msgp::read_int64_bytes), &["FailedCount"])
    }
}

const BUCKET_REPLICATION_STATS_FIELDS: &[msgp::FieldDecoder<BucketReplicationStats>] = &[
    msgp::FieldDecoder { name: "Stats", bit: 0, decode: BucketReplicationStats::decode_field_stats },
    msgp::FieldDecoder { name: "ReplicatedSize", bit: 0, decode: BucketReplicationStats::decode_field_replicated_size },
    msgp::FieldDecoder { name: "ReplicaSize", bit: 0, decode: BucketReplicationStats::decode_field_replica_size },
    msgp::FieldDecoder { name: "Failed", bit: 0, decode: BucketReplicationStats::decode_field_failed },
    msgp::FieldDecoder { name: "ReplicatedCount", bit: 0, decode: BucketReplicationStats::decode_field_replicated_count },
    msgp::FieldDecoder { name: "ReplicaCount", bit: 0, decode: BucketReplicationStats::decode_field_replica_count },
    msgp::FieldDecoder { name: "QStat", bit: 0, decode: BucketReplicationStats::decode_field_q_stat },
    msgp::FieldDecoder { name: "PendingSize", bit: 0, decode: BucketReplicationStats::decode_field_pending_size },
    msgp::FieldDecoder { name: "FailedSize", bit: 0, decode: BucketReplicationStats::decode_field_failed_size },
    msgp::FieldDecoder { name: "PendingCount", bit: 0, decode: BucketReplicationStats::decode_field_pending_count },
    msgp::FieldDecoder { name: "FailedCount", bit: 0, decode: BucketReplicationStats::decode_field_failed_count },
];
