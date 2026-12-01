use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use crate::pkg::ldap::constants::{DUMMY_DN, DUMMY_USER, VALID_ATTRIBUTE_REGEX};
use crate::pkg::ldap::lookup_dn;
use crate::pkg::ldap::BaseDNInfo;

// Validates that the given DNs are present in the LDAP server.
pub(super) fn validate_and_parse_base_dn_list(connection: &mut goldap::Conn, base_dn_list: &[String]) -> Result<Vec<BaseDNInfo>> {
    let mut res: Vec<BaseDNInfo> = Vec::new();
    for dn in base_dn_list.iter() {
        let lookup_result = match lookup_dn(connection, dn, &[]) {
            Ok(value) => value,
            Err(error) => return Err(anyhow!("base DN `{}` lookup failed: {}", dn, error)),
        };
        let Some(lookup_result) = lookup_result else {
            return Err(anyhow!("base DN `{}` not found in the LDAP server", dn));
        };
        res.push(BaseDNInfo { original: dn.clone(), server_dn: lookup_result.norm_dn, parsed: lookup_result.parsed });
    }
    Ok(res)
}

pub(super) fn parse_base_dn_list_offline(base_dn_list: &[String]) -> Result<Vec<BaseDNInfo>> {
    let mut res: Vec<BaseDNInfo> = Vec::new();
    for dn in base_dn_list.iter() {
        let parsed = match goldap::parse_dn(dn) {
            Ok(value) => value,
            Err(error) => return Err(anyhow!("unexpectedly failed to parse DN `{}`: {}", dn, error)),
        };
        res.push(BaseDNInfo { original: dn.clone(), server_dn: String::new(), parsed: parsed });
    }
    Ok(res)
}

// Validates that the given attributes are valid LDAP attribute names according to a regular expression.
pub(super) fn validate_attributes(attributes: &[String]) -> Result<()> {
    for attribute in attributes.iter() {
        if !VALID_ATTRIBUTE_REGEX.is_match(attribute) {
            return Err(anyhow!("attribute name `{}` is invalid", attribute));
        }
    }
    Ok(())
}

// Describe the first pair of search bases that share a subtree.
pub(super) fn check_for_dn_overlaps(infos: &[BaseDNInfo]) -> Option<String> {
    for (index, first) in infos.iter().enumerate() {
        for second in &infos[index + 1..] {
            if first.parsed.equal(&second.parsed) {
                return Some(format!("`{}` duplicates `{}`", first.original, second.original));
            }
            let (ancestor, descendant) = if first.parsed.ancestor_of(&second.parsed) {
                (first, second)
            } else if second.parsed.ancestor_of(&first.parsed) {
                (second, first)
            } else {
                continue;
            };
            return Some(format!("`{}` is an ancestor of `{}`", ancestor.original, descendant.original));
        }
    }
    None
}

pub(super) fn compile_filter_expression(text: &str) -> Result<()> {
    let s1 = text.replace("%s", DUMMY_USER);
    let s2 = s1.replace("%d", DUMMY_DN);
    goldap::compile_filter(&s2)?;
    Ok(())
}
