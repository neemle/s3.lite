use crate::cmd::*;
use crate::prelude::*;
use s3lite_urlkit as url;
use crate::internal::config::identity::ldap as idldap;
use crate::domain::kernel::net as gonet;
use crate::pkg::ldap as xldap;
use crate::internal::config::identity::plugin as idplugin;
use s3lite_time::Timestamp;
use crate::pkg::{policy, wildcard};
use http::Method;
use crate::cmd::rest_kit;
use crate::cmd::rest_kit::routes::{RouteReq, RouteTable};
use s3lite_types::reloc::iam::{EXP_CLAIM, LDAP_ACTUAL_USER, LDAP_ATTRIB_PREFIX, LDAP_USER, LDAP_USER_N};
use crate::cmd::rest_kit::{AdminCall, AdminErr, AdminResult, RestReq};
use crate::internal::{arn, auth, logger};
use crate::internal::config::identity::openid;
use crate::admin_types;
use s3lite_ctx::Ctx;
use sha2::{Digest, Sha256};
use crate::cmd::sts_handlers::sts_ldap_login_key_reservation::StsLDAPLoginKeyReservation;

pub struct StsLDAPLoginReservation {
    pub(crate) source: Option<StsLDAPLoginKeyReservation>,
}

impl StsLDAPLoginReservation {
pub(crate) fn commit(&mut self) {
        // r == nil || r.source == nil
        let source = match self.source.take() {
            None => return,
            Some(reservation) => reservation,
        };
        let mut source = source;
        source.commit_at(utc_now());
    }

pub fn cancel(&mut self) {
        let source = match self.source.take() {
            None => return,
            Some(reservation) => reservation,
        };
        let mut source = source;
        source.cancel_at(utc_now());
    }
}
