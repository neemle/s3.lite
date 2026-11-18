//! Crate-private shorthand shared by the module files (the ldap subset of the former monolith prelude).
pub use anyhow::anyhow;
pub use std::collections::HashMap;
pub use std::sync::Arc;
pub use std::time::Duration;
pub type Result<T> = std::result::Result<T, anyhow::Error>;
