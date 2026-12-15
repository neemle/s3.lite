//! Name rules of volumes and paths, and the stored form of a folder object.

use s3lite_stored_model::LayoutError;

const FOLDER_SUFFIX: &str = "__XLDIR__";
const SEGMENT_LIMIT: usize = 255;
const KEY_LIMIT: usize = 1024;

/// A name that stays where it is or climbs, also when white space surrounds it.
fn step(name: &str) -> bool {
    matches!(name.trim(), "." | "..")
}

fn bounded(name: &str) -> Result<(), LayoutError> {
    if name.chars().count() > SEGMENT_LIMIT {
        return Err(LayoutError::NameTooLong);
    }
    Ok(())
}

/// A relative path that joining leaves as written: no empty segment, no step between `/` or `\`, no zero byte.
pub(crate) fn clean(path: &str) -> Result<(), LayoutError> {
    if path.contains('\0') || path.split(['/', '\\']).any(step) {
        return Err(LayoutError::InvalidPath);
    }
    path.split('/').try_for_each(|segment| match segment {
        "" => Err(LayoutError::InvalidPath),
        named => bounded(named),
    })
}

/// One name of a directory, holding no separator of either kind.
pub(crate) fn plain_segment(name: &str) -> Result<(), LayoutError> {
    if name.is_empty() || step(name) || name.contains(['/', '\\', '\0']) {
        return Err(LayoutError::InvalidPath);
    }
    bounded(name)
}

/// A bucket, or a path that starts at the system directory.
pub(crate) fn volume(name: &str, system_directory: &str) -> Result<(), LayoutError> {
    let nested = name.contains('/') && name.split('/').next() != Some(system_directory);
    if name.len() < 3 || nested {
        return Err(LayoutError::InvalidVolume);
    }
    clean(name).map_err(|refused| match refused {
        LayoutError::InvalidPath => LayoutError::InvalidVolume,
        other => other,
    })
}

/// An object key or its stored name as joined into a path: the one leading `/` a key may have is dropped.
fn joinable(name: &str) -> &str {
    name.strip_prefix('/').unwrap_or(name)
}

/// A leading `/` is kept in the stored name; only [`check_write`] refuses it.
pub(crate) fn stored_name(key: &str) -> Result<String, LayoutError> {
    let (body, suffix) = match key.strip_suffix('/') {
        Some(body) => (body, FOLDER_SUFFIX),
        None => (key, ""),
    };
    // the key `/` has nothing before its final slash
    if key != "/" {
        clean(joinable(body))?;
    }
    let stored = format!("{body}{suffix}");
    clean(joinable(&stored))?;
    Ok(stored)
}

pub(crate) fn check_write(key: &str) -> Result<(), LayoutError> {
    if key.len() > KEY_LIMIT {
        return Err(LayoutError::KeyTooLong);
    }
    if key.starts_with('/') {
        return Err(LayoutError::InvalidPath);
    }
    stored_name(key).map(drop)
}

pub(crate) fn object_key(stored: &str) -> String {
    match stored.strip_suffix(FOLDER_SUFFIX) {
        Some(body) => format!("{body}/"),
        None => stored.to_string(),
    }
}

pub(crate) fn object_directory(system_directory: &str, bucket: &str, key: &str) -> Result<String, LayoutError> {
    volume(bucket, system_directory)?;
    Ok(format!("{bucket}/{}", joinable(&stored_name(key)?)))
}
