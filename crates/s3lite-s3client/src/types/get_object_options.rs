use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use crate::pkg::credentials::Credentials;
use crate::header::Header;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use std::collections::HashMap;
use crate::pkg::encrypt::ServerSide;
use crate::transport::{IntoClientTransport, TransportHandle};
use crate::types::advanced_get_options::AdvancedGetOptions;

// ---------------------------------------------------------------------------------------------
// Request options

/// GetObjectOptions are used to specify additional headers or options during GET requests.
/// (StatObjectOptions is an alias, as in Go.)
#[derive(Debug, Clone, Default)]
pub struct GetObjectOptions {
    pub headers: HashMap<String, String>,
    pub server_side_encryption: Option<ServerSide>,
    pub version_id: String,
    pub part_number: i32,
    // To be not used by external applications
    pub internal: AdvancedGetOptions,
}

impl GetObjectOptions {
/// Header returns the http.Header representation of the GET options.
    pub fn header(&self) -> HashMap<String, Vec<String>> {
        let mut headers: HashMap<String, Vec<String>> = HashMap::new();
        for (k, value) in self.headers.iter() {
            headers.entry(k.clone()).or_default().push(value.clone());
        }
        if let Some(sse) = &self.server_side_encryption {
            sse.marshal_to(|k, value| {
                headers.entry(k.to_string()).or_default().push(value.to_string());
            });
        }
        headers
    }

/// Set adds a key value pair to the options. The
    /// key-value pair will be part of the HTTP GET request
    /// headers.
    pub fn set(&mut self, key: &str, value: &str) {
        self.headers.insert(key.to_string(), value.to_string());
    }

/// SetMatchETag - set match etag.
    pub fn set_match_e_tag(&mut self, etag: &str) -> Result<()> {
        self.set("If-Match", &format!("\"{etag}\""));
        Ok(())
    }
}
