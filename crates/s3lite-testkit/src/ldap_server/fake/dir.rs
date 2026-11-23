use crate::ldap_server::ber;
use crate::ldap_server::ber::{El, cat, int, oct, seq, tlv};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use crate::ldap_server::fake::constants::PAGING_OID;
use crate::ldap_server::fake::decode_result::{bind_result, done, entry, message, norm_dn, paged, result, result_op, select};
use crate::ldap_server::fake::op::Op;
use crate::ldap_server::fake::req::Req;
use crate::ldap_server::fake::out::Out;
use crate::ldap_server::fake::entry::Entry;
use crate::ldap_server::fake::search_parameters::SearchParameters;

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

pub(super) fn bind(&self, id: i64, dn: &str, pw: &str) -> Out {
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
