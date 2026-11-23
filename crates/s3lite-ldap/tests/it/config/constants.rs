use crate::fake::*;
use crate::{dnsstub, testdir, tls};
use crate::testdir::{ALICE, BOB, GROUPS, PEOPLE, PEOPLE2, SVC_DN, SVC_PW};
use s3lite_ldap::pkg::{go_ldap, ldap};
use s3lite_ldap::pkg::ldap::{Config, TlsConfig, Validation, dns_srv};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

pub(super) const GROUP_FILTER: &str = "(&(objectClass=groupOfNames)(member=%d))";
