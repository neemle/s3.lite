use base64::Engine as _;
use sha2::Digest as _;
use crate::tests::{Gateway, Req, Setup, gateway, run};
use http::StatusCode;

pub(super) const VERSIONING_ON: &str = "<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>";

pub(super) const VERSIONING_OFF: &str = "<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
