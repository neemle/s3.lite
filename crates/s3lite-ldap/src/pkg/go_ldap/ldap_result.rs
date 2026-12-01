use anyhow::Result;
use crate::pkg::go_ldap::constants_scope::{ERROR_UNEXPECTED_RESPONSE, LDAP_RESULT_SUCCESS};
use crate::pkg::go_ldap::error_fold::{ldap_result_code_map, new_error};
use crate::pkg::go_ldap::elem::Elem;

#[cfg(test)]
#[path = "ldap_result_tests.rs"]
mod tests;

// ------------------------------------------------------------------------------------------------
// LDAP result decoding
// ------------------------------------------------------------------------------------------------

pub(super) struct LDAPResult {
    pub(super) code: u16,
    pub(super) matched_dn: String,
    pub(super) message: String,
}

impl LDAPResult {
    pub(super) fn parse(op: &Elem<'_>) -> Result<LDAPResult> {
        let k = op.children()?;
        if k.len() < 3 {
            return Err(new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: malformed LDAPResult"));
        }
        let code = u16::try_from(k[0].int()?)
            .map_err(|_| new_error(ERROR_UNEXPECTED_RESPONSE, "ldap: malformed LDAPResult"))?;
        Ok(LDAPResult {
            code,
            matched_dn: k[1].string(),
            message: k[2].string(),
        })
    }

pub(super) fn check(&self) -> Result<()> {
        if self.code == LDAP_RESULT_SUCCESS {
            return Ok(());
        }
        let desc = if self.message.is_empty() { ldap_result_code_map(self.code).unwrap_or("").to_string() } else { self.message.clone() };
        Err(anyhow::Error::new(super::Error { err: Some(desc), result_code: self.code, matched_dn: self.matched_dn.clone() }))
    }
}
