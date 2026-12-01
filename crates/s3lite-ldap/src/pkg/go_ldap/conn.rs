use anyhow::Result;
use std::sync::Arc;
use std::time::Duration;
use std::io::Write;
use crate::pkg::go_ldap::constants_scope::{APPLICATION_BIND_REQUEST, APPLICATION_BIND_RESPONSE, APPLICATION_EXTENDED_REQUEST, APPLICATION_SEARCH_REQUEST, APPLICATION_SEARCH_RESULT_ENTRY, APPLICATION_UNBIND_REQUEST, CONTROL_TYPE_PAGING, ERROR_EMPTY_PASSWORD, ERROR_NETWORK, ERROR_UNEXPECTED_RESPONSE, START_TLSOID};
use crate::pkg::go_ldap::constants_application::{APPLICATION_EXTENDED_RESPONSE, TAG_ENUMERATED, TAG_INTEGER, TAG_OCTET_STRING, TAG_SEQUENCE};
use crate::pkg::go_ldap::new_error;
use crate::pkg::go_ldap::tls_dial::{insecure_tls_config, take_plain, tls_wrap};
use crate::pkg::go_ldap::decode_enc::{absorb_search_message, compile_filter, concat, decode_controls, enc_bool, enc_int, enc_octets, encode_controls, paging_cookie, read_frame_from, request_controls, tlv};
use crate::pkg::go_ldap::SearchRequest;
use crate::pkg::go_ldap::EntryAttribute;
use crate::pkg::go_ldap::Entry;
use crate::pkg::go_ldap::SearchResult;
use crate::pkg::go_ldap::conn_stream::ConnStream;
use crate::pkg::go_ldap::ldap_result::LDAPResult;
use crate::pkg::go_ldap::message::Message;
use crate::pkg::go_ldap::request_control::RequestControl;
use crate::pkg::go_ldap::response_control::ResponseControl;
use crate::pkg::go_ldap::elem::Elem;

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;

/// Conn - an LDAP connection (synchronous; BER over TCP / rustls, see `part_03_dial_url.rs`).
#[derive(Default)]
pub struct Conn {
    pub(super) stream: Option<ConnStream>,
    pub(super) msg_id: i32,
    pub(super) host: String,
    pub(super) insecure_skip_verify: bool,
    pub(super) is_tls: bool,
    pub(super) timeout: Duration,
}

impl std::fmt::Debug for Conn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conn").field("host", &self.host).field("isTLS", &self.is_tls).field("open", &self.stream.is_some()).finish()
    }
}

impl Conn {
    #[cfg(test)]
    pub(crate) fn with_test_stream(stream: impl std::io::Read + Write + Send + Sync + 'static) -> Self {
        let socket = super::conn_stream::Socket::InMemory(Box::new(stream));
        Self { stream: Some(ConnStream::Plain(socket)), ..Default::default() }
    }

pub(super) fn stream(&mut self) -> Result<&mut ConnStream> {
        self.stream.as_mut().ok_or_else(|| new_error(ERROR_NETWORK, "ldap: connection closed"))
    }

pub(crate) fn next_id(&mut self) -> i32 {
        self.msg_id = if self.msg_id >= i32::MAX - 1 { 1 } else { self.msg_id + 1 };
        self.msg_id
    }

fn apply_timeout(&mut self) {
        let timeout = if self.timeout.is_zero() { None } else { Some(self.timeout) };
        if let Some(tcp) = self.stream.as_ref().and_then(ConnStream::tcp) {
            let _ = tcp.set_read_timeout(timeout);
            let _ = tcp.set_write_timeout(timeout);
        }
    }

fn send(&mut self, id: i32, op: Vec<u8>, controls: &[(String, bool, Option<Vec<u8>>)]) -> Result<()> {
        let message = tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, id as i64), op, encode_controls(controls)]));
        self.apply_timeout();
        let stream = self.stream()?;
        let result = stream.write_all(&message).and_then(|_| stream.flush());
        result.map_err(|error| new_error(ERROR_NETWORK, format!("ldap: could not send message: {}", error)))
    }

