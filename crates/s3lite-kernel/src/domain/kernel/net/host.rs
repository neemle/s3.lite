use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::port::Port;
use crate::domain::kernel::net::port_host::{join_host_and_port, parse_host};

// ------------------------------------------------------------------------------------------------
// Host
// ------------------------------------------------------------------------------------------------

/// Host - holds network host IP/name and its port.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Host {
    pub name: String,
    pub port: Port,
    pub is_port_set: bool,
}

impl Host {
/// IsEmpty - returns whether Host is empty or not
    pub fn is_blank(&self) -> bool {
        self.name.is_empty()
    }

/// String - returns string representation of Host.
    pub fn string(&self) -> String {
        if !self.is_port_set {
            return self.name.clone();
        }
        join_host_and_port(&self.name, &self.port.string())
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

impl serde::Serialize for Host {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.string())
    }
}

impl<'de> serde::Deserialize<'de> for Host {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(Host::default());
        }
        parse_host(&text).map_err(serde::de::Error::custom)
    }
}
