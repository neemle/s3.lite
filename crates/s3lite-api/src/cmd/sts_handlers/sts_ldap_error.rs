
// STS LDAP failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub(crate) enum StsLdapError {
    /// One message for unknown users and wrong passwords. The console tries
    /// the built-in login (root, access keys) only when the LDAP error says
    /// "not found", so the message keeps those words.
    #[error("LDAP authentication failed: user not found or invalid password")]
    AuthenticationFailed,
}
