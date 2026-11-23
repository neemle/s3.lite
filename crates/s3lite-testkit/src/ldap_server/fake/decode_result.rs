use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::constants::PAGING_OID;
use crate::ldap_server::fake::filter::Filter;
use crate::ldap_server::fake::ctl::Ctl;
use crate::ldap_server::fake::op::Op;
use crate::ldap_server::fake::req::Req;
use crate::ldap_server::fake::out::Out;
use crate::ldap_server::fake::entry::Entry;
use crate::ldap_server::fake::handler::Handler;
use crate::ldap_server::fake::stream::Stream;

pub(super) fn substr_match(value: &str, parts: &[(u8, String)]) -> bool {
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

/// The pattern of a substring filter as the filter text shows it (`*` where a part is not anchored).
pub(super) fn substring_pattern(parts: &[(u8, String)]) -> String {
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
            attrs: fields[7].kids().iter().map(super::super::ber::El::text).collect(),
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

/// The key under which DNs are compared: lower case, spaces around separators removed.
pub fn norm_dn(dn: &str) -> String {
    dn.split(',').map(|part| part.trim().to_lowercase()).collect::<Vec<_>>().join(",")
}

pub(super) fn select<'a>(entry: &'a Entry, attributes: &[String]) -> Vec<(&'a str, Vec<&'a str>)> {
    let want_all = attributes.is_empty() || attributes.iter().any(|attribute| attribute == "*");
    entry
        .attrs
        .iter()
        .filter(|(name, _)| want_all || attributes.iter().any(|attribute| attribute.eq_ignore_ascii_case(name)))
        .map(|(name, values)| (name.as_str(), values.iter().map(std::string::String::as_str).collect()))
        .collect()
}

// returns the page and the response control; the cookie is the decimal offset of the next page
pub(super) fn paged<'a>(hits: &[&'a Entry], value: &[u8]) -> (Vec<&'a Entry>, Vec<u8>) {
    let (control, _) = ber::parse(value).expect("paging control value");
    let kids = control.kids();
    let size = kids[0].int() as usize;
    let offset: usize = kids[1].text().parse().unwrap_or(0);
    let end = if size == 0 { hits.len() } else { (offset + size).min(hits.len()) };
    let next = if end < hits.len() { end.to_string() } else { String::new() };
    (hits[offset.min(end)..end].to_vec(), paging_control(next.as_bytes()))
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
                *stream = Some(Stream::tls(tcp, super::super::tls::server_config()));
                true
            }
            _ => false,
        },
    }
}

pub(super) fn serve(tcp: TcpStream, tls: Option<Arc<rustls::ServerConfig>>, handler: Arc<Mutex<Handler>>, log: Arc<Mutex<Vec<Req>>>) {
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
