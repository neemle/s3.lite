pub mod sftp;

// Private seam: the moved stems keep their `crate::pkg::..` paths.
pub(crate) use s3lite_kernel::domain::kernel::mimedb;
pub(crate) use s3lite_ldap::pkg::ldap;
