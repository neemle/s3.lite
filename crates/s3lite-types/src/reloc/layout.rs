//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct poolDisksLayout {
    pub cmdline: String,
    pub layout: Vec<Vec<String>>,
}

#[derive(Debug, Clone, Default)]
pub struct disksLayout {
    pub legacy: bool,
    pub pools: Vec<poolDisksLayout>,
}

#[derive(Debug, Clone, Default)]
pub struct serverCtxt {
    pub JSON: bool,
    pub Quiet: bool,
    pub Anonymous: bool,
    pub StrictS3Compat: bool,
    pub Addr: String,
    pub ConsoleAddr: String,
    /// The address of the management APIs (admin, KMS) when they have a listener of their own.
    pub AdminAddr: String,
    pub ConfigDir: String,
    pub CertsDir: String,
    pub configDirSet: bool,
    pub certsDirSet: bool,
    pub Interface: String,

    pub RootUser: String,
    pub RootPwd: String,

    pub FTP: Vec<String>,
    pub SFTP: Vec<String>,

    pub MemLimit: u64,

    pub UserTimeout: Duration,
    pub IdleTimeout: Duration,
    pub ReadHeaderTimeout: Duration,
    pub MaxIdleConnsPerHost: isize,

    pub SendBufSize: isize,
    pub RecvBufSize: isize,
    pub CrossDomainXML: String,
    // The layout of disks as interpreted
    pub Layout: disksLayout,
}
