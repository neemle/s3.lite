use s3lite_stored_model::{LayoutError, StoredNames};

pub(crate) const DEFAULT_VENDOR: &str = "s3lite";

/// An entry at the root of a drive; only a directory can be a system directory.
#[derive(Debug, Clone)]
pub struct RootEntry {
    pub name: String,
    pub is_directory: bool,
}

/// What the operator set about names, as given.
#[derive(Debug, Clone, Copy)]
pub struct NamingSettings<'setting> {
    /// Empty for the default naming.
    pub vendor: &'setting str,
    pub internal_prefix: Option<&'setting str>,
}

impl NamingSettings<'_> {
    /// The names in use; `drives` holds the entries at the root of each drive.
    pub(crate) fn names(&self, drives: &[Vec<RootEntry>]) -> Result<StoredNames, LayoutError> {
        let vendor = self.vendor_name()?;
        let system_directory = chosen_directory(vendor, drives)?;
        let prefix = self.prefix(vendor)?;
        Ok(stored_names(vendor, system_directory, prefix))
    }

    fn vendor_name(&self) -> Result<&str, LayoutError> {
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        match self.vendor {
            "" => Ok(DEFAULT_VENDOR),
            vendor if vendor.len() <= 32 && vendor.bytes().all(plain) => Ok(vendor),
            _ => Err(LayoutError::InvalidVendorName),
        }
    }

    /// The setting is read trimmed, in any letter case, with or without the last dash of a prefix.
    fn prefix(&self, vendor: &str) -> Result<String, LayoutError> {
        let Some(set) = self.internal_prefix else {
            return Ok(internal_prefix(vendor));
        };
        let set = set.trim().to_ascii_lowercase();
        let set = set.strip_suffix('-').unwrap_or(&set);
        let is = |prefix: &str| prefix.strip_suffix('-') == Some(set);
        let default = internal_prefix(DEFAULT_VENDOR);
        if set == DEFAULT_VENDOR || is(&default) {
            return Ok(default);
        }
        let alternate = internal_prefix(vendor);
        if vendor != DEFAULT_VENDOR && (set == "upstream" || is(&alternate)) {
            return Ok(alternate);
        }
        Err(LayoutError::InvalidInternalPrefix)
    }
}

pub(crate) fn default_names() -> StoredNames {
    let directory = directory_of(DEFAULT_VENDOR);
    stored_names(DEFAULT_VENDOR, directory, internal_prefix(DEFAULT_VENDOR))
}

/// The user prefix follows the system directory in use, everything else the vendor name or the prefix setting.
fn stored_names(vendor: &str, system_directory: String, prefix: String) -> StoredNames {
    let kept = system_directory == directory_of(DEFAULT_VENDOR);
    let user_vendor = if kept { DEFAULT_VENDOR } else { vendor };
    StoredNames {
        vendor: vendor.to_string(),
        system_directory,
        internal_prefix_capitalised: capitalised(&prefix),
        internal_prefix: prefix,
        user_prefix: format!("x-{user_vendor}-meta-"),
        multipart_checksum_key: format!("x-{vendor}-multipart-checksum"),
        multipart_checksum_type_key: format!("x-{vendor}-multipart-checksum-type"),
    }
}

fn internal_prefix(vendor: &str) -> String {
    format!("x-{vendor}-internal-")
}

fn capitalised(prefix: &str) -> String {
    let word = |part: &str| {
        let mut letters = part.chars();
        let first = letters.next().map(|letter| letter.to_ascii_uppercase());
        first.into_iter().chain(letters).collect::<String>()
    };
    prefix.split('-').map(word).collect::<Vec<_>>().join("-")
}

fn directory_of(vendor: &str) -> String {
    format!(".{vendor}.sys")
}

fn directories(drives: &[Vec<RootEntry>]) -> impl Iterator<Item = &str> {
    let entries = drives.iter().flatten().filter(|entry| entry.is_directory);
    entries.map(|entry| entry.name.as_str())
}

fn chosen_directory(vendor: &str, drives: &[Vec<RootEntry>]) -> Result<String, LayoutError> {
    let default = directory_of(DEFAULT_VENDOR);
    let own = directory_of(vendor);
    refuse_foreign(drives, &[&default, &own])?;
    let held = |name: &str| directories(drives).any(|entry| entry == name);
    if own == default || !held(&default) {
        return Ok(own);
    }
    if held(&own) {
        return Err(LayoutError::TwoSystemDirectories);
    }
    Ok(default)
}

fn is_system(entry: &str) -> bool {
    let inner = entry.strip_prefix('.').and_then(|rest| rest.strip_suffix(".sys"));
    inner.is_some_and(|vendor| !vendor.is_empty())
}

/// The first drive with a system directory outside `allowed`, and the first such directory of it in name order.
fn first_foreign(drives: &[Vec<RootEntry>], allowed: &[&str]) -> Option<(usize, String)> {
    let foreign = |(drive, entries): (usize, &Vec<RootEntry>)| {
        let names = directories(std::slice::from_ref(entries));
        let first = names.filter(|name| is_system(name) && !allowed.contains(name)).min()?;
        Some((drive, first.to_string()))
    };
    drives.iter().enumerate().find_map(foreign)
}

/// [`first_foreign`] for the drives of a server under a vendor name, empty for the default naming.
pub(crate) fn foreign_directory(vendor: &str, drives: &[Vec<RootEntry>]) -> Option<(usize, String)> {
    let own = if vendor.is_empty() { DEFAULT_VENDOR } else { vendor };
    first_foreign(drives, &[&directory_of(DEFAULT_VENDOR), &directory_of(own)])
}

fn refuse_foreign(drives: &[Vec<RootEntry>], allowed: &[&str]) -> Result<(), LayoutError> {
    match first_foreign(drives, allowed) {
        Some(_) => Err(LayoutError::ForeignSystemDirectory),
        None => Ok(()),
    }
}
