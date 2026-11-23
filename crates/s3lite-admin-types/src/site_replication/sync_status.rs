use crate::SyncStatus;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::{AddOrUpdateUserReq, GroupAddRemove, GroupDesc, UserInfo, admin_rawjson, ser_go_time, str_newtype};
use crate::gomap::GoMap;
use std::time::Duration;
use crate::prelude::Result;

impl SyncStatus {
// Empty returns true if no sync status was set.
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
}
