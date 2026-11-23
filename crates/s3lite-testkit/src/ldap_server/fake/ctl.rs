use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

// ------------------------------------------------------------------------------------------------
// requests and responses
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Ctl {
    pub oid: String,
    pub critical: bool,
    pub value: Vec<u8>,
}
