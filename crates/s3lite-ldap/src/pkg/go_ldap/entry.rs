use crate::pkg::go_ldap::EntryAttribute;

/// Entry - represents a single search result entry.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    /// DN is the distinguished name of the entry
    pub dn: String,
    /// Attributes are the returned attributes for the entry
    pub attributes: Vec<EntryAttribute>,
}
