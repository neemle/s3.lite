use crate::cmd::*;
use std::sync::Arc;
use std::collections::HashMap;
use crate::cmd::storage_rest_server::StorageRESTServer;

/// The drives of this node by their path prefix.
pub(crate) struct StorageHttp {
    pub servers: HashMap<String, Arc<StorageRESTServer>>,
}

impl StorageHttp {
/// The drive and the call a path names: `<prefix>/<drive path>/v63/<method>`.
    pub(super) fn resolve(&self, path: &str) -> Option<(&Arc<StorageRESTServer>, String)> {
        self.servers.iter().find_map(|(drive, server)| {
            let call = path.strip_prefix(drive.as_str())?.strip_prefix(&format!("/{STORAGE_REST_VERSION}"))?;
            Some((server, call.to_string()))
        })
    }
}
