use crate::site_replication::part_01_site_repl_api_version::SREntityType;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;
use crate::site_replication::constants::{SRILM_EXPIRY_RULE_ENTITY, SR_BUCKET_ENTITY, SR_GROUP_ENTITY, SR_POLICY_ENTITY, SR_USER_ENTITY};

// GetSREntityType returns the SREntityType for a key
pub fn get_sr_entity_type(name: &str) -> SREntityType {
    match name {
        "bucket" => SR_BUCKET_ENTITY,
        "user" => SR_USER_ENTITY,
        "policy" => SR_POLICY_ENTITY,
        "group" => SR_GROUP_ENTITY,
        "ilm-expiry-rule" => SRILM_EXPIRY_RULE_ENTITY,
        _ => SREntityType::default(),
    }
}

/// Go marshals an integral float64 as `12`, not `12.0`.
pub(crate) fn ser_go_float<S: serde::Serializer>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < 1e15 { serializer.serialize_i64(*value as i64) } else { serializer.serialize_f64(*value) }
}

/// Go marshals an integral float32 as `12` too (and the shortest float32 text otherwise).
pub(crate) fn ser_go_float32<S: serde::Serializer>(value: &f32, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    if value.fract() == 0.0 && value.abs() < 1e7 { serializer.serialize_i64(*value as i64) } else { serializer.serialize_f32(*value) }
}
