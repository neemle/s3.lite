use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::filter::Filter;

#[derive(Clone, Debug)]
pub enum Op {
    Bind { dn: String, pw: String },
    Search { base: String, scope: i64, filter: Filter, attrs: Vec<String> },
    Extended { oid: String },
    Unbind,
    Other(u8),
}
