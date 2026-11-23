use std::sync::LazyLock;
use s3lite_s3client::set;
use crate::internal::config::config::constants_default::{IDENTITY_LDAP_SUB_SYS, IDENTITY_OPEN_ID_SUB_SYS, POLICY_PLUGIN_SUB_SYS};
use crate::internal::config::config::ValueSource;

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
