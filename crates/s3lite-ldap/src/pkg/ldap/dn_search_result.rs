use crate::pkg::ldapv3 as ldapv3;
use std::collections::HashMap;

/// DNSearchResult contains the result of a DN search. The attibutes map may be empty if no attributes were requested
/// or if no attributes were found.
#[derive(Clone, Debug, Default)]
pub struct DNSearchResult {
    /// Normalized DN of the user.
    pub norm_dn: String,
    /// The parsed form of the DN (what `norm_dn` is the string of).
    pub parsed: ldapv3::DN,
    /// Actual DN of the user.
    pub actual_dn: String,
    /// Attributes of the user.
    pub attributes: HashMap<String, Vec<String>>,
}
