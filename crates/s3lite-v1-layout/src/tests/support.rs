use crate::{NamingSettings, V1Layout};
use s3lite_stored_model::{DriveId, LayoutError};

pub fn settings(vendor: &'static str) -> NamingSettings<'static> {
    NamingSettings {
        vendor,
        system_directory: None,
        internal_prefix: None,
    }
}

pub fn drives(entries: &[&[&str]]) -> Vec<Vec<String>> {
    let owned = |names: &&[&str]| names.iter().map(|name| (*name).to_string()).collect();
    entries.iter().map(owned).collect()
}

pub fn select(chosen: &NamingSettings<'_>, entries: &[&[&str]]) -> Result<V1Layout, LayoutError> {
    V1Layout::select(chosen, &drives(entries))
}

pub fn layout(vendor: &'static str) -> V1Layout {
    select(&settings(vendor), &[]).expect("naming")
}

/// The 16 bytes a UUID text stands for.
pub fn bytes(text: &str) -> [u8; 16] {
    let digits: String = text.chars().filter(|sign| *sign != '-').collect();
    let mut out = [0u8; 16];
    hex::decode_to_slice(digits, &mut out).expect("uuid");
    out
}

pub fn drive(text: &str) -> DriveId {
    DriveId(bytes(text))
}
