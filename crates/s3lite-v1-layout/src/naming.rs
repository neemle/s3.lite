use s3lite_stored_model::{LayoutError, StoredNames};

const DEFAULT_VENDOR: &str = "s3lite";
const ALTERNATE_VENDOR: &str = "minio";

/// What the operator set about names, as given.
#[derive(Debug, Clone, Copy)]
pub struct NamingSettings<'setting> {
    /// Empty for the default naming.
    pub vendor: &'setting str,
    pub system_directory: Option<&'setting str>,
    pub internal_prefix: Option<&'setting str>,
}

impl NamingSettings<'_> {
    /// The names in use; `drives` holds the names at the root of each drive.
    pub(crate) fn names(&self, drives: &[Vec<String>]) -> Result<StoredNames, LayoutError> {
        let vendor = self.vendor_name()?;
        let system_directory = match self.system_directory {
            Some(custom) => custom_directory(custom, drives)?,
            None => chosen_directory(vendor, drives)?,
        };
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

fn chosen_directory(vendor: &str, drives: &[Vec<String>]) -> Result<String, LayoutError> {
    let default = directory_of(DEFAULT_VENDOR);
    let own = directory_of(vendor);
    refuse_foreign(drives, &[&default, &own])?;
    let held = |name: &str| drives.iter().flatten().any(|entry| entry == name);
    if own == default || !held(&default) {
        return Ok(own);
    }
    if held(&own) {
        return Err(LayoutError::TwoSystemDirectories);
    }
    Ok(default)
}

fn custom_directory(name: &str, drives: &[Vec<String>]) -> Result<String, LayoutError> {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
    let bounded = name.starts_with('.') && !name.ends_with('.') && name.len() <= 64;
    if !bounded || !name.bytes().all(plain) {
        return Err(LayoutError::InvalidSystemDirectory);
    }
    refuse_foreign(drives, &[name])?;
    Ok(name.to_string())
}

fn refuse_foreign(drives: &[Vec<String>], allowed: &[&str]) -> Result<(), LayoutError> {
    let system = |entry: &str| {
        let inner = entry.strip_prefix('.').and_then(|rest| rest.strip_suffix(".sys"));
        inner.is_some_and(|vendor| !vendor.is_empty())
    };
    let foreign = |entry: &String| system(entry) && !allowed.contains(&entry.as_str());
    if drives.iter().flatten().any(foreign) {
        return Err(LayoutError::ForeignSystemDirectory);
    }
    Ok(())
}
