use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_marshal, xml_new_decoder, xml_start,
};
use crate::internal::bucket::lifecycle::rule::{DISABLED, Rule};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use crate::internal::bucket::object::lock;
use crate::internal::bucket::replication;
use chrono::{TimeZone, Utc};
use crate::internal::bucket::lifecycle::lifecycle::lifecycle_event::zero_time;

/// ObjectOpts provides information to deduce the lifecycle actions
/// which can be triggered on the resultant object.
#[derive(Clone)]
pub struct ObjectOpts {
    pub name: String,
    pub user_tags: String,
    pub mod_time: Timestamp,
    pub size: i64,
    pub version_id: String,
    pub is_latest: bool,
    pub delete_marker: bool,
    pub num_versions: isize,
    pub successor_mod_time: Timestamp,
    pub transition_status: String,
    pub restore_ongoing: bool,
    pub restore_expires: Timestamp,
    // to determine if object is locked due to retention
    pub user_defined: HashMap<String, String>,
    pub version_purge_status: replication::VersionPurgeStatusType,
    pub replication_status: replication::StatusType,
}

impl Default for ObjectOpts {
    fn default() -> Self {
        ObjectOpts {
            name: String::new(),
            user_tags: String::new(),
            mod_time: zero_time(),
            size: 0,
            version_id: String::new(),
            is_latest: false,
            delete_marker: false,
            num_versions: 0,
            successor_mod_time: zero_time(),
            transition_status: String::new(),
            restore_ongoing: false,
            restore_expires: zero_time(),
            user_defined: HashMap::new(),
            version_purge_status: Default::default(),
            replication_status: Default::default(),
        }
    }
}

impl ObjectOpts {
/// ExpiredObjectDeleteMarker returns true if an object version referred to by o
    /// is the only version remaining and is a delete marker. It returns false
    /// otherwise.
    pub(crate) fn expired_object_delete_marker(&self) -> bool {
        self.delete_marker && self.num_versions == 1
    }
}
