use crate::ldap_server::fake::Filter;

/// What a search request asks for.
pub(super) struct SearchParameters<'a> {
    pub(super) base: &'a str,
    pub(super) scope: i64,
    pub(super) filter: &'a Filter,
    pub(super) attributes: &'a [String],
}
