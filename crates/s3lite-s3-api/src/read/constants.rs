
/// The response parameters of a presigned GET/HEAD that override stored headers (`response-content-type`, ...).
pub(super) const RESPONSE_OVERRIDES: [(&str, &str); 6] = [
    ("response-expires", "Expires"),
    ("response-content-type", "Content-Type"),
    ("response-cache-control", "Cache-Control"),
    ("response-content-encoding", "Content-Encoding"),
    ("response-content-language", "Content-Language"),
    ("response-content-disposition", "Content-Disposition"),
];
