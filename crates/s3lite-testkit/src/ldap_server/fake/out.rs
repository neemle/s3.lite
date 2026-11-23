use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What a handler asks the connection loop to do.
pub enum Out {
    Frame(Vec<u8>),
    Sleep(Duration),
    /// Upgrade the connection to TLS (after the previous frames were written).
    StartTls,
    Close,
}
