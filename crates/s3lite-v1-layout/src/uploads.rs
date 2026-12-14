//! Names of unfinished uploads and the upload ids clients are given.

use crate::{keys, uuid_text};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use s3lite_stored_model::{DeploymentId, LayoutError};
use sha2::{Digest, Sha256};

pub(crate) fn name(upload: [u8; 16], started_ns: u64) -> String {
    format!("{}x{started_ns}", uuid_text::write(upload))
}

pub(crate) fn started_ns(name: &str) -> Option<u64> {
    let (id, started) = name.split_once('x')?;
    uuid_text::read(id)?;
    if !started.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    started.parse().ok()
}

/// The directory of an upload below the one all uploads are kept in.
pub(crate) fn below_multipart(bucket: &str, key: &str, upload_name: &str) -> Result<String, LayoutError> {
    let object = keys::object_directory(bucket, key)?;
    keys::segment(upload_name)?;
    let hash = hex::encode(Sha256::digest(object.as_bytes()));
    Ok(format!("{hash}/{upload_name}"))
}

pub(crate) fn client_id(deployment: DeploymentId, upload_name: &str) -> Result<String, LayoutError> {
    keys::segment(upload_name)?;
    let joined = format!("{}.{upload_name}", uuid_text::write(deployment.0));
    Ok(URL_SAFE_NO_PAD.encode(joined))
}

/// The upload name a client id carries, when it decodes to the form ids are made of.
fn carried(client_id: &str) -> Option<String> {
    let decoded = String::from_utf8(URL_SAFE_NO_PAD.decode(client_id).ok()?).ok()?;
    let (deployment, upload_name) = decoded.split_once('.')?;
    uuid_text::read(deployment)?;
    started_ns(upload_name)?;
    Some(upload_name.to_string())
}

/// An id of another form is the directory name itself, so it has to be one clean name.
pub(crate) fn name_of(client_id: &str) -> Result<String, LayoutError> {
    if let Some(upload_name) = carried(client_id) {
        return Ok(upload_name);
    }
    keys::segment(client_id)?;
    Ok(client_id.to_string())
}
