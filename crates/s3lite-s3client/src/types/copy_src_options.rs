
/// CopySrcOptions: what a server-side copy needs to know about its source besides the name: the version to copy.
#[derive(Debug, Clone, Default)]
pub struct CopySrcOptions {
    pub version_id: String,
}
