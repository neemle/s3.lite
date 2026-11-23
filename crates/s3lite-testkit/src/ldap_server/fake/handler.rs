use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::req::Req;
use crate::ldap_server::fake::out::Out;

// ------------------------------------------------------------------------------------------------
// the server
// ------------------------------------------------------------------------------------------------

pub(crate) type Handler = Box<dyn FnMut(&Req) -> Vec<Out> + Send>;
