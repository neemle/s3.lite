use crate::domain::policy::policy::Decision::*;
use anyhow::anyhow;
use crate::domain::policy::constants_gen::default_policies;
use crate::domain::policy::decode::{DocumentDecoder, policy_from_json, policy_from_node};
use crate::domain::policy::gojson::{Dec, Node, decode_first, unmarshal_node};
use crate::domain::policy::statement::Statement;
use crate::domain::policy::types::{ALLOW, Action, DENY, ID, errorf};
use crate::prelude::Result;
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use crate::domain::kernel::set;
use std::io::Read;
use crate::domain::policy::policy::claims_lookup::ClaimsLookup;
use crate::domain::policy::policy::policy::Policy;

/// add_csv - adds the comma separated, trimmed, non-empty parts of raw (empty strings are ignored, considerate
/// towards some user errors).
fn add_csv(string_set: &mut set::StringSet, raw: &str) {
    for part in raw.split(',') {
        let part = part.trim();
        if part != "" {
            string_set.add_entry(part);
        }
    }
}

/// GetValuesFromClaims returns the list of values for the input claimName. Supports values in following formats:
/// string, comma separated values, string array.
pub fn get_values_from_claims<C: ClaimsLookup + ?Sized>(claims: &C, claim_name: &str) -> (set::StringSet, bool) {
    let mut string_set = set::new_string_set();
    let Some(pname) = claims.lookup_claim(claim_name) else {
        return (string_set, false);
    };
    match pname {
        serde_json::Value::Array(arr) => {
            for entry in arr.iter() {
                if let serde_json::Value::String(ps) = entry {
                    add_csv(&mut string_set, ps);
                }
            }
            (string_set, true)
        }
        serde_json::Value::String(text) => {
            add_csv(&mut string_set, text);
            (string_set, true)
        }
        _ => (string_set, false),
    }
}

/// GetPoliciesFromClaims returns the list of policies to be applied for this incoming request, extracting the
/// information from input JWT claims.
pub fn get_policies_from_claims<C: ClaimsLookup + ?Sized>(claims: &C, policy_claim_name: &str) -> (set::StringSet, bool) {
    get_values_from_claims(claims, policy_claim_name)
}

/// MergePolicies merges all the given policies into a single policy dropping any duplicate statements.
pub fn merge_all_policies<P: AsRef<[Policy]>>(inputs: P) -> Policy {
    merge_policies(inputs.as_ref())
}

/// merge_policies - MergePolicies on a slice (one instantiation of the logic for every input type).
fn merge_policies(inputs: &[Policy]) -> Policy {
    if inputs.is_empty() {
        return Policy::default();
    }
    if inputs.len() == 1 {
        return inputs[0].clone();
    }
    let mut merged = Policy::default();
    let mut kept: Vec<Statement> = Vec::new();
    for input in inputs.iter() {
        if merged.version == "" {
            merged.version = input.version.clone();
        }
        for state in input.statements.iter() {
            if !kept.iter().any(|k| k.equals(state)) {
                kept.push(state.clone());
            }
        }
    }
    merged.statements = kept;
    merged
}

/// readAll - reads the whole reader.
pub(in super::super) fn read_all(reader: &mut dyn Read) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    reader.read_to_end(&mut buffer).map_err(|error| perr!("{}", error))?;
    Ok(buffer)
}

/// ParseConfig - parses data in given reader to Policy.
pub fn parse_config<R: Read>(mut reader: R) -> Result<Policy> {
    parse_policy_reader(&mut reader)
}

/// parse_policy_reader - ParseConfig without the generic reader type.
fn parse_policy_reader(reader: &mut dyn Read) -> Result<Policy> {
    let buffer = read_all(reader)?;
    let (node, _) = decode_first(&buffer).map_err(|error| perr!("{}", error))?;
    let policy = policy_from_node(&node, &buffer).map_err(|error| perr!("{}", error))?;
    policy.ensure_valid()?;
    Ok(policy)
}

/// ParseConfigStrict parses and validates with strict rules. Use this when the server is creating or updating
/// policies - it rejects constructs that Validate allows for backward compatibility, as well as non-object JSON
/// values, trailing tokens, and unknown fields that Policy.UnmarshalJSON would otherwise ignore.
pub fn parse_config_strict<R: Read>(mut reader: R) -> Result<Policy> {
    parse_strict_policy_reader(&mut reader)
}

/// parse_strict_policy_reader - ParseConfigStrict without the generic reader type.
fn parse_strict_policy_reader(reader: &mut dyn Read) -> Result<Policy> {
    let buffer = read_all(reader)?;
    let (node, data) = object_document(&buffer, "policy")?;
    let mut errors = Dec::new("subPolicy", true);
    let policy = DocumentDecoder::new(&mut errors, data).policy(&node);
    let mut policy = errors.finish(policy).map_err(|error| perr!("{}", error.text()))?;
    policy.remove_duplicate_statements();
    policy.validate_strict()?;
    Ok(policy)
}

/// object_document - the node of a strict policy document: `buf` (surrounding space trimmed) has to be exactly one
/// JSON object; `what` names the document in the error.
pub(in super::super) fn object_document<'a>(buffer: &'a [u8], what: &str) -> Result<(Node, &'a [u8])> {
    let data = trim_space(buffer);
    match unmarshal_node(data) {
        Ok(node) if data.first() == Some(&b'{') => Ok((node, data)),
        _ => Err(perr!("{} document must be a JSON object", what)),
    }
}

/// trim_space - bytes.TrimSpace for ASCII spaces (the JSON whitespace set plus the other ASCII spaces).
pub(in super::super) fn trim_space(bytes: &[u8]) -> &[u8] {
    let is_space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0b | 0x0c);
    let start = bytes.iter().position(|byte| !is_space(byte)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|byte| !is_space(byte)).map_or(start, |i| i + 1);
    &bytes[start..end]
}
