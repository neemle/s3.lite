use crate::common::{TempDir, clean, dead_addr, ev, is_not_connected, wait_for};
use parking_lot::Mutex;
use s3lite_bucket_rules::internal::event::{ACCESS_FORMAT, NAMESPACE_FORMAT, OBJECT_REMOVED_DELETE};
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{PostgreSQLArgs, PostgreSQLTarget};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use crate::pg_target::behaviour::Behaviour;
use crate::pg_target::error_format::{bind_values, cstring_at, error_response, int16_at, message, parameter_types, statement_failure, static_answer};

/// The state of one connection of the fake server.
pub(super) struct Session<'a> {
    pub(super) statements: &'a Mutex<Vec<String>>,
    pub(super) parameters: &'a Mutex<Vec<Vec<Vec<u8>>>>,
    pub(super) behaviour: &'a Mutex<Behaviour>,
    pub(super) prepared: Vec<(String, String)>,
    pub(super) pending_error: Option<Vec<u8>>,
}

impl Session<'_> {
/// The answer to one frontend message; `None` ends the session (Terminate).
    pub(super) fn answer(&mut self, tag: u8, body: &[u8]) -> Option<Vec<u8>> {
        if tag == b'X' {
            return None;
        }
        Some(self.reply(tag, body))
    }

fn reply(&mut self, tag: u8, body: &[u8]) -> Vec<u8> {
        match tag {
            b'Q' => self.simple_query(body),
            b'P' => self.parse(body),
            b'D' => self.describe(body),
            b'B' => self.bind(body),
            b'S' => self.sync(),
            _ => static_answer(tag),
        }
    }

fn simple_query(&self, body: &[u8]) -> Vec<u8> {
        let (sql, _) = cstring_at(body, 0);
        let failing_ping = sql == "SELECT 1" && self.behaviour.lock().ping_error;
        self.statements.lock().push(sql);
        if failing_ping {
            let mut answer = error_response("57P03", "the database system is starting up");
            answer.extend(message(b'Z', b"I"));
            return answer;
        }
        let mut answer = message(b'C', b"SELECT 1\0");
        answer.extend(message(b'Z', b"I"));
        answer
    }

fn parse(&mut self, body: &[u8]) -> Vec<u8> {
        let (name, next) = cstring_at(body, 0);
        let (sql, _) = cstring_at(body, next);
        self.statements.lock().push(sql.clone());
        self.pending_error = statement_failure(&sql, self.behaviour);
        let answer = if self.pending_error.is_none() { message(b'1', b"") } else { Vec::new() };
        self.prepared.retain(|(known, _)| *known != name);
        self.prepared.push((name, sql));
        answer
    }

fn describe(&self, body: &[u8]) -> Vec<u8> {
        if self.pending_error.is_some() || body[0] != b'S' {
            return Vec::new();
        }
        let (name, _) = cstring_at(body, 1);
        let sql = self.prepared.iter().find(|(known, _)| *known == name).map(|(_, sql)| sql.clone()).unwrap_or_default();
        let types = parameter_types(&sql);
        let mut description = (types.len() as i16).to_be_bytes().to_vec();
        types.iter().for_each(|oid| description.extend_from_slice(&oid.to_be_bytes()));
        let mut answer = message(b't', &description);
        answer.extend(message(b'n', b""));
        answer
    }

pub(super) fn bind(&self, body: &[u8]) -> Vec<u8> {
        let (_, next) = cstring_at(body, 0);
        let (_, mut at) = cstring_at(body, next);
        at += 2 + 2 * int16_at(body, at) as usize;
        self.parameters.lock().push(bind_values(body, at));
        message(b'2', b"")
    }

fn sync(&mut self) -> Vec<u8> {
        let mut answer = self.pending_error.take().unwrap_or_default();
        answer.extend(message(b'Z', b"I"));
        answer
    }
}
