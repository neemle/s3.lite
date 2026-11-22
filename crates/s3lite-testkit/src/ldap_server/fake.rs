//! An in-process LDAP server (plain, ldaps and StartTLS) with a small in-memory directory behind it.
//! It decodes the client's requests with the independent codec of `ber.rs`, so the tests assert on what the
//! client really sent (bind credentials, search base, scope, decoded filter, attribute list, paging control).
use super::ber::{self, cat, int, oct, seq, tlv, El};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PAGING_OID: &str = "1.2.840.113556.1.4.319";
pub const START_TLS_OID: &str = "1.3.6.1.4.1.1466.20037";

// ------------------------------------------------------------------------------------------------
// filters
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
    Eq(String, String),
    Ge(String, String),
    Le(String, String),
    Approx(String, String),
    Present(String),
    /// attribute, parts as (tag, text): 0x80 initial, 0x81 any, 0x82 final
    Substr(String, Vec<(u8, String)>),
    /// matching rule, attribute, value, dnAttributes
    Ext(String, String, String, bool),
}

impl Filter {
    pub fn decode(element: &El) -> Filter {
        // primitive elements (present) carry text, not children
        let kids = if element.tag & 0x20 != 0 { element.kids() } else { Vec::new() };
        let pair = |kids: &[El]| (kids[0].text(), kids[1].text());
        match element.tag {
            0xa0 => Filter::And(kids.iter().map(Filter::decode).collect()),
            0xa1 => Filter::Or(kids.iter().map(Filter::decode).collect()),
            0xa2 => Filter::Not(Box::new(Filter::decode(&kids[0]))),
            0xa3 => Filter::Eq(pair(&kids).0, pair(&kids).1),
            0xa4 => Filter::Substr(kids[0].text(), kids[1].kids().iter().map(|part| (part.tag, part.text())).collect()),
            0xa5 => Filter::Ge(pair(&kids).0, pair(&kids).1),
            0xa6 => Filter::Le(pair(&kids).0, pair(&kids).1),
            0x87 => Filter::Present(element.text()),
            0xa8 => Filter::Approx(pair(&kids).0, pair(&kids).1),
            0xa9 => Filter::decode_extensible(&kids),
            tag => panic!("fake server: unknown filter tag {tag:#x}"),
        }
    }

    fn decode_extensible(kids: &[El]) -> Filter {
        let text_of = |tag: u8| kids.iter().find(|kid| kid.tag == tag).map(super::ber::El::text).unwrap_or_default();
        Filter::Ext(text_of(0x81), text_of(0x82), text_of(0x83), kids.iter().any(|kid| kid.tag == 0x84 && kid.content == [0xff]))
    }

    /// Does the entry match? Attribute names and values compare case-insensitively (like caseIgnoreMatch).
    pub fn matches(&self, entry: &Entry) -> bool {
        let values = |attribute: &str| entry.values(attribute);
        match self {
            Filter::And(filters) => filters.iter().all(|filter| filter.matches(entry)),
            Filter::Or(filters) => filters.iter().any(|filter| filter.matches(entry)),
            Filter::Not(filter) => !filter.matches(entry),
            Filter::Eq(attribute, wanted) | Filter::Approx(attribute, wanted) => values(attribute).iter().any(|value| value.eq_ignore_ascii_case(wanted)),
            Filter::Ge(attribute, wanted) => values(attribute).iter().any(|value| value.to_lowercase() >= wanted.to_lowercase()),
            Filter::Le(attribute, wanted) => values(attribute).iter().any(|value| value.to_lowercase() <= wanted.to_lowercase()),
            Filter::Present(attribute) => attribute.eq_ignore_ascii_case("objectclass") || !values(attribute).is_empty(),
            Filter::Substr(attribute, parts) => values(attribute).iter().any(|value| substr_match(&value.to_lowercase(), parts)),
            Filter::Ext(..) => false,
        }
    }
}

fn substr_match(value: &str, parts: &[(u8, String)]) -> bool {
    let mut rest = value;
    for (tag, part) in parts {
        let part = part.to_lowercase();
        match tag {
            0x80 => match rest.strip_prefix(&part) {
                Some(after) => rest = after,
                None => return false,
            },
            0x82 => return rest.ends_with(&part),
            _ => match rest.find(&part) {
                Some(index) => rest = &rest[index + part.len()..],
                None => return false,
            },
        }
    }
    true
}

