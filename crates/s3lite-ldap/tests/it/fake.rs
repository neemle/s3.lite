//! An in-process LDAP server (plain, ldaps and StartTLS) with a small in-memory directory behind it.
//! It decodes the client's requests with the independent codec of `ber.rs`, so the tests assert on what the
//! client really sent (bind credentials, search base, scope, decoded filter, attribute list, paging control).
use crate::ber::{self, cat, int, oct, seq, tlv, El};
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
        let k = if element.tag & 0x20 != 0 { element.kids() } else { Vec::new() };
        let pair = |k: &[El]| (k[0].text(), k[1].text());
        match element.tag {
            0xa0 => Filter::And(k.iter().map(Filter::decode).collect()),
            0xa1 => Filter::Or(k.iter().map(Filter::decode).collect()),
            0xa2 => Filter::Not(Box::new(Filter::decode(&k[0]))),
            0xa3 => Filter::Eq(pair(&k).0, pair(&k).1),
            0xa4 => Filter::Substr(k[0].text(), k[1].kids().iter().map(|kid| (kid.tag, kid.text())).collect()),
            0xa5 => Filter::Ge(pair(&k).0, pair(&k).1),
            0xa6 => Filter::Le(pair(&k).0, pair(&k).1),
            0x87 => Filter::Present(element.text()),
            0xa8 => Filter::Approx(pair(&k).0, pair(&k).1),
            0xa9 => {
                let get = |tag: u8| k.iter().find(|x| x.tag == tag).map(super::ber::El::text).unwrap_or_default();
                Filter::Ext(get(0x81), get(0x82), get(0x83), k.iter().any(|x| x.tag == 0x84 && x.content == [0xff]))
            }
            tag => panic!("fake server: unknown filter tag {:#x}", tag),
        }
    }

    /// Does the entry match? Attribute names and values compare case-insensitively (like caseIgnoreMatch).
    pub fn matches(&self, entry: &Entry) -> bool {
        let vals = |attr: &str| entry.values(attr);
        match self {
            Filter::And(f) => f.iter().all(|x| x.matches(entry)),
            Filter::Or(f) => f.iter().any(|x| x.matches(entry)),
            Filter::Not(f) => !f.matches(entry),
            Filter::Eq(attr, value) | Filter::Approx(attr, value) => vals(attr).iter().any(|x| x.eq_ignore_ascii_case(value)),
            Filter::Ge(attr, value) => vals(attr).iter().any(|x| x.to_lowercase() >= value.to_lowercase()),
            Filter::Le(attr, value) => vals(attr).iter().any(|x| x.to_lowercase() <= value.to_lowercase()),
            Filter::Present(attr) => attr.eq_ignore_ascii_case("objectclass") || !vals(attr).is_empty(),
            Filter::Substr(attr, parts) => vals(attr).iter().any(|x| substr_match(&x.to_lowercase(), parts)),
            Filter::Ext(..) => false,
        }
    }
}

fn substr_match(subject: &str, parts: &[(u8, String)]) -> bool {
    let mut rest = subject;
    for (tag, part) in parts {
        let part = part.to_lowercase();
        match tag {
            0x80 => match rest.strip_prefix(&part) {
                Some(tail) => rest = tail,
                None => return false,
            },
            0x82 => return rest.ends_with(&part),
            _ => match rest.find(&part) {
                Some(i) => rest = &rest[i + part.len()..],
                None => return false,
            },
        }
    }
    true
}

impl std::fmt::Display for Filter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |fs: &[Filter]| fs.iter().map(std::string::ToString::to_string).collect::<String>();
        match self {
            Filter::And(x) => write!(f, "(&{})", list(x)),
            Filter::Or(x) => write!(f, "(|{})", list(x)),
            Filter::Not(x) => write!(f, "(!{})", x),
            Filter::Eq(attr, value) => write!(f, "({}={})", attr, value),
            Filter::Ge(attr, value) => write!(f, "({}>={})", attr, value),
            Filter::Le(attr, value) => write!(f, "({}<={})", attr, value),
            Filter::Approx(attr, value) => write!(f, "({}~={})", attr, value),
            Filter::Present(attr) => write!(f, "({}=*)", attr),
            Filter::Substr(attr, parts) => {
                let mut rendered = String::new();
                if parts.first().is_none_or(|part| part.0 != 0x80) {
                    rendered.push('*');
                }
                for (tag, part) in parts {
                    rendered.push_str(part);
                    if *tag != 0x82 {
                        rendered.push('*');
                    }
                }
                write!(f, "({}={})", attr, rendered)
            }
            Filter::Ext(rule, attribute, value, dn) => {
                let rule = if rule.is_empty() { String::new() } else { format!(":{}", rule) };
                write!(f, "({}{}{}:={})", attribute, if *dn { ":dn" } else { "" }, rule, value)
            }
        }
    }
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

