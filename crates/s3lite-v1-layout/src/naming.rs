use s3lite_stored_model::{LayoutError, StoredNames};

const DEFAULT_VENDOR: &str = "s3lite";
const ALTERNATE_VENDOR: &str = "minio";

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
    /// The names in use; `drives` holds the names at the root of each drive.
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

    fn prefix(&self, vendor: &str) -> Result<String, LayoutError> {
        let Some(set) = self.internal_prefix else {
            return Ok(internal_prefix(vendor));
        };
        let default = internal_prefix(DEFAULT_VENDOR);
        if set == DEFAULT_VENDOR || set == default {
            return Ok(default);
        }
        let alternate = internal_prefix(ALTERNATE_VENDOR);
        if vendor != DEFAULT_VENDOR && (set == "upstream" || set == alternate) {
            return Ok(alternate);
        }
        Err(LayoutError::InvalidInternalPrefix)
    }
}

pub(crate) fn default_names() -> StoredNames {
    let directory = directory_of(DEFAULT_VENDOR);
    stored_names(DEFAULT_VENDOR, directory, internal_prefix(DEFAULT_VENDOR))
}

/// Every spelling of the internal prefix a reader of these names takes.
pub(crate) fn prefix_spellings(names: &StoredNames) -> Vec<String> {
    let vendors = [DEFAULT_VENDOR, ALTERNATE_VENDOR, names.vendor.as_str()];
    let both = |vendor| {
        let lower = internal_prefix(vendor);
        [capitalised(&lower), lower]
    };
    vendors.into_iter().flat_map(both).collect()
}

fn stored_names(vendor: &str, system_directory: String, prefix: String) -> StoredNames {
    StoredNames {
        vendor: vendor.to_string(),
        system_directory,
        internal_prefix_capitalised: capitalised(&prefix),
        internal_prefix: prefix,
        user_prefix: format!("x-{vendor}-meta-"),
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

fn chosen_directory(vendor: &str, drives: &[Vec<RootEntry>]) -> Result<String, LayoutError> {
    let default = directory_of(DEFAULT_VENDOR);
    let own = directory_of(vendor);
    refuse_foreign(drives, &[&default, &own])?;
    let held = |name: &str| drives.iter().flatten().any(|entry| entry.name == name);
    if own == default || !held(&default) {
        return Ok(own);
    }
    if held(&own) {
        return Err(LayoutError::TwoSystemDirectories);
    }
    Ok(default)
}

fn refuse_foreign(drives: &[Vec<RootEntry>], allowed: &[&str]) -> Result<(), LayoutError> {
    let system = |entry: &str| {
        let inner = entry.strip_prefix('.').and_then(|rest| rest.strip_suffix(".sys"));
        inner.is_some_and(|vendor| !vendor.is_empty())
    };
    let foreign = |entry: &RootEntry| system(&entry.name) && !allowed.contains(&entry.name.as_str());
    if drives.iter().flatten().any(foreign) {
        return Err(LayoutError::ForeignSystemDirectory);
    }
    Ok(())
}
