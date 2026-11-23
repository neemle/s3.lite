use crate::fake::*;
use crate::ber::{cat, int, oct, seq, tlv};
use crate::{testdir, tls};
use crate::testdir::{ALICE, BASE, PEOPLE, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::go_ldap;
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

// A control the client cannot send (it is no ControlString): it is skipped.
pub(super) struct Opaque;

impl go_ldap::Control for Opaque {
    fn get_control_type(&self) -> String {
        "9.9.9".into()
    }
}
