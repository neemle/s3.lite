use crate::admin_types;

/// What `list_and_heal` lists and how deep it heals.
pub struct HealListing<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
    pub recursive: bool,
    pub scan_mode: admin_types::HealScanMode,
}
