//! The PostgreSQL target against an in-process server that speaks the frontend/backend protocol 3.0 (startup, cleartext
//! password, simple and extended queries): table creation, the namespace and the access format, a lost connection and the
//! persistent queue.
//!
//! Not verified against a real PostgreSQL: TLS (the target connects without it), SCRAM and MD5 logins, and how a real server
//! types the parameters of the statements (the fake derives the types from the statement text).

mod constants;
mod behaviour;
mod postgres;
mod error_format;
mod connection_queue;
mod session;

use constants::{JSONB, TEXT, TIMESTAMPTZ};
use behaviour::{Behaviour};
use postgres::{Postgres};
use error_format::{args_for, bind_values, cstring_at, error_response, int16_at, message, parameter_types, quiet, serve, statement_failure, static_answer, target_for};
use session::{Session};
