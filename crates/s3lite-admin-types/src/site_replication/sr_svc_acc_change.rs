use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::sr_svc_acc_create::SRSvcAccCreate;
use crate::site_replication::sr_svc_acc_update::SRSvcAccUpdate;
use crate::site_replication::sr_svc_acc_delete::SRSvcAccDelete;

/// SRSvcAccChange - sum-type to represent an svc account change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SRSvcAccChange {
    #[serde(rename = "crSvcAccCreate")]
    pub create: Option<SRSvcAccCreate>,
    #[serde(rename = "crSvcAccUpdate")]
    pub update: Option<SRSvcAccUpdate>,
    #[serde(rename = "crSvcAccDelete")]
    pub delete: Option<SRSvcAccDelete>,
}
