use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::site_replication_types::constants::SITE_RESYNC_STATUS_FIELDS;

// SiteResyncStatus captures current replication resync status for a target site
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SiteResyncStatus {
    #[serde(rename = "version", alias = "v")]
    pub version: i32,
    // Overall site status
    #[serde(rename = "st", alias = "ss")]
    pub status: ResyncStatusType,
    #[serde(rename = "dId", alias = "did")]
    pub depl_id: String,
    #[serde(rename = "buckets", alias = "bkts")]
    pub bucket_statuses: HashMap<String, ResyncStatusType>,
    #[serde(rename = "totbuckets", alias = "tb")]
    pub tot_buckets: i32,
    // embedded `TargetReplicationResyncStatus` (json:"currSt" msg:"cst")
    #[serde(rename = "currSt", alias = "cst")]
    pub target_replication_resync_status: TargetReplicationResyncStatus,
}

// embedded struct promotion
impl std::ops::Deref for SiteResyncStatus {
    type Target = TargetReplicationResyncStatus;
    fn deref(&self) -> &TargetReplicationResyncStatus {
        &self.target_replication_resync_status
    }
}

impl std::ops::DerefMut for SiteResyncStatus {
    fn deref_mut(&mut self) -> &mut TargetReplicationResyncStatus {
        &mut self.target_replication_resync_status
    }
}

impl SiteResyncStatus {
    // (s == nil is not representable)
    pub fn clone(&self) -> SiteResyncStatus {
        let source = self;
        let mut copy = SiteResyncStatus {
            version: source.version,
            status: source.status,
            depl_id: source.depl_id.clone(),
            bucket_statuses: HashMap::new(),
            tot_buckets: source.tot_buckets,
            target_replication_resync_status: source.target_replication_resync_status.clone(),
        };
        copy.bucket_statuses = HashMap::with_capacity(source.bucket_statuses.len());
        copy.bucket_statuses.extend(source.bucket_statuses.iter().map(|(k, bucket_status)| (k.clone(), *bucket_status)));
        copy
    }
}

impl SiteResyncStatus {
    /// MarshalMsg implements msgp.Marshaler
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

    pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
        Ok(self.encode_msg(bytes))
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, SITE_RESYNC_STATUS_FIELDS)
    }

    pub(super) fn decode_field_version<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.version, msgp::read_int_bytes), &["Version"])
    }

    pub(super) fn decode_field_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.status.unmarshal_msg(bytes), &["Status"])
    }

    pub(super) fn decode_field_depl_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.depl_id, msgp::read_string_bytes), &["DeplID"])
    }

    pub(super) fn decode_field_bucket_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_map_into(bytes, &mut self.bucket_statuses, |bytes, slot| msgp::read_value_into(bytes, slot, msgp::read_string_bytes), |bytes, slot| slot.unmarshal_msg(bytes)), &["BucketStatuses"])
    }

    pub(super) fn decode_field_tot_buckets<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.tot_buckets, msgp::read_int_bytes), &["TotBuckets"])
    }

    pub(super) fn decode_field_target_replication_resync_status<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(self.target_replication_resync_status.unmarshal_msg(bytes), &["TargetReplicationResyncStatus"])
    }
}
