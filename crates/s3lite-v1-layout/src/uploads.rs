//! Names of unfinished uploads and the upload ids clients are given. Nothing here refuses a key or a name: the server
//! judges those where a request comes in.

use crate::uuid_text;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_stored_model::LayoutError;
use sha2::{Digest, Sha256};

/// Length of the hyphenated text of a UUID.
const ID_LENGTH: usize = 36;

pub(crate) fn name(upload: [u8; 16], started_ns: i64) -> String {
    format!("{}x{started_ns}", uuid_text::write(upload))
}

/// Of a name `<uuid>x<nanoseconds>`: the UUID hyphenated in any letter case, the time positive and spelled as a writer
/// spells it.
pub(crate) fn started_ns(name: &str) -> Option<i64> {
    let (id, rest) = name.split_at_checked(ID_LENGTH)?;
    let digits = rest.strip_prefix('x')?;
    uuid_text::any_form(id)?;
    let started = digits.parse::<i64>().ok()?;
    (started > 0 && started.to_string() == digits).then_some(started)
}

pub(crate) fn older_started_ns(name: &str) -> Option<i64> {
    let decoded = URL_SAFE_NO_PAD.decode(name).ok()?;
    let text = String::from_utf8_lossy(&decoded);
    let (_, started) = text.split_once('x')?;
    started.parse().ok()
}

pub(crate) fn set_directory(bucket: &str, key: &str) -> String {
    hex::encode(Sha256::digest(path_join(&[bucket, key]).as_bytes()))
}

pub(crate) fn directory(bucket: &str, key: &str, upload_name: &str) -> String {
    path_join(&[&set_directory(bucket, key), upload_name])
}

pub(crate) fn client_id(deployment: &str, upload_name: &str) -> String {
    URL_SAFE_NO_PAD.encode(format!("{deployment}.{upload_name}"))
}

/// What follows the first `.` of the decoded id; bytes that are no text read as replacement characters.
pub(crate) fn name_of(client_id: &str) -> Result<Option<String>, LayoutError> {
    let decoded = URL_SAFE_NO_PAD
        .decode(client_id)
        .map_err(|_| LayoutError::MalformedUploadId)?;
    let text = String::from_utf8_lossy(&decoded);
    Ok(text.split_once('.').map(|(_, name)| name.to_string()))
}