// readFrame - reads one whole LDAPMessage from the stream: the content of its sequence.
    fn read_frame(&mut self) -> Result<Vec<u8>> {
        self.apply_timeout();
        self.stream().and_then(read_frame_from)
    }

fn read_message(&mut self) -> Result<Message> {
        let content = self.read_frame()?;
        let k = Elem { tag: TAG_SEQUENCE, content: &content }.children()?;
        if k.len() < 2 {
            return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: malformed LDAPMessage"));
        }
        let controls = match k.get(2) {
            Some(element) if element.tag == 0xa0 => decode_controls(element)?,
            _ => Vec::new(),
        };
        Ok(Message { id: k[0].int()? as i32, op_tag: k[1].tag, op_content: k[1].content.to_vec(), controls })
    }

// roundTrip for single-response operations (bind, extended).
    pub(super) fn expect(&mut self, id: i32, tag: u8) -> Result<Message> {
        loop {
            let message = self.read_message()?;
            if message.id != id {
                continue; // stale / unsolicited
            }
            if message.op_tag != tag {
                return Err(new_error(ERROR_UNEXPECTED_RESPONSE, format!("ldap: unexpected response op 0x{:02x}", message.op_tag)));
            }
            return Ok(message);
        }
    }

/// SetTimeout sets the time after a request is sent that a MessageTimeout triggers.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
        self.apply_timeout();
    }

/// Close closes the connection (sends an UnbindRequest on a best-effort basis).
    pub fn close(&mut self) -> Result<()> {
        if self.stream.is_some() {
            let id = self.next_id();
            let _ = self.send(id, tlv(APPLICATION_UNBIND_REQUEST, &[]), &[]);
            if let Some(ConnStream::Tls(stream)) = self.stream.as_mut() {
                stream.conn.send_close_notify();
                let _ = stream.conn.write_tls(&mut stream.sock);
            }
        }
        if let Some(stream) = self.stream.take()
            && let Some(tcp) = stream.tcp()
        {
            let _ = tcp.shutdown(std::net::Shutdown::Both);
        }
        Ok(())
    }

/// IsClosing returns whether or not we're currently closing.
    pub fn is_closing(&self) -> bool {
        self.stream.is_none()
    }

/// StartTLS sends the command to start a TLS session and then creates a new TLS Client.
    pub fn start_tls(&mut self, config: Arc<rustls::ClientConfig>) -> Result<()> {
        if self.is_tls {
            return Err(new_error(ERROR_NETWORK, "ldap: already encrypted"));
        }
        let id = self.next_id();
        self.send(id, tlv(APPLICATION_EXTENDED_REQUEST, &enc_octets(0x80, START_TLSOID.as_bytes())), &[])?;
        let message = self.expect(id, APPLICATION_EXTENDED_RESPONSE)?;
        let res = LDAPResult::parse(&Elem { tag: message.op_tag, content: &message.op_content })?;
        res.check()?;
        let cfg = if self.insecure_skip_verify { insecure_tls_config() } else { config };
        // no stream, or one that is encrypted already, cannot be here: the exchange above went over the plain one
        let host = self.host.clone();
        self.stream = Some(take_plain(self.stream.take()).and_then(|tcp| tls_wrap(tcp, &host, cfg))?);
        self.is_tls = true;
        Ok(())
    }

fn bind_simple(&mut self, username: &str, password: &str) -> Result<()> {
        let id = self.next_id();
        let op = tlv(
            APPLICATION_BIND_REQUEST,
            &concat(&[enc_int(TAG_INTEGER, 3), enc_octets(TAG_OCTET_STRING, username.as_bytes()), enc_octets(0x80, password.as_bytes())]),
        );
        self.send(id, op, &[])?;
        let message = self.expect(id, APPLICATION_BIND_RESPONSE)?;
        LDAPResult::parse(&Elem { tag: message.op_tag, content: &message.op_content })?.check()
    }

