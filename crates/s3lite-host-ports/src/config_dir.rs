//! A directory the user pointed the server to (the configuration, the certificates).

/// ConfigDir - points to a user set directory.
#[derive(Clone, Default, Debug)]
pub struct ConfigDir {
    pub path: String,
}

impl ConfigDir {
    /// Get - returns current directory.
    pub fn get_value(&self) -> String {
        self.path.clone()
    }
}
