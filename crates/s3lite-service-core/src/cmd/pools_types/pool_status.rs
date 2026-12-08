use crate::cmd::*;
use crate::prelude::*;
use parking_lot::RwLock as PLRwLock;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::http as xhttp;
use s3lite_urlkit as url;
use s3lite_kernel::domain::kernel::bucketname::is_reserved_or_invalid_bucket;
use crate::{admin_types, s3_client};
use crate::internal::{auth, crypto, hash, kms, logger};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use std::sync::LazyLock;
use futures::future::BoxFuture;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use std::sync::atomic::AtomicI64;
use parking_lot::RwLock;
use crate::internal::bucket::{lifecycle, replication, versioning};
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use crate::cmd::pools_types::constants::POOL_STATUS_FIELDS;
use crate::cmd::pools_types::pool_decommission_info::PoolDecommissionInfo;

// PoolStatus captures current pool status
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PoolStatus {
    #[serde(rename = "id")]
    pub id: i32,
    #[serde(rename = "cmdline")]
    pub cmd_line: String,
    #[serde(rename = "lastUpdate")]
    pub last_update: Timestamp,
    #[serde(rename = "decommissionInfo", skip_serializing_if = "Option::is_none", default)]
    pub decommission: Option<PoolDecommissionInfo>,
}

impl Default for PoolStatus {
    fn default() -> Self {
        PoolStatus { id: 0, cmd_line: String::new(), last_update: time_zero(), decommission: None }
    }
}

impl PoolStatus {
    // Clone returns a copy of PoolStatus
    pub fn duplicate(&self) -> PoolStatus {
        PoolStatus {
            id: self.id,
            cmd_line: self.cmd_line.clone(),
            last_update: self.last_update,
            decommission: self.decommission.as_ref().map(PoolDecommissionInfo::duplicate),
        }
    }
}

impl PoolStatus {
    /// EncodeMsg appends the encoding (it cannot fail)
    pub fn encode_msg(&self, bytes: Vec<u8>) -> Vec<u8> {
        let mut output = msgp::append_map_header(bytes, 4);
        output = msgp::append_string(output, "id");
        output = msgp::append_int(output, self.id as i64);
        output = msgp::append_string(output, "cl");
        output = msgp::append_string(output, &self.cmd_line);
        output = msgp::append_string(output, "lu");
        output = msgp::append_wire_time(output, self.last_update.clone());
        output = msgp::append_string(output, "dec");
        output = msgp::append_option_with(output, self.decommission.as_ref(), |output, value| value.encode_msg(output));
        output
    }

    /// UnmarshalMsg implements msgp.Unmarshaler
    pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::read_map_fields(self, bytes, POOL_STATUS_FIELDS)
    }

    pub(super) fn decode_field_id<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.id, msgp::read_int_bytes), &["ID"])
    }

    pub(super) fn decode_field_cmd_line<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.cmd_line, msgp::read_string_bytes), &["CmdLine"])
    }

    pub(super) fn decode_field_last_update<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_value_into(bytes, &mut self.last_update, msgp::read_wire_time_bytes), &["LastUpdate"])
    }

    pub(super) fn decode_field_decommission<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
        msgp::wrap(msgp::read_option_into(bytes, &mut self.decommission, |bytes, slot| slot.unmarshal_msg(bytes)), &["Decommission"])
    }
}
