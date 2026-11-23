use crate::cmd::*;
use crate::prelude::*;
use crate::cmd::site_replication_types::sr_status::SRStatus;

/// The message of the statistics: every field is present only when the message carries it.
#[derive(Default)]
pub(super) struct SrStatsOnWire {
    pub(super) replica_size: Option<i64>,
    pub(super) replica_count: Option<i64>,
    pub(super) statuses: Option<HashMap<String, SRStatus>>,
}

impl SrStatsOnWire {
    pub(super) fn decode_replica_size<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_size, |bytes, size| msgp::read_value_into(bytes, size, msgp::read_int64_bytes)), &["ReplicaSize"])
    }

    pub(super) fn decode_replica_count<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_some_into(bytes, &mut self.replica_count, |bytes, count| msgp::read_value_into(bytes, count, msgp::read_int64_bytes)), &["ReplicaCount"])
    }

    pub(super) fn decode_statuses<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        let read_statuses = msgp::read_some_into(bytes, &mut self.statuses, |bytes, statuses| {
            msgp::read_present_map_into(
                bytes,
                statuses,
                |bytes, deployment| msgp::read_value_into(bytes, deployment, msgp::read_string_bytes),
                |bytes, status| status.unmarshal_msg(bytes),
            )
        });
        msgp::wrap(read_statuses, &["M"])
    }
}
