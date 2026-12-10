use super::super::dn_search::{dn_search_result_of, host_and_address};
use super::super::{
    CONNECTION_PARAM_MISCONFIGURED, CONNECTIVITY_ERROR, Config, Entry, EntryAttribute,
    GROUP_SEARCH_PARAMS_MISCONFIGURED, LOOKUP_BIND_ERROR, USER_DN_LOOKUP_ERROR, USER_SEARCH_PARAMS_MISCONFIGURED,
    decode_dn, normalize_dn,
};

fn configured_directory() -> Config {
    Config {
        enabled: true,
        server_addr: "directory.example:636".into(),
        lookup_bind_dn: "cn=lookup,dc=example,dc=net".into(),
        user_dn_search_base_dist_name: "ou=Members,dc=example,dc=net".into(),
        user_dn_search_filter: "(uid=%s)".into(),
        ..Default::default()
    }
}

#[path = "offline_config_tests/search_bases_tests.rs"]
mod search_bases_tests;
#[path = "offline_config_tests/invalid_empty_tests.rs"]
mod invalid_empty_tests;
