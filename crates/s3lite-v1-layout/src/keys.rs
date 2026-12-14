//! Name rules of volumes and paths, and the stored form of a folder object.

use s3lite_stored_model::LayoutError;

const FOLDER_SUFFIX: &str = "__XLDIR__";
const SEGMENT_LIMIT: usize = 255;

/// One name of a path: not empty, not a step, within the length limit.
pub(crate) fn segment(name: &str) -> Result<(), LayoutError> {
    if matches!(name, "" | "." | "..") || name.contains('/') {
        return Err(LayoutError::InvalidPath);
    }
    if name.chars().count() > SEGMENT_LIMIT {
        return Err(LayoutError::NameTooLong);
    }
    Ok(())
}

pub(crate) fn volume(name: &str) -> Result<(), LayoutError> {
    if name.len() < 3 || name.contains('/') {
        return Err(LayoutError::InvalidVolume);
    }
    segment(name)
}

pub(crate) fn stored_name(key: &str) -> Result<String, LayoutError> {
    let (body, suffix) = match key.strip_suffix('/') {
        Some(body) => (body, FOLDER_SUFFIX),
        None => (key, ""),
    };
    body.split('/').try_for_each(segment)?;
    let stored = format!("{body}{suffix}");
    stored.split('/').try_for_each(segment)?;
    Ok(stored)
}

pub(crate) fn object_key(stored: &str) -> String {
    match stored.strip_suffix(FOLDER_SUFFIX) {
        Some(body) => format!("{body}/"),
        None => stored.to_string(),
    }
}

pub(crate) fn object_directory(bucket: &str, key: &str) -> Result<String, LayoutError> {
    volume(bucket)?;
    Ok(format!("{bucket}/{}", stored_name(key)?))
}