impl std::fmt::Display for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |filters: &[Filter]| filters.iter().map(std::string::ToString::to_string).collect::<String>();
        match self {
            Filter::And(filters) => write!(f, "(&{})", list(filters)),
            Filter::Or(filters) => write!(f, "(|{})", list(filters)),
            Filter::Not(filter) => write!(f, "(!{filter})"),
            Filter::Eq(attribute, value) => write!(f, "({attribute}={value})"),
            Filter::Ge(attribute, value) => write!(f, "({attribute}>={value})"),
            Filter::Le(attribute, value) => write!(f, "({attribute}<={value})"),
            Filter::Approx(attribute, value) => write!(f, "({attribute}~={value})"),
            Filter::Present(attribute) => write!(f, "({attribute}=*)"),
            Filter::Substr(attribute, parts) => write!(f, "({attribute}={})", substring_pattern(parts)),
            Filter::Ext(rule, attribute, value, dn_attributes) => {
                let rule = if rule.is_empty() { String::new() } else { format!(":{rule}") };
                write!(f, "({attribute}{}{rule}:={value})", if *dn_attributes { ":dn" } else { "" })
            }
        }
    }
}

/// The pattern of a substring filter as the filter text shows it (`*` where a part is not anchored).
fn substring_pattern(parts: &[(u8, String)]) -> String {
    let mut pattern = String::new();
    if parts.first().is_none_or(|part| part.0 != 0x80) {
        pattern.push('*');
    }
    for (tag, part) in parts {
        pattern.push_str(part);
        if *tag != 0x82 {
            pattern.push('*');
        }
    }
    pattern
}

// ------------------------------------------------------------------------------------------------
// requests and responses
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Ctl {
    pub oid: String,
    pub critical: bool,
    pub value: Vec<u8>,
}

#[derive(Clone, Debug)]
pub enum Op {
    Bind { dn: String, pw: String },
    Search { base: String, scope: i64, filter: Filter, attrs: Vec<String> },
    Extended { oid: String },
    Unbind,
    Other(u8),
}

#[derive(Clone, Debug)]
pub struct Req {
    pub id: i64,
    pub op: Op,
    pub controls: Vec<Ctl>,
}

fn decode_controls(controls: &El) -> Vec<Ctl> {
    controls
        .kids()
        .iter()
        .map(|control| {
            let fields = control.kids();
            let critical = fields.iter().any(|field| field.tag == 0x01 && field.content == [0xff]);
            let value = fields.iter().skip(1).find(|field| field.tag == 0x04).map(|field| field.content.clone()).unwrap_or_default();
            Ctl { oid: fields[0].text(), critical, value }
        })
        .collect()
}

fn decode_operation(operation: &El) -> Op {
    let fields = operation.kids();
    match operation.tag {
        0x60 => Op::Bind { dn: fields[1].text(), pw: fields[2].text() },
        0x42 => Op::Unbind,
        0x63 => Op::Search {
            base: fields[0].text(),
            scope: fields[1].int(),
            filter: Filter::decode(&fields[6]),
            attrs: fields[7].kids().iter().map(super::ber::El::text).collect(),
        },
        0x77 => Op::Extended { oid: fields[0].text() },
        tag => Op::Other(tag),
    }
}

pub(crate) fn decode_req(frame: &[u8]) -> Req {
    let (top, _) = ber::parse(frame).expect("LDAPMessage");
    let kids = top.kids();
    let controls = kids.get(2).filter(|control| control.tag == 0xa0).map(decode_controls).unwrap_or_default();
    Req { id: kids[0].int(), op: decode_operation(&kids[1]), controls }
}

/// What a handler asks the connection loop to do.
pub enum Out {
    Frame(Vec<u8>),
    Sleep(Duration),
    /// Upgrade the connection to TLS (after the previous frames were written).
    StartTls,
    Close,
}

pub fn message(id: i64, op: Vec<u8>, controls: Vec<u8>) -> Vec<u8> {
    seq(&[int(0x02, id), op, controls])
}

pub fn result_op(tag: u8, code: i64, matched: &str, message: &str) -> Vec<u8> {
    tlv(tag, &cat(&[int(0x0a, code), oct(0x04, matched.as_bytes()), oct(0x04, message.as_bytes())]))
}

