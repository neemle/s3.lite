use s3lite_kernel::domain::kernel::vendor::DEFAULT_VENDOR;
use serde::{Deserialize, Serialize};
use crate::logger::LogMask;
use crate::logger::constants::{LOG_KIND_APPLICATION, LOG_KIND_ERROR, LOG_KIND_EVENT, LOG_KIND_FATAL, LOG_KIND_INFO, LOG_KIND_SRV, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_APPLICATION, LOG_MASK_ERROR, LOG_MASK_EVENT, LOG_MASK_FATAL, LOG_MASK_INFO, LOG_MASK_SRV, LOG_MASK_WARNING};

/// LogKind specifies the kind of log (server or application) used by the log subscription API.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LogKind(pub String);

impl LogKind {
/// LogMask returns the mask based on the kind; any other kind (also LogKindAll) is LogMaskAll.
    pub fn log_mask(&self) -> LogMask {
        match self.0.as_str() {
            own if names_the_server(own, LOG_KIND_SRV.get()) => LOG_MASK_SRV,
            LOG_KIND_APPLICATION => LOG_MASK_APPLICATION,
            LOG_KIND_FATAL => LOG_MASK_FATAL,
            LOG_KIND_WARNING => LOG_MASK_WARNING,
            LOG_KIND_ERROR => LOG_MASK_ERROR,
            LOG_KIND_EVENT => LOG_MASK_EVENT,
            LOG_KIND_INFO => LOG_MASK_INFO,
            _ => LOG_MASK_ALL,
        }
    }

pub fn string(&self) -> String {
        self.0.clone()
    }
}

impl From<String> for LogKind {
    fn from(text: String) -> Self {
        LogKind(text)
    }
}

impl From<&str> for LogKind {
    fn from(text: &str) -> Self {
        LogKind(text.to_string())
    }
}

/// Whether `kind` names the server's own entries: the kind of the vendor name, or the name of the product itself, which does so
/// under every vendor name (the web console sends it).
fn names_the_server(kind: &str, vendor_kind: &str) -> bool {
    kind == vendor_kind || kind == DEFAULT_VENDOR.to_ascii_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_is_named_by_the_vendor_kind_and_by_the_product() {
        assert!(names_the_server("ACME", "ACME"));
        assert!(names_the_server("S3LITE", "ACME"));
        assert!(!names_the_server("OTHER", "ACME"));
        assert_eq!(LogKind::from("S3LITE").log_mask(), LOG_MASK_SRV);
    }
}
