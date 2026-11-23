use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PAGING_OID: &str = "1.2.840.113556.1.4.319";

pub const START_TLS_OID: &str = "1.3.6.1.4.1.1466.20037";
