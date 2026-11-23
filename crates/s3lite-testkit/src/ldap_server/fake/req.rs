use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::ctl::Ctl;
use crate::ldap_server::fake::op::Op;

#[derive(Clone, Debug)]
pub struct Req {
    pub id: i64,
    pub op: Op,
    pub controls: Vec<Ctl>,
}
