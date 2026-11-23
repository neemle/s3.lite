use crate::pkg::credentials::Value;
use crate::signer;

// ---------------------------------------------------------------------------------------------

/// Region and credentials a request is signed with.
pub(in super::super) struct Signing<'a> {
    pub region: &'a str,
    pub creds: &'a Value,
}

impl<'a> Signing<'a> {
pub(crate) fn new(region: &'a str, creds: &'a Value) -> Signing<'a> {
        Signing { region, creds }
    }

/// No key pair (or an anonymous signer): the request is sent unsigned.
    pub(crate) fn is_anonymous(&self) -> bool {
        let credentials = self.creds;
        credentials.access_key_id == "" || credentials.secret_access_key == ""
    }

pub(super) fn params(&self) -> signer::SignParams<'a> {
        signer::SignParams::new(&self.creds.access_key_id, &self.creds.secret_access_key, &self.creds.session_token, self.region)
    }
}
