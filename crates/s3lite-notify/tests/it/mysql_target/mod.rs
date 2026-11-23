//! The MySQL target against an in-process server that speaks the client/server protocol by hand (handshake v10, OK and
//! error packets, text result sets for the settings queries, prepared statements): table creation, the namespace and the
//! access format, the DSN forms, a refused login, a lost connection and the persistent queue.
//!
//! Not verified against a real MySQL: authentication plugins (the fake accepts any scramble), TLS, the SQL itself and
//! how a real server types the parameters.

mod behaviour;
mod mysql;
mod packet_answer;
mod refused_an;
mod reply;

use behaviour::{Behaviour};
use mysql::{Mysql};
use packet_answer::{args_for, quiet, serve, target_for};
use reply::{Reply};
