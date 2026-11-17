//! The request shapes of the service and of the buckets that the adapter serves: ListBuckets, the bucket lifecycle
//! (create, head, delete), the three listings and the sub-resources of a bucket (location, versioning, tagging, ACL and the
//! dummies). A request counts for these when its query holds exactly the parameters of the operation: any other
//! sub-resource goes where it went before.
use http::Method;
use std::collections::HashSet;

const LIST_BUCKETS_KEYS: [&str; 4] = ["prefix", "max-buckets", "continuation-token", "bucket-region"];
const LIST_V1_KEYS: [&str; 6] = ["list-type", "prefix", "marker", "delimiter", "max-keys", "encoding-type"];
const LIST_V2_KEYS: [&str; 8] =
    ["list-type", "prefix", "delimiter", "max-keys", "start-after", "continuation-token", "encoding-type", "fetch-owner"];
const LIST_VERSIONS_KEYS: [&str; 7] =
    ["versions", "prefix", "delimiter", "max-keys", "key-marker", "version-id-marker", "encoding-type"];

/// The sub-resources of a bucket served per method (the query holds the sub-resource and nothing else).
const GET_SUBRESOURCES: [&str; 8] =
    ["location", "versioning", "tagging", "acl", "website", "accelerate", "requestPayment", "logging"];
const PUT_SUBRESOURCES: [&str; 3] = ["versioning", "tagging", "acl"];
const DELETE_SUBRESOURCES: [&str; 2] = ["tagging", "website"];

/// The query of a listing may carry `encoding-type` and the extension flags that older clients sent (`metadata`): they
/// select nothing here.
const IGNORED: [&str; 1] = ["metadata"];

/// True when the adapter serves a request to the service root (`bucket` false) or to a bucket (`bucket` true).
pub(crate) fn serves(m: &Method, bucket: bool, v2: bool, keys: &HashSet<String>) -> bool {
    if !bucket {
        return *m == Method::GET && only(keys, &LIST_BUCKETS_KEYS);
    }
    match *m {
        Method::PUT => keys.is_empty() || single(keys, &PUT_SUBRESOURCES),
        Method::HEAD => keys.is_empty(),
        Method::DELETE => keys.is_empty() || single(keys, &DELETE_SUBRESOURCES),
        Method::GET => single(keys, &GET_SUBRESOURCES) || listing(v2, keys),
        _ => false,
    }
}

/// The query is exactly one of the sub-resources.
fn single(keys: &HashSet<String>, names: &[&str]) -> bool {
    keys.len() == 1 && keys.iter().all(|k| names.contains(&k.as_str()))
}

fn only(keys: &HashSet<String>, allowed: &[&str]) -> bool {
    keys.iter().all(|k| allowed.contains(&k.as_str()))
}

fn within(keys: &HashSet<String>, allowed: &[&str]) -> bool {
    keys.iter().all(|k| allowed.contains(&k.as_str()) || IGNORED.contains(&k.as_str()))
}

/// ListObjects (no `list-type` or one other than 2), ListObjectsV2 (`list-type=2`) and ListObjectVersions (`versions`).
fn listing(v2: bool, keys: &HashSet<String>) -> bool {
    if keys.contains("versions") {
        return within(keys, &LIST_VERSIONS_KEYS);
    }
    if v2 {
        return within(keys, &LIST_V2_KEYS);
    }
    within(keys, &LIST_V1_KEYS)
}
