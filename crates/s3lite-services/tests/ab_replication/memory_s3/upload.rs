use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Default)]
pub(super) struct Upload {
    pub(super) parts: BTreeMap<u32, Vec<u8>>,
    pub(super) content_type: String,
    pub(super) headers: Vec<(String, String)>,
}
