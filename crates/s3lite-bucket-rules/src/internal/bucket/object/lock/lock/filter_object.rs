use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::constants::{AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE};
use crate::internal::bucket::object::lock::lock::lock_object::{get_object_legal_hold_meta, get_object_retention_meta};

/// FilterObjectLockMetadata filters object lock metadata if s3:GetObjectRetention permission is denied or if isCopy flag set.
pub fn filter_object_lock_metadata(metadata: &HashMap<String, String>, filter_retention: bool, filter_legal_hold: bool) -> HashMap<String, String> {
    // Copy on write
    let mut destination = metadata.clone();
    let del_key = |destination: &mut HashMap<String, String>, key: &str| {
        for k in metadata.keys() {
            if !k.eq_ignore_ascii_case(key) {
                continue;
            }
            destination.remove(k);
        }
    };
    let legal_hold = get_object_legal_hold_meta(metadata);
    if !legal_hold.status.valid() || filter_legal_hold {
        del_key(&mut destination, AMZ_OBJECT_LOCK_LEGAL_HOLD);
    }

    let ret = get_object_retention_meta(metadata);
    if !ret.mode.valid() || filter_retention {
        del_key(&mut destination, AMZ_OBJECT_LOCK_MODE);
        del_key(&mut destination, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
        return destination;
    }
    destination
}
