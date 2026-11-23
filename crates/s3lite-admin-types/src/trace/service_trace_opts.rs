use crate::trace::go_duration::go_duration;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::trace_type::TraceType;
use crate::trace::constants::{TRACE_BATCH_EXPIRE, TRACE_BATCH_KEY_ROTATION, TRACE_BATCH_REPLICATION, TRACE_BOOTSTRAP, TRACE_DECOMMISSION, TRACE_HEALING, TRACE_ILM, TRACE_INTERNAL, TRACE_KMS, TRACE_OS, TRACE_REBALANCE, TRACE_REPLICATION_RESYNC, TRACE_S3, TRACE_SCANNER, TRACE_STORAGE};

// ServiceTraceOpts holds tracing options
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ServiceTraceOpts {
    // Trace types:
    #[serde(rename = "S3")]
    pub s3: bool,
    #[serde(rename = "Internal")]
    pub internal: bool,
    #[serde(rename = "Storage")]
    pub storage: bool,
    #[serde(rename = "OS")]
    pub os: bool,
    #[serde(rename = "Scanner")]
    pub scanner: bool,
    #[serde(rename = "Decommission")]
    pub decommission: bool,
    #[serde(rename = "Healing")]
    pub healing: bool,
    #[serde(rename = "BatchReplication")]
    pub batch_replication: bool,
    #[serde(rename = "BatchKeyRotation")]
    pub batch_key_rotation: bool,
    #[serde(rename = "BatchExpire")]
    pub batch_expire: bool,
    #[serde(rename = "Rebalance")]
    pub rebalance: bool,
    #[serde(rename = "ReplicationResync")]
    pub replication_resync: bool,
    #[serde(rename = "Bootstrap")]
    pub bootstrap: bool,
    #[serde(rename = "ILM")]
    pub ilm: bool,
    #[serde(rename = "KMS")]
    pub kms: bool,

    // Filter options
    #[serde(rename = "OnlyErrors")]
    pub only_errors: bool,
    #[serde(rename = "Threshold")]
    #[serde(with = "go_duration")]
    pub threshold: std::time::Duration,
}

impl ServiceTraceOpts {
// TraceTypes returns the trace types.
    pub fn trace_types(&self) -> TraceType {
        let mut trace_type = TraceType::default();
        trace_type.set_if(self.s3, TRACE_S3);
        trace_type.set_if(self.internal, TRACE_INTERNAL);
        trace_type.set_if(self.storage, TRACE_STORAGE);
        trace_type.set_if(self.os, TRACE_OS);
        trace_type.set_if(self.scanner, TRACE_SCANNER);
        trace_type.set_if(self.decommission, TRACE_DECOMMISSION);
        trace_type.set_if(self.healing, TRACE_HEALING);
        trace_type.set_if(self.batch_replication, TRACE_BATCH_REPLICATION);
        trace_type.set_if(self.batch_key_rotation, TRACE_BATCH_KEY_ROTATION);
        trace_type.set_if(self.batch_expire, TRACE_BATCH_EXPIRE);
        trace_type.set_if(self.rebalance, TRACE_REBALANCE);
        trace_type.set_if(self.replication_resync, TRACE_REPLICATION_RESYNC);
        trace_type.set_if(self.bootstrap, TRACE_BOOTSTRAP);
        trace_type.set_if(self.ilm, TRACE_ILM);
        trace_type.set_if(self.kms, TRACE_KMS);
        trace_type
    }

// ParseForm parses the parameters with the lookup of a query value ("" when absent).
    pub fn parse_form(&mut self, form: &dyn Fn(&str) -> String) -> Result<()> {
        self.s3 = form("s3") == "true";
        self.os = form("os") == "true";
        self.scanner = form("scanner") == "true";
        self.decommission = form("decom") == "true";
        self.healing = form("healing") == "true";
        self.batch_replication = form("batch-replication") == "true";
        self.batch_key_rotation = form("batch-keyrotation") == "true";
        self.batch_expire = form("batch-expire") == "true";
        self.rebalance = form("rebalance") == "true";
        self.storage = form("storage") == "true";
        self.internal = form("internal") == "true";
        self.only_errors = form("err") == "true";
        self.replication_resync = form("replication-resync") == "true";
        self.bootstrap = form("bootstrap") == "true";
        self.ilm = form("ilm") == "true";
        self.kms = form("kms") == "true";

        let th = form("threshold");
        if th != "" {
            self.threshold = s3lite_time::parse_signed_duration(&th)?.to_std();
        }
        Ok(())
    }
}
