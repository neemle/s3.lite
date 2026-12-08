//! msgp codecs (MarshalMsg / UnmarshalMsg), emitted by scripts/msgp_gen.py from scripts/msgp_model.json.
//! Edit the model and regenerate; only the part after the HAND-PORTED marker is written by hand.
#![warn(unused_must_use)]
use crate::cmd::site_replication_types::SiteResyncStatus;
use s3lite_msgp as msgp;
use anyhow::Result;

impl SiteResyncStatus {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 6);
        output = msgp::append_string(output, "v");
        output = msgp::append_int(output, self.version as i64);
        output = msgp::append_string(output, "ss");
        output = self.status.encode_msg(output);
        output = msgp::append_string(output, "did");
        output = msgp::append_string(output, &self.depl_id);
        output = msgp::append_string(output, "bkts");
        output = msgp::append_map_with(output, self.bucket_statuses.iter(), |output, key| msgp::append_string(output, key), |output, value| value.encode_msg(output));
        output = msgp::append_string(output, "tb");
        output = msgp::append_int(output, self.tot_buckets as i64);
        output = msgp::append_string(output, "cst");
        output = self.target_replication_resync_status.encode_msg(output);
        output
    }

    /// MarshalMsg implements msgp.Marshaler
    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SITE_RESYNC_STATUS_FIELDS)
    }

    fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.status.unmarshal_msg(bytes), &["Status"])
    }

    fn decode_field_depl_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depl_id, msgp::read_string_bytes), &["DeplID"])
    }

    fn decode_field_bucket_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.bucket_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["BucketStatuses"])
    }

    fn decode_field_tot_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tot_buckets, msgp::read_int_bytes), &["TotBuckets"])
    }

    fn decode_field_target_replication_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.target_replication_resync_status.unmarshal_msg(bytes), &["TargetReplicationResyncStatus"])
    }
}

const SITE_RESYNC_STATUS_FIELDS: &[msgp::FieldDecoder<SiteResyncStatus>] = &[
    msgp::FieldDecoder { name: "v", bit: 0, decode: SiteResyncStatus::decode_field_version },
    msgp::FieldDecoder { name: "ss", bit: 0, decode: SiteResyncStatus::decode_field_status },
    msgp::FieldDecoder { name: "did", bit: 0, decode: SiteResyncStatus::decode_field_depl_id },
    msgp::FieldDecoder { name: "bkts", bit: 0, decode: SiteResyncStatus::decode_field_bucket_statuses },
    msgp::FieldDecoder { name: "tb", bit: 0, decode: SiteResyncStatus::decode_field_tot_buckets },
    msgp::FieldDecoder { name: "cst", bit: 0, decode: SiteResyncStatus::decode_field_target_replication_resync_status },
];
