//! Integration tests of s3lite-gateway-ftp through its public API: the FTP driver and the SFTP handlers against an
//! in-memory S3 endpoint (`s3stub`), SSH authentication against a `GatewayEnv` double (`fixture`), and the moved
//! SFTP server / listener tests.
mod fixture;
mod ftp_driver;
mod ftp_server;
mod s3stub;
mod sftp_auth;
mod sftp_driver;
mod sftp_server;
mod sftp_shim;
