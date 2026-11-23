
// ConnectionOptions is a structure containing options for connecting
// to a KMS.
#[derive(Debug, Clone, Default)]
pub struct ConnectionOptions {
    pub ca_dir: String, // Path to directory (or file) containing CA certificates
}