/// Bind performs a simple bind operation (username is a DN).
    pub fn bind(&mut self, username: &str, password: &str) -> Result<()> {
        if password.is_empty() {
            return Err(new_error(ERROR_EMPTY_PASSWORD, "empty password not allowed by the client"));
        }
        self.bind_simple(username, password)
    }

/// UnauthenticatedBind binds with an empty password.
    pub fn unauthenticated_bind(&mut self, username: &str) -> Result<()> {
        self.bind_simple(username, "")
    }

fn encode_search(request: &SearchRequest) -> Result<Vec<u8>> {
        let attrs: Vec<Vec<u8>> = request.attributes.iter().map(|attribute| enc_octets(TAG_OCTET_STRING, attribute.as_bytes())).collect();
        Ok(tlv(
            APPLICATION_SEARCH_REQUEST,
            &concat(&[
                enc_octets(TAG_OCTET_STRING, request.base_dn.as_bytes()),
                enc_int(TAG_ENUMERATED, request.scope as i64),
                enc_int(TAG_ENUMERATED, request.deref_aliases as i64),
                enc_int(TAG_INTEGER, request.size_limit as i64),
                enc_int(TAG_INTEGER, request.time_limit as i64),
                enc_bool(request.types_only),
                compile_filter(&request.filter)?,
                tlv(TAG_SEQUENCE, &concat(&attrs)),
            ]),
        ))
    }

pub(super) fn decode_entry(content: &[u8]) -> Result<Entry> {
        let k = Elem { tag: APPLICATION_SEARCH_RESULT_ENTRY, content }.children()?;
        if k.len() < 2 {
            return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: malformed SearchResultEntry"));
        }
        let mut entry = Entry { dn: k[0].string(), attributes: Vec::new() };
        for attribute in k[1].children()? {
            let f = attribute.children()?;
            if f.len() < 2 {
                continue;
            }
            let vals = f[1].children()?;
            entry.attributes.push(EntryAttribute {
                name: f[0].string(),
                values: vals.iter().map(super::Elem::string).collect(),
                byte_values: vals.iter().map(|value| value.content.to_vec()).collect(),
            });
        }
        Ok(entry)
    }

// search - one search round trip; returns the accumulated result and the response controls.
    fn search(&mut self, request: &SearchRequest, extra: &[RequestControl]) -> Result<(SearchResult, Vec<ResponseControl>)> {
        let controls = request_controls(request, extra);
        let op = Self::encode_search(request)?;
        let id = self.next_id();
        self.send(id, op, &controls)?;
        let mut result = SearchResult::default();
        loop {
            let message = self.read_message()?;
            if message.id != id {
                continue;
            }
            if let Some(ctls) = absorb_search_message(&mut result, message)? {
                return Ok((result, ctls));
            }
        }
    }

/// Search performs the given search request.
    pub fn search_entries(&mut self, search_request: &SearchRequest) -> Result<SearchResult> {
        self.search(search_request, &[]).map(|response| response.0)
    }

/// SearchWithPaging accumulates entries, referrals and response controls from all pages.
    pub fn search_with_paging(&mut self, search_request: &SearchRequest, paging_size: u32) -> Result<SearchResult> {
        let mut all = SearchResult::default();
        let mut cookie: Vec<u8> = Vec::new();
        loop {
            let value = tlv(TAG_SEQUENCE, &concat(&[enc_int(TAG_INTEGER, paging_size as i64), enc_octets(TAG_OCTET_STRING, &cookie)]));
            let (page, ctls) = self.search(search_request, &[(CONTROL_TYPE_PAGING.to_string(), false, Some(value))])?;
            all.entries.extend(page.entries);
            all.referrals.extend(page.referrals);
            all.controls.extend(page.controls);
            match paging_cookie(&ctls)? {
                Some(value) if !value.is_empty() => cookie = value,
                _ => return Ok(all),
            }
        }
    }
}
