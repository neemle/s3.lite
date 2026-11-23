use crate::header::Header;
use crate::pkg::encrypt::ServerSide;

/// PutObjectPartOptions contains options for PutObjectPart API
#[derive(Default)]
pub struct PutObjectPartOptions {
    pub md5_base64: String,
    pub sha256_hex: String,
    pub sse: Option<ServerSide>,
    pub custom_header: Header,
    pub trailer: Header,
    pub disable_content_sha256: bool,
}