fn decode_controls(element: &El) -> Vec<Ctl> {
    element.kids()
        .iter()
        .map(|ctl| {
            let f = ctl.kids();
            let critical = f.iter().any(|x| x.tag == 0x01 && x.content == [0xff]);
            let value = f.iter().skip(1).find(|x| x.tag == 0x04).map(|x| x.content.clone()).unwrap_or_default();
            Ctl { oid: f[0].text(), critical, value }
        })
        .collect()
}

pub fn decode_req(frame: &[u8]) -> Req {
    let (top, _) = ber::parse(frame).expect("LDAPMessage");
    let k = top.kids();
    let op = &k[1];
    let ok = op.kids();
    let controls = k.get(2).filter(|ctl| ctl.tag == 0xa0).map(decode_controls).unwrap_or_default();
    let op = match op.tag {
        0x60 => Op::Bind { dn: ok[1].text(), pw: ok[2].text() },
        0x42 => Op::Unbind,
        0x63 => Op::Search {
            base: ok[0].text(),
            scope: ok[1].int(),
            filter: Filter::decode(&ok[6]),
            attrs: ok[7].kids().iter().map(super::ber::El::text).collect(),
        },
        0x77 => Op::Extended { oid: ok[0].text() },
        other => Op::Other(other),
    };
    Req { id: k[0].int(), op, controls }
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

pub fn result(id: i64, tag: u8, code: i64, msg: &str) -> Out {
    Out::Frame(message(id, result_op(tag, code, "", msg), vec![]))
}

pub fn bind_result(id: i64, code: i64, message: &str) -> Out {
    result(id, 0x61, code, message)
}

pub fn done(id: i64, code: i64, message: &str) -> Out {
    result(id, 0x65, code, message)
}

pub fn entry(id: i64, dn: &str, attributes: &[(&str, Vec<&str>)]) -> Out {
    let test_attributes: Vec<Vec<u8>> = attributes
        .iter()
        .map(|(n, vs)| seq(&[oct(0x04, n.as_bytes()), tlv(0x31, &cat(&vs.iter().map(|value| oct(0x04, value.as_bytes())).collect::<Vec<_>>()))]))
        .collect();
    Out::Frame(message(id, tlv(0x64, &cat(&[oct(0x04, dn.as_bytes()), seq(&test_attributes)])), vec![]))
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
        Entry { dn: dn.to_string(), attrs: attributes.iter().map(|(n, values)| (n.to_string(), values.iter().map(std::string::ToString::to_string).collect())).collect() }
    }
    pub fn values(&self, name: &str) -> Vec<String> {
        self.attrs.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).flat_map(|(_, attr)| attr.clone()).collect()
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
        let test_norm_dn = norm_dn(base);
        self.entries
            .iter()
            .filter(|entry| {
                let entry_dn = norm_dn(&entry.dn);
                match scope {
                    0 => entry_dn == test_norm_dn,
                    1 => entry_dn.split_once(',').is_some_and(|(_, parent)| parent == test_norm_dn),
                    _ => entry_dn == test_norm_dn || entry_dn.ends_with(&format!(",{}", test_norm_dn)),
                }
            })
            .collect()
    }

    pub fn handle(&self, req: &Req) -> Vec<Out> {
        match &req.op {
            Op::Bind { dn, pw } => vec![self.bind(req.id, dn, pw)],
            Op::Search { base, scope, filter, attrs, .. } => self.search(req, &SearchParams { base, scope: *scope, filter, attributes: attrs }),
            Op::Extended { .. } => vec![result(req.id, 0x78, 2, "unsupported extended operation")],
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
            Some(expected_pw) if expected_pw == pw => bind_result(id, 0, ""),
            _ => bind_result(id, 49, "invalid credentials"),
        }
    }

    fn search(&self, req: &Req, params: &SearchParams) -> Vec<Out> {
        let SearchParams { base, scope, filter, attributes } = *params;
        if let Some(code) = self.search_errors.get(&(norm_dn(base), scope)) {
            return vec![done(req.id, *code, "search failed")];
        }
        if scope == 0 && self.in_scope(base, 0).is_empty() {
            return vec![done(req.id, 32, "no such object")];
        }
        let hits: Vec<&Entry> = self.in_scope(base, scope).into_iter().filter(|candidate| filter.matches(candidate)).collect();
        let (page, ctl) = match req.controls.iter().find(|control| control.oid == PAGING_OID) {
            Some(control) => paged(&hits, &control.value),
            None => (hits.clone(), vec![]),
        };
        let mut out: Vec<Out> = page.iter().map(|candidate| entry(req.id, &candidate.dn, &select(candidate, attributes))).collect();
        out.push(Out::Frame(message(req.id, result_op(0x65, 0, "", ""), ctl)));
        out
    }
}

