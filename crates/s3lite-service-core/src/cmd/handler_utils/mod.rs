//! PORT OF go-src/cmd/handler-utils.go (581 lines)

#![warn(unused_must_use)]

#[cfg(test)]
mod tests;

mod constants;
mod extract_metadata;
mod proxy_error;

pub use constants::{
    COPY_DIRECTIVE, REPLACE_DIRECTIVE, REPLICATION_TO_INTERNAL_HEADERS, SUPPORTED_HEADERS,
    USER_METADATA_KEY_PREFIXES,
};
pub use extract_metadata::{
    extract_metadata, extract_metadata_from_mime, extract_metadata_from_req,
    extract_replication_metadata_from_mime, extract_req_params, extract_resp_elements,
    get_request_header_or_query_value, get_resource, is_directive_copy, is_directive_replace,
    is_directive_valid, is_valid_location, trim_aws_chunked_content_encoding,
};
pub use proxy_error::proxy_request;

