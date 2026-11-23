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

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "context", "crypto/x509", "encoding/base64", "encoding/json", "errors", "fmt", "net",
// "net/http", "net/url", "strconv", "strings", "sync", "time"
// "madmin-go/v3"
// "internal/auth"
// idldap "internal/config/identity/ldap"
// "internal/config/identity/openid"
// "internal/hash/sha256"
// xhttp "internal/http"
// "internal/logger"
// "mux"
// "pkg/policy"
// "pkg/wildcard"

// STS API version.
pub(crate) const STS_API_VERSION: &str = "2011-06-15";

pub(crate) const STS_VERSION: &str = "Version";

pub(crate) const STS_ACTION: &str = "Action";

pub(crate) const STS_POLICY: &str = "Policy";

pub(crate) const STS_TOKEN: &str = "Token";

pub(crate) const STS_ROLE_ARN: &str = "RoleArn";

pub(crate) const STS_WEB_IDENTITY_TOKEN: &str = "WebIdentityToken";

pub(crate) const STS_WEB_IDENTITY_ACCESS_TOKEN: &str = "WebIdentityAccessToken";

// only valid if UserInfo is enabled.
pub(crate) const STS_DURATION_SECONDS: &str = "DurationSeconds";

pub(crate) const STS_LDAP_USERNAME: &str = "LDAPUsername";

pub(crate) const STS_LDAP_PASSWORD: &str = "LDAPPassword";

pub(crate) const STS_REVOKE_TOKEN_TYPE: &str = "TokenRevokeType";

// STS API action constants
pub(crate) const CLIENT_GRANTS: &str = "AssumeRoleWithClientGrants";

pub(crate) const WEB_IDENTITY: &str = "AssumeRoleWithWebIdentity";

pub(crate) const LDAP_IDENTITY: &str = "AssumeRoleWithLDAPIdentity";

pub(crate) const CLIENT_CERTIFICATE: &str = "AssumeRoleWithCertificate";

pub(crate) const CUSTOM_TOKEN_IDENTITY: &str = "AssumeRoleWithCustomToken";

pub(crate) const ASSUME_ROLE: &str = "AssumeRole";

pub(crate) const AUD_CLAIM: &str = "aud";

pub(crate) const ISS_CLAIM: &str = "iss";

// maximum supported STS session policy size
pub(crate) const MAX_STS_SESSION_POLICY_SIZE: usize = 2048;

pub(crate) const STS_LDAP_LOGIN_BURST: i32 = 10;

pub(crate) const STS_LDAP_LOGIN_ENTRY_TTL: Duration = Duration::from_secs(15 * 60);

pub(crate) const STS_LDAP_LOGIN_RETRY_AFTER_SEC: i32 = (60 / STS_LDAP_LOGIN_BURST) as i32;

/// The most intermediate CA certificates a client may send.
pub(super) const MAX_INTERMEDIATE_C_AS: usize = 10;