/// The arguments of one search request.
struct SearchParams<'a> {
    base: &'a str,
    scope: i64,
    filter: &'a Filter,
    attributes: &'a [String],
}

fn select<'a>(entry: &'a Entry, attributes: &[String]) -> Vec<(&'a str, Vec<&'a str>)> {
    let want_all = attributes.is_empty() || attributes.iter().any(|attr| attr == "*");
    entry.attrs
        .iter()
        .filter(|(n, _)| want_all || attributes.iter().any(|attr| attr.eq_ignore_ascii_case(n)))
        .map(|(n, values)| (n.as_str(), values.iter().map(std::string::String::as_str).collect()))
        .collect()
}

// returns the page and the response control; the cookie is the decimal offset of the next page
fn paged<'a>(hits: &[&'a Entry], element: &[u8]) -> (Vec<&'a Entry>, Vec<u8>) {
    let (test_value, _) = ber::parse(element).expect("paging control value");
    let k = test_value.kids();
    let size = k[0].int() as usize;
    let offset: usize = k[1].text().parse().unwrap_or(0);
    let end = if size == 0 { hits.len() } else { (offset + size).min(hits.len()) };
    let next = if end < hits.len() { end.to_string() } else { String::new() };
    (hits[offset.min(end)..end].to_vec(), paging_control(next.as_bytes()))
}

// ------------------------------------------------------------------------------------------------
// the server
// ------------------------------------------------------------------------------------------------

pub type Handler = Box<dyn FnMut(&Req) -> Vec<Out> + Send>;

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
    pub fn ldaps(handler: impl FnMut(&Req) -> Vec<Out> + Send + 'static) -> Server {
        Server::spawn(Some(crate::tls::server_config()), Box::new(handler), None)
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
    pub fn dir_limited(directory: Dir, n: usize) -> Server {
        Server::spawn(None, Box::new(move |request| directory.handle(request)), Some(n))
    }

    /// An ldaps server that only speaks TLS 1.2.
    pub fn dir_ldaps_tls12(directory: Dir) -> Server {
        Server::spawn(Some(crate::tls::server_config_tls12()), Box::new(move |request| directory.handle(request)), None)
    }

    pub fn dir_ldaps(directory: Dir) -> Server {
        Server::ldaps(move |request| directory.handle(request))
    }

    /// A directory server on a fixed port; None when the port cannot be bound (privileged or taken).
    pub fn dir_on(port: u16, directory: Dir) -> Option<Server> {
        let out = TcpListener::bind(("127.0.0.1", port)).ok()?;
        Some(Server::spawn_on(out, None, Box::new(move |request| directory.handle(request)), None))
    }

    fn spawn(tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        Server::spawn_on(TcpListener::bind("127.0.0.1:0").unwrap(), tls, handler, limit)
    }

    fn spawn_on(tcp_listener: TcpListener, tls: Option<Arc<rustls::ServerConfig>>, handler: Handler, limit: Option<usize>) -> Server {
        let port = tcp_listener.local_addr().unwrap().port();
        let log = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(Mutex::new(0usize));
        let handler = Arc::new(Mutex::new(handler));
        let (log2, conns2) = (log.clone(), connections.clone());
        std::thread::spawn(move || {
            for connection in tcp_listener.incoming().flatten() {
                let n = {
                    let mut test_conns2 = conns2.lock().unwrap();
                    *test_conns2 += 1;
                    *test_conns2
                };
                let (test_handler, lg, config) = (handler.clone(), log2.clone(), tls.clone());
                std::thread::spawn(move || serve(connection, config, test_handler, lg));
                if limit.is_some_and(|max_conns| n >= max_conns) {
                    break; // dropping the listener refuses every later dial
                }
            }
        });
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
        self.requests().into_iter().map(|recorded| recorded.op).filter(|request| matches!(request, Op::Search { .. })).collect()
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

// Runs one out-action; false ends the connection.
fn perform(stream: &mut Option<Stream>, out: Out) -> bool {
    match out {
        Out::Frame(frame) => stream.as_mut().is_some_and(|socket| socket.write_all(&frame).and_then(|_| socket.flush()).is_ok()),
        Out::Sleep(test_sleep) => {
            std::thread::sleep(test_sleep);
            true
        }
        Out::Close => false,
        Out::StartTls => match stream.take() {
            Some(Stream::Plain(tcp)) => {
                *stream = Some(Stream::tls(tcp, crate::tls::server_config()));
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
        let Some(conn) = stream.as_mut() else { return };
        let Ok(frame) = ber::read_frame(conn) else { return };
        let request = decode_req(&frame);
        log.lock().unwrap().push(request.clone());
        let outs = (handler.lock().unwrap())(&request);
        for out in outs {
            if !perform(&mut stream, out) {
                return;
            }
        }
        if matches!(request.op, Op::Unbind) {
            return;
        }
    }
}
