
/// How a test server starts.
pub(crate) struct Setup {
    /// The pools of four drives each.
    pub pools: usize,
    /// Lines of the server config (`sub-system key=value ...`), set before the identity providers initialize.
    pub config_lines: Vec<String>,
    /// Serve the surfaces and the S3 front on a real loopback port (the server then is its own S3 endpoint, as it is booted).
    pub listen: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { pools: 1, config_lines: Vec::new(), listen: false }
    }
}
