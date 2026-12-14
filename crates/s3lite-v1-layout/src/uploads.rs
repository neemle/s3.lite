//! Names of unfinished uploads and the upload ids clients are given.

use crate::{keys, uuid_text};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use s3lite_stored_model::LayoutError;
use sha2::{Digest, Sha256};

pub(crate) fn name(upload: [u8; 16], started_ns: u64) -> String {
    format!("{}x{started_ns}", uuid_text::write(upload))
}

/// A number as a writer spells it: digits without a leading zero.
fn decimal(text: &str) -> Option<u64> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits || (text.len() > 1 && text.starts_with('0')) {
        return None;
    }
    text.parse().ok()
}

fn written_start(name: &str) -> Option<u64> {
    let (id, started) = name.split_once('x')?;
    uuid_text::read(id)?;
    decimal(started)
}

/// The older kind of name is the base64url text of something ending in `x` and the start time.
fn older_start(name: &str) -> Option<u64> {
    let text = String::from_utf8(URL_SAFE_NO_PAD.decode(name).ok()?).ok()?;
    decimal(text.split_once('x')?.1)
}

pub(crate) fn started_ns(name: &str) -> Option<u64> {
    written_start(name).or_else(|| older_start(name))
}

/// The directory of an upload below the one all uploads are kept in.
pub(crate) fn below_multipart(
    system_directory: &str,
    bucket: &str,
    key: &str,
    upload_name: &str,
) -> Result<String, LayoutError> {
    if key.ends_with('/') {
        return Err(LayoutError::InvalidPath);
    }
    keys::check_write(key)?;
    let object = keys::object_directory(system_directory, bucket, key)?;
    keys::plain_segment(upload_name)?;
    let hash = hex::encode(Sha256::digest(object.as_bytes()));
    Ok(format!("{hash}/{upload_name}"))
}

pub(crate) fn client_id(deployment: &str, upload_name: &str) -> Result<String, LayoutError> {
    keys::plain_segment(upload_name)?;
    Ok(URL_SAFE_NO_PAD.encode(format!("{deployment}.{upload_name}")))
}

/// What follows the first `.` of the decoded id, or the id itself when it has none.
pub(crate) fn name_of(client_id: &str) -> Result<String, LayoutError> {
    let decoded = URL_SAFE_NO_PAD.decode(client_id);
    let decoded = decoded.map_err(|_| LayoutError::MalformedUploadId)?;
    let upload_name = match decoded.iter().position(|byte| *byte == b'.') {
        Some(dot) => std::str::from_utf8(&decoded[dot + 1..]).map_err(|_| LayoutError::InvalidPath)?,
        None => client_id,
    };
    keys::plain_segment(upload_name)?;
    Ok(upload_name.to_string())
}