pub(crate) fn result(id: i64, tag: u8, code: i64, msg: &str) -> Out {
    Out::Frame(message(id, result_op(tag, code, "", msg), vec![]))
}

pub fn bind_result(id: i64, code: i64, message: &str) -> Out {
    result(id, 0x61, code, message)
}

pub fn done(id: i64, code: i64, message: &str) -> Out {
    result(id, 0x65, code, message)
}

pub fn entry(id: i64, dn: &str, attributes: &[(&str, Vec<&str>)]) -> Out {
    let encoded: Vec<Vec<u8>> = attributes
        .iter()
        .map(|(name, values)| seq(&[oct(0x04, name.as_bytes()), tlv(0x31, &cat(&values.iter().map(|value| oct(0x04, value.as_bytes())).collect::<Vec<_>>()))]))
        .collect();
    Out::Frame(message(id, tlv(0x64, &cat(&[oct(0x04, dn.as_bytes()), seq(&encoded)])), vec![]))
}

pub fn paging_control(cookie: &[u8]) -> Vec<u8> {
    let value = seq(&[int(0x02, 0), oct(0x04, cookie)]);
    tlv(0xa0, &seq(&[oct(0x04, PAGING_OID.as_bytes()), oct(0x04, &value)]))
}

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

/// The key under which DNs are compared: lower case, spaces around separators removed.
pub fn norm_dn(dn: &str) -> String {
    dn.split(',').map(|part| part.trim().to_lowercase()).collect::<Vec<_>>().join(",")
}

#[derive(Clone, Debug, Default)]
pub struct Dir {
    pub entries: Vec<Entry>,
    /// normalised bind DN -> password
    pub passwords: HashMap<String, String>,
    /// result code of an unauthenticated bind with a DN and empty password (None: accepted)
    pub unauth_bind_code: Option<i64>,
    /// (normalised search base, scope) -> result code, for searches that must fail
    pub search_errors: HashMap<(String, i64), i64>,
}

/// What a search request asks for.
struct SearchParameters<'a> {
    base: &'a str,
    scope: i64,
    filter: &'a Filter,
    attributes: &'a [String],
}

impl Dir {
    pub fn user(mut self, dn: &str, pw: &str) -> Dir {
        self.passwords.insert(norm_dn(dn), pw.to_string());
        self
    }
    /// Makes every search of `base` with `scope` end with `code`.
    pub fn fail_search(mut self, base: &str, scope: i64, code: i64) -> Dir {
        self.search_errors.insert((norm_dn(base), scope), code);
        self
    }
    pub fn with(mut self, entry: Entry) -> Dir {
        self.entries.push(entry);
        self
    }

    fn in_scope(&self, base: &str, scope: i64) -> Vec<&Entry> {
        let base = norm_dn(base);
        self.entries
            .iter()
            .filter(|entry| {
                let name = norm_dn(&entry.dn);
                match scope {
                    0 => name == base,
                    1 => name.split_once(',').is_some_and(|(_, parent)| parent == base),
                    _ => name == base || name.ends_with(&format!(",{base}")),
                }
            })
            .collect()
    }

    pub fn handle(&self, request: &Req) -> Vec<Out> {
        match &request.op {
            Op::Bind { dn, pw } => vec![self.bind(request.id, dn, pw)],
            Op::Search { base, scope, filter, attrs } => self.search(request, &SearchParameters { base, scope: *scope, filter, attributes: attrs }),
            Op::Extended { .. } => vec![result(request.id, 0x78, 2, "unsupported extended operation")],
            _ => vec![],
        }
    }

    fn bind(&self, id: i64, dn: &str, pw: &str) -> Out {
        if pw.is_empty() {
            return match (dn.is_empty(), self.unauth_bind_code) {
                (true, _) | (_, None) => bind_result(id, 0, ""),
                (_, Some(code)) => bind_result(id, code, "unauthenticated bind refused"),
            };
        }
        match self.passwords.get(&norm_dn(dn)) {
            Some(expected) if expected == pw => bind_result(id, 0, ""),
            _ => bind_result(id, 49, "invalid credentials"),
        }
    }

