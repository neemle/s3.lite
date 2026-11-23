use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::constants::{ARN_PREFIX_TO_TYPE, RESOURCE_ARNS3, RESOURCE_ARNS3_TABLES, RESOURCE_ARN_ALL, UNKNOWN_ARN};
use crate::domain::policy::resource::resource::Resource;
use crate::domain::policy::resource::resource_set::ResourceSet;
use crate::domain::policy::resource::into_resource_list::IntoResourceList;

/// NewResource - creates new resource with the default ARN type of S3.
pub fn new_resource(pattern: &str) -> Resource {
    Resource { pattern: pattern.to_string(), type_: RESOURCE_ARNS3 }
}

/// NewS3TablesResource - creates new resource with type S3 Tables
pub(crate) fn new_s3_tables_resource(pattern: &str) -> Resource {
    Resource { pattern: pattern.to_string(), type_: RESOURCE_ARNS3_TABLES }
}

/// ParseResource - parses string to Resource.
pub fn parse_resource(text: &str) -> Result<Resource> {
    let mut resource = Resource::default();
    for (k, kind) in ARN_PREFIX_TO_TYPE.iter() {
        if text == *k {
            // all pattern
            resource.type_ = RESOURCE_ARN_ALL;
            resource.pattern = k.to_string();
            continue;
        }
        if let Some(rem) = text.strip_prefix(*k) {
            resource.type_ = *kind;
            resource.pattern = rem.to_string();
            break;
        }
    }
    if resource.type_ == UNKNOWN_ARN {
        return Err(perr!("invalid resource '{}'", text));
    }
    if resource.pattern.starts_with('/') {
        return Err(perr!("invalid resource '{}' - starts with '/' will not match a bucket", text));
    }
    Ok(resource)
}

/// isTableResourceString - reports whether s has the form bucket/<bucket-name>/(table|view)[/<id>].
pub(in super::super) fn is_table_resource_string(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("bucket/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    !parts[0].is_empty() && (parts[1] == "table" || parts[1] == "view")
}

/// substitute_variables - the ${key} replacement of Resource.Match: only the CommonKeys are replaced, with the
/// first request value of the key when it is non-empty (Go indexes `rvalues[0]` and panics on an empty list;
/// here an empty list means no replacement).
pub(super) fn substitute_variables(pattern: &str, index: usize, values: &HashMap<String, Vec<String>>) -> String {
    let mut pat: Vec<u8> = Vec::with_capacity(pattern.len());
    pat.extend_from_slice(&pattern.as_bytes()[..index]);
    let mut remain = &pattern.as_bytes()[index..];
    while !remain.is_empty() {
        let value = remain[0];
        if value != b'$' || remain.len() < 3 {
            pat.push(value);
            remain = &remain[1..];
            continue;
        }
        let key_ends = remain.iter().position(|byte| *byte == b'}');
        // If no curly brackets, emit as-is.
        let key_ends = match key_ends {
            Some(key_end) if remain[1] == b'{' => key_end,
            _ => {
                pat.push(b'$');
                remain = &remain[1..];
                continue;
            }
        };
        let ckey = condition::KeyName::from(String::from_utf8_lossy(&remain[2..key_ends]).into_owned());
        push_variable(&mut pat, &ckey, values);
        remain = &remain[key_ends + 1..];
    }
    String::from_utf8_lossy(&pat).into_owned()
}

/// push_variable - the replacement of one ${key}: the first request value when the key is a known common key.
fn push_variable(pat: &mut Vec<u8>, ckey: &condition::KeyName, values: &HashMap<String, Vec<String>>) {
    if condition::is_common_key(&ckey.0)
        && let Some(first) = values.get(&ckey.name()).and_then(|entries| entries.first()).filter(|value| !value.is_empty()) {
            pat.extend_from_slice(first.as_bytes());
            return;
        }
    pat.extend_from_slice(b"${");
    pat.extend_from_slice(ckey.0.as_bytes());
    pat.push(b'}');
}

/// NewResourceSet - creates new resource set.
pub fn new_resource_set<T: IntoResourceList>(resources: T) -> ResourceSet {
    ResourceSet(resources.into_resource_list().into_iter().collect())
}
