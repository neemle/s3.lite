use std::fmt;
use crate::pkg::go_ldap::Control;
use crate::pkg::go_ldap::Entry;

/// SearchResult - holds the server's response to a search request.
#[derive(Default)]
pub struct SearchResult {
    /// Entries are the returned entries
    pub entries: Vec<Entry>,
    /// Referrals are the returned referrals
    pub referrals: Vec<String>,
    /// Controls are the returned controls
    pub controls: Vec<Box<dyn Control>>,
}

impl fmt::Debug for SearchResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let controls: Vec<String> = self.controls.iter().map(|control| control.get_control_type()).collect();
        f.debug_struct("SearchResult").field("Entries", &self.entries).field("Referrals", &self.referrals).field("Controls", &controls).finish()
    }
}