    fn search(&self, request: &Req, parameters: &SearchParameters<'_>) -> Vec<Out> {
        let SearchParameters { base, scope, filter, attributes } = *parameters;
        if let Some(code) = self.search_errors.get(&(norm_dn(base), scope)) {
            return vec![done(request.id, *code, "search failed")];
        }
        if scope == 0 && self.in_scope(base, 0).is_empty() {
            return vec![done(request.id, 32, "no such object")];
        }
        let hits: Vec<&Entry> = self.in_scope(base, scope).into_iter().filter(|entry| filter.matches(entry)).collect();
        let (page, control) = match request.controls.iter().find(|control| control.oid == PAGING_OID) {
            Some(control) => paged(&hits, &control.value),
            None => (hits.clone(), vec![]),
        };
        let mut out: Vec<Out> = page.iter().map(|hit| entry(request.id, &hit.dn, &select(hit, attributes))).collect();
        out.push(Out::Frame(message(request.id, result_op(0x65, 0, "", ""), control)));
        out
    }
}

fn select<'a>(entry: &'a Entry, attributes: &[String]) -> Vec<(&'a str, Vec<&'a str>)> {
    let want_all = attributes.is_empty() || attributes.iter().any(|attribute| attribute == "*");
    entry
        .attrs
        .iter()
        .filter(|(name, _)| want_all || attributes.iter().any(|attribute| attribute.eq_ignore_ascii_case(name)))
        .map(|(name, values)| (name.as_str(), values.iter().map(std::string::String::as_str).collect()))
        .collect()
}

// returns the page and the response control; the cookie is the decimal offset of the next page
fn paged<'a>(hits: &[&'a Entry], value: &[u8]) -> (Vec<&'a Entry>, Vec<u8>) {
    let (control, _) = ber::parse(value).expect("paging control value");
    let kids = control.kids();
    let size = kids[0].int() as usize;
    let offset: usize = kids[1].text().parse().unwrap_or(0);
    let end = if size == 0 { hits.len() } else { (offset + size).min(hits.len()) };
    let next = if end < hits.len() { end.to_string() } else { String::new() };
    (hits[offset.min(end)..end].to_vec(), paging_control(next.as_bytes()))
}

// ------------------------------------------------------------------------------------------------
// the server
// ------------------------------------------------------------------------------------------------

pub(crate) type Handler = Box<dyn FnMut(&Req) -> Vec<Out> + Send>;

pub struct Server {
    pub port: u16,
    log: Arc<Mutex<Vec<Req>>>,
    pub connections: Arc<Mutex<usize>>,
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<rustls::StreamOwned<rustls::ServerConnection, TcpStream>>),
}

impl Stream {
    fn tls(tcp: TcpStream, config: Arc<rustls::ServerConfig>) -> Stream {
        let connection = rustls::ServerConnection::new(config).unwrap();
        Stream::Tls(Box::new(rustls::StreamOwned::new(connection, tcp)))
    }
}

impl Read for Stream {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.read(bytes),
            Stream::Tls(stream) => stream.read(bytes),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(stream) => stream.write(bytes),
            Stream::Tls(stream) => stream.write(bytes),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(stream) => stream.flush(),
            Stream::Tls(stream) => stream.flush(),
        }
    }
}

impl Server {
    /// A plain server (StartTLS is possible when the handler answers with `Out::StartTls`).
    pub fn plain(handler: impl FnMut(&Req) -> Vec<Out> + Send + 'static) -> Server {
        Server::spawn(None, Box::new(handler), None)
    }

    /// A server that speaks TLS from the first byte (ldaps://).
    pub(crate) fn ldaps(handler: impl FnMut(&Req) -> Vec<Out> + Send + 'static) -> Server {
        Server::spawn(Some(super::tls::server_config()), Box::new(handler), None)
    }

    /// A plain server in front of a directory (Bind / Search answered from `dir`).
    pub fn dir(directory: Dir) -> Server {
        Server::plain(move |request| directory.handle(request))
    }

    /// A server that upgrades to TLS on the StartTLS request and then serves `dir`.
    pub fn dir_starttls(directory: Dir) -> Server {
        Server::plain(move |request| match &request.op {
            Op::Extended { oid } if oid == START_TLS_OID => vec![result(request.id, 0x78, 0, ""), Out::StartTls],
            _ => directory.handle(request),
        })
    }

