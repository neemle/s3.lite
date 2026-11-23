use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ------------------------------------------------------------------------------------------------
// the directory
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub dn: String,
    pub attrs: Vec<(String, Vec<String>)>,
}

impl Entry {
pub fn new(dn: &str, attributes: &[(&str, &[&str])]) -> Entry {
        Entry { dn: dn.to_string(), attrs: attributes.iter().map(|(name, values)| (name.to_string(), values.iter().map(std::string::ToString::to_string).collect())).collect() }
    }

pub fn values(&self, name: &str) -> Vec<String> {
        self.attrs.iter().filter(|(attribute, _)| attribute.eq_ignore_ascii_case(name)).flat_map(|(_, values)| values.clone()).collect()
    }
}
