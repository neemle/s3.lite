use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::filter::Filter;

/// What a search request asks for.
pub(super) struct SearchParameters<'a> {
    pub(super) base: &'a str,
    pub(super) scope: i64,
    pub(super) filter: &'a Filter,
    pub(super) attributes: &'a [String],
}
