use crate::internal::config::help::{HelpKV, HelpKVS};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::LazyLock;
use parking_lot::RwLock;
use crate::consts;
use s3lite_s3client::set;
use crate::internal::config::constants::{ENV_REGION, ENV_REGION_NAME, ENV_SITE_NAME, ENV_SITE_REGION};
use crate::prelude::Result;
use std::io::{BufRead, Read};
use crate::pkg::env;
use crate::internal::config::config::constants_default::{IDENTITY_LDAP_SUB_SYS, IDENTITY_OPEN_ID_SUB_SYS, POLICY_PLUGIN_SUB_SYS};
use crate::internal::config::config::value_source::ValueSource;

pub static RESOLVABLE_SUBSYSTEMS: LazyLock<set::StringSet> = LazyLock::new(|| {
    set::create_string_set(vec![
        IDENTITY_OPEN_ID_SUB_SYS.to_string(),
        IDENTITY_LDAP_SUB_SYS.to_string(),
        POLICY_PLUGIN_SUB_SYS.to_string(),
    ])
});

// Constants for ValueSource
pub const VALUE_SOURCE_ABSENT: ValueSource = ValueSource(0);

// this is an error case
pub const VALUE_SOURCE_DEF: ValueSource = ValueSource(1);

pub const VALUE_SOURCE_CFG: ValueSource = ValueSource(2);

pub const VALUE_SOURCE_ENV: ValueSource = ValueSource(3);
