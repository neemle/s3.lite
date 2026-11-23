use crate::pkg::go_ldap::*;
use crate::pkg::go_ldap as goldap;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::fmt;
use std::time::Duration;
use crate::pkg::ldap::constants::{DUMMY_DN, DUMMY_USER, VALID_ATTRIBUTE_REGEX};
use crate::pkg::ldap::dn_search::lookup_dn;
use crate::pkg::ldap::base_dn_info::BaseDNInfo;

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

// checks if given DNs overlap - returns the first pair of DNs having an overlap or empty strings.
pub(super) fn check_for_dn_overlaps(infos: &[BaseDNInfo]) -> (String, String) {
    let n = infos.len();
    for i in 0..n {
        for j in (i + 1)..n {
            if infos[i].parsed.ancestor_of(&infos[j].parsed) {
                return (infos[i].original.clone(), infos[j].original.clone());
            } else if infos[j].parsed.ancestor_of(&infos[i].parsed) {
                return (infos[j].original.clone(), infos[i].original.clone());
            }
        }
    }
    (String::new(), String::new())
}

pub(super) fn compile_filter_expression(text: &str) -> Result<()> {
    let s1 = text.replace("%s", DUMMY_USER);
    let s2 = s1.replace("%d", DUMMY_DN);
    goldap::compile_filter(&s2)?;
    Ok(())
}
