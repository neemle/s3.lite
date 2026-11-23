use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;

pub(super) const PRODUCE: i16 = 0;

pub(super) const METADATA: i16 = 3;

pub(super) const SASL_HANDSHAKE: i16 = 17;

pub(super) const API_VERSIONS: i16 = 18;

pub(super) const SASL_AUTHENTICATE: i16 = 36;

pub(super) const NO_ERROR: i16 = 0;

pub(super) const UNSUPPORTED_SASL_MECHANISM: i16 = 33;

pub(super) const SASL_AUTHENTICATION_FAILED: i16 = 58;
