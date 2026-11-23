use crate::fake::*;
use crate::ber::{cat, int, oct, seq, tlv};
use crate::{testdir, tls};
use crate::testdir::{ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::go_ldap;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) const T5: Duration = Duration::from_secs(5);
