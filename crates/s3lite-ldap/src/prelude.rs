//! Crate-private shorthand shared by the module files (the ldap subset of the former monolith prelude).
pub type Result<T> = std::result::Result<T, anyhow::Error>;
