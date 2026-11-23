use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port::Port;

impl From<Port> for u16 {
    fn from(port: Port) -> Self {
        port.0
    }
}
