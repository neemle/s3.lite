use s3lite_config::internal::config;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{BucketVersioningQueries, cfg, records};
use s3lite_service_core::cmd::hub_ports::HostPorts;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::reqinfo::ReqInfoPtr as _;
use s3lite_logger::internal::store::store::Store as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_crypto::internal::crypto::Type;
use s3lite_service_core::cmd::STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES;
use s3lite_service_core::cmd::STANDARD_EXCLUDE_COMPRESS_EXTENSIONS;
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use s3lite_service_core::internal::http as xhttp;
use s3lite_kernel::domain::kernel::wildcard;
use s3lite_kernel::domain::kernel::net;






// returns a slice of hosts by reading a slice of DNS records
pub fn get_hosts_slice(records: &[dns::SrvRecord]) -> Vec<String> {
    let mut hosts: Vec<String> = vec![String::new(); records.len()];
    for (i, record) in records.iter().enumerate() {
        // NOTE: Go does string(r.Port) (rune conversion); we use the decimal port.
        hosts[i] = net::join_host_port(&record.host, &record.port.as_ref().map_or_default(std::string::ToString::to_string));
    }
    hosts
}


// Disabling compression for encrypted enabled requests.
// Using compression and encryption together enables room for side channel attacks.
// Eliminate non-compressible objects by extensions/content-types.
pub fn is_compressible(config: HostPorts<'_>, header: &::http::HeaderMap, object: &str) -> bool {
    let compress = config.compress.snapshot().clone();

    !exclude_for_compression(header, object, &compress)
}

// Eliminate the non-compressible objects.
pub(crate) fn exclude_for_compression(header: &::http::HeaderMap, object: &str, cfg: &compress::Config) -> bool {
    let obj_str = object;
    let content_type = header
        .get(xhttp::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if !cfg.enabled {
        return true;
    }

    // SSE-C replication sends raw ciphertext without compression metadata.
    // Exclude new SSE-C data from compression; other modes follow allow_encryption.
    if crypto::SSEC.is_requested(header) || (crypto::requested(header) && !cfg.allow_encrypted) {
        return true;
    }

    // We strictly disable compression for standard extensions/content-types (`compressed`).
    if has_string_suffix_in_slice(obj_str, &STANDARD_EXCLUDE_COMPRESS_EXTENSIONS)
        || has_pattern(&STANDARD_EXCLUDE_COMPRESS_CONTENT_TYPES, content_type)
    {
        return true;
    }

    // Filter compression includes.
    if cfg.extensions.is_empty() && cfg.mime_types.is_empty() {
        // Nothing to filter, include everything.
        return false;
    }

    if !cfg.extensions.is_empty() && has_string_suffix_in_slice(obj_str, &cfg.extensions) {
        // Matched an extension to compress, do not exclude.
        return false;
    }

    if !cfg.mime_types.is_empty() && has_pattern(&cfg.mime_types, content_type) {
        // Matched an MIME type to compress, do not exclude.
        return false;
    }

    // Did not match any inclusion filters, exclude from compression.
    true
}

// Utility which returns if a string is present in the list.
// Comparison is case insensitive. Explicit short-circuit if
// the list contains the wildcard "*".
pub(crate) fn has_string_suffix_in_slice<S: AsRef<str>>(str: &str, list: &[S]) -> bool {
    let str = str.to_lowercase();
    for item in list.iter() {
        let item = item.as_ref();
        if item == "*" {
            return true;
        }

        if str.ends_with(&item.to_lowercase()) {
            return true;
        }
    }
    false
}

// Returns true if any of the given wildcard patterns match the matchStr.
pub(crate) fn has_pattern<S: AsRef<str>>(patterns: &[S], match_str: &str) -> bool {
    for pattern in patterns.iter() {
        let ok = wildcard::match_simple(pattern.as_ref(), match_str);
        if ok {
            return true;
        }
    }
    false
}


pub use s3lite_types::reloc::misc::{clean_metadata_keys, extract_e_tag};
