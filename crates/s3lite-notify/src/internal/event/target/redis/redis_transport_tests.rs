use super::RedisConn;
use ::redis::{Arg, Cmd, ConnectionLike, RedisError, RedisResult, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

pub(super) struct Exchange {
    args: Vec<String>,
    payload: Option<serde_json::Value>,
    reply: RedisResult<Value>,
}

impl Exchange {
    pub(super) fn responds(args: &[&str], value: Value) -> Self {
        Self { args: args.iter().map(|arg| (*arg).to_string()).collect(), payload: None, reply: Ok(value) }
    }

    pub(super) fn rejects(args: &[&str], error: RedisError) -> Self {
        Self { args: args.iter().map(|arg| (*arg).to_string()).collect(), payload: None, reply: Err(error) }
    }

    pub(super) fn with_json(mut self, payload: serde_json::Value) -> Self {
        self.payload = Some(payload);
        self
    }

    pub(super) fn ping() -> Self {
        Self::responds(&["PING"], Value::SimpleString("PONG".into()))
    }
}

#[derive(Clone)]
pub(super) struct Script(Arc<Mutex<VecDeque<Exchange>>>);

impl Script {
    pub(super) fn expect(exchanges: impl IntoIterator<Item = Exchange>) -> Self {
        Self(Arc::new(Mutex::new(exchanges.into_iter().collect())))
    }

    pub(super) fn connect(&self) -> RedisConn {
        Box::new(self.clone())
    }

    pub(super) fn assert_finished(&self) {
        assert!(self.0.lock().unwrap().is_empty(), "Redis commands remain pending");
    }
}

impl ConnectionLike for Script {
    fn req_command(&mut self, command: &Cmd) -> RedisResult<Value> {
        let args: Vec<&str> = command.args_iter().map(|arg| {
            let Arg::Simple(bytes) = arg else { panic!("unexpected Redis cursor argument") };
            std::str::from_utf8(bytes).unwrap()
        }).collect();
        let exchange = self.0.lock().unwrap().pop_front()
            .unwrap_or_else(|| panic!("unexpected Redis command {args:?}"));
        let mut args = args;
        if let Some(payload) = exchange.payload {
            let body: serde_json::Value = serde_json::from_str(args.pop().unwrap()).unwrap();
            assert_eq!(body, payload);
        }
        assert_eq!(args, exchange.args);
        exchange.reply
    }

    fn req_packed_command(&mut self, _: &[u8]) -> RedisResult<Value> {
        panic!("the Redis target sends typed commands")
    }

    fn req_packed_commands(&mut self, _: &[u8], _: usize, _: usize) -> RedisResult<Vec<Value>> {
        panic!("the Redis target sends one command at a time")
    }

    fn get_db(&self) -> i64 {
        0
    }

    fn check_connection(&mut self) -> bool {
        true
    }

    fn is_open(&self) -> bool {
        true
    }
}
