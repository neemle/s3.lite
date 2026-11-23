use std::sync::{Arc, Mutex};

/// The trailer header map the hash reader reads the trailing checksum from once the body is consumed.
pub(crate) type Trailers = Arc<Mutex<http::HeaderMap>>;