    /// Like `dir`, but the listener is closed after `n` connections: later dials are refused.
    pub fn dir_limited(directory: Dir, connection_limit: usize) -> Server {
        Server::spawn(None, Box::new(move |request| directory.handle(request)), Some(connection_limit))
    }

    /// An ldaps server that only speaks TLS 1.2.
    pub fn dir_ldaps_tls12(directory: Dir) -> Server {
        Server::spawn(Some(super::tls::server_config_tls12()), Box::new(move |request| directory.handle(request)), None)
    }

    pub fn dir_ldaps(directory: Dir) -> Server {
        Server::ldaps(move |request| directory.handle(request))
    }

    /// A directory server on a fixed port; None when the port cannot be bound (privileged or taken).
    pub fn dir_on(port: u16, directory: Dir) -> Option<Server> {
        let listener = TcpListener::bind(("127.0.0.1", port)).ok()?;
        Some(Server::spawn_on(listener, None, Box::new(move |request| directory.handle(request)), None))
    }

    fn spawn(tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        Server::spawn_on(TcpListener::bind("127.0.0.1:0").unwrap(), tls, handler, limit)
    }

    fn spawn_on(listener: TcpListener, tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        let port = listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(Mutex::new(0usize));
        let acceptor = Acceptor { listener, tls, handler: Arc::new(Mutex::new(handler)), log: log.clone(), connections: connections.clone(), limit };
        std::thread::spawn(move || acceptor.run());
        Server { port, log, connections }
    }

    pub fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn url(&self) -> String {
        format!("ldap://127.0.0.1:{}", self.port)
    }

    pub fn requests(&self) -> Vec<Req> {
        self.log.lock().unwrap().clone()
    }

    pub fn searches(&self) -> Vec<Op> {
        self.requests().into_iter().map(|request| request.op).filter(|operation| matches!(operation, Op::Search { .. })).collect()
    }

    pub fn binds(&self) -> Vec<(String, String)> {
        self.requests()
            .into_iter()
            .filter_map(|request| match request.op {
                Op::Bind { dn, pw } => Some((dn, pw)),
                _ => None,
            })
            .collect()
    }
}

/// The accept loop of a server: one thread per connection, every request logged.
struct Acceptor {
    listener: TcpListener,
    tls: Option<Arc<rustls::ServerConfig>>,
    handler: Arc<Mutex<Handler>>,
    log: Arc<Mutex<Vec<Req>>>,
    connections: Arc<Mutex<usize>>,
    limit: Option<usize>,
}

impl Acceptor {
    fn run(self) {
        for connection in self.listener.incoming().flatten() {
            let accepted = {
                let mut count = self.connections.lock().unwrap();
                *count += 1;
                *count
            };
            let (handler, log, tls) = (self.handler.clone(), self.log.clone(), self.tls.clone());
            std::thread::spawn(move || serve(connection, tls, handler, log));
            if self.limit.is_some_and(|maximum| accepted >= maximum) {
                break; // dropping the listener refuses every later dial
            }
        }
    }
}

// Runs one out-action; false ends the connection.
fn perform(stream: &mut Option<Stream>, action: Out) -> bool {
    match action {
        Out::Frame(bytes) => stream.as_mut().is_some_and(|open| open.write_all(&bytes).and_then(|()| open.flush()).is_ok()),
        Out::Sleep(duration) => {
            std::thread::sleep(duration);
            true
        }
        Out::Close => false,
        Out::StartTls => match stream.take() {
            Some(Stream::Plain(tcp)) => {
                *stream = Some(Stream::tls(tcp, super::tls::server_config()));
                true
            }
            _ => false,
        },
    }
}

fn serve(tcp: TcpStream, tls: Option<Arc<rustls::ServerConfig>>, handler: Arc<Mutex<Handler>>, log: Arc<Mutex<Vec<Req>>>) {
    let mut stream = Some(match tls {
        Some(config) => Stream::tls(tcp, config),
        None => Stream::Plain(tcp),
    });
    loop {
        let Some(open) = stream.as_mut() else { return };
        let Ok(frame) = ber::read_frame(open) else { return };
        let request = decode_req(&frame);
        log.lock().unwrap().push(request.clone());
        let outs = (handler.lock().unwrap())(&request);
        for action in outs {
            if !perform(&mut stream, action) {
                return;
            }
        }
        if matches!(request.op, Op::Unbind) {
            return;
        }
    }
}
