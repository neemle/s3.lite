//! An in-process LDAP server with a small in-memory directory (feature `ldap-server`): the independent BER codec, the server
//! (plain, ldaps and StartTLS), the standard test directory and the throw-away test PKI.
pub mod ber;
pub mod fake;
pub mod standard_directory;
pub mod tls;
