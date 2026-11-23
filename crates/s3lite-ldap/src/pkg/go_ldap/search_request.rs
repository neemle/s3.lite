use crate::pkg::go_ldap::Control;

/// SearchRequest - search request parameters.
#[derive(Default)]
pub struct SearchRequest {
    pub base_dn: String,
    pub scope: i32,
    pub deref_aliases: i32,
    pub size_limit: i32,
    pub time_limit: i32,
    pub types_only: bool,
    pub filter: String,
    pub attributes: Vec<String>,
    pub controls: Vec<Box<dyn Control>>,
}
