use crate::internal::http as xhttp;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use s3lite_policy::domain::policy::condition;
use crate::cmd::condition_values::condition_value_source::ConditionValueSource;

pub const CONDITION_VALUE_FROM_HEADER: ConditionValueSource = 1 << 0;

pub const CONDITION_VALUE_FROM_QUERY: ConditionValueSource = 1 << 1;

// clientSuppliedConditionKeys records where each request-derived condition
// value actually comes from. Most x-amz-* values are headers, list parameters
// are query-only, and storage class retains the compatible query form consumed
// by object operations.
pub static CLIENT_SUPPLIED_CONDITION_KEYS: LazyLock<HashMap<&'static str, ConditionValueSource>> = LazyLock::new(|| {
    let mut m: HashMap<&'static str, ConditionValueSource> = HashMap::new();
    m.insert("prefix", CONDITION_VALUE_FROM_QUERY);
    m.insert("delimiter", CONDITION_VALUE_FROM_QUERY);
    m.insert("max-keys", CONDITION_VALUE_FROM_QUERY);
    // AWS explicitly excludes the query-string form from this policy key,
    // even though s3.lite may consume it separately while verifying a presign.
    m.insert("x-amz-content-sha256", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-copy-source", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-metadata-directive", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption-aws-kms-key-id", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-server-side-encryption-customer-algorithm", CONDITION_VALUE_FROM_HEADER);
    m.insert("x-amz-storage-class", CONDITION_VALUE_FROM_HEADER | CONDITION_VALUE_FROM_QUERY);
    m
});

// internalConditionKeys holds every other name a condition key can resolve to.
// Those name values s3.lite derives for itself - identity from the credential,
// time from the clock, transport from the connection - and a request must never
// write one, whether or not the server populated it this time round: a name the
// server left empty is as forgeable as one it filled in, and the condition
// reading it cannot tell the difference.
//
// Deriving the set from the condition keys rather than from what
// getConditionValues writes is what makes it complete. The engine reads by key
// name, so the key list is the attack surface; enumerating the writes misses
// every key the server has no value for, which is most of jwt: and ldap:. It
// also defaults new upstream keys to reserved, which is the safe direction.
//
// Reserving a name only removes it from the condition map. Request handling is
// untouched - a handler still reads its own query parameters and headers.
//
// aws:SourceIp is still only as trustworthy as the forwarding headers it is
// computed from, see the note on GetSourceIPFromHeaders.
pub static INTERNAL_CONDITION_KEYS: LazyLock<HashSet<String>> = LazyLock::new(|| {
    let mut keys: HashSet<String> = HashSet::with_capacity(2 * condition::ALL_SUPPORTED_KEYS.len());
    for key_name in condition::ALL_SUPPORTED_KEYS.iter() {
        let name = key_name.to_key().name();
        if CLIENT_SUPPLIED_CONDITION_KEYS.contains_key(name.as_str()) {
            continue;
        }
        // A condition key resolves against its exact name and falls back to the
        // canonical MIME form, so both spellings have to be held. This is also
        // what covers object lock, stored as Object-Lock-Mode and read as
        // s3:object-lock-mode.
        keys.insert(name.clone());
        keys.insert(xhttp::hdr::canonical_key(&name));
    }
    keys
});

// Tag conditions name one tag key each, so the variable forms are reserved by
// prefix; the bare names come from the loop above.
pub const INTERNAL_CONDITION_KEY_PREFIXES: [&str; 2] = ["ExistingObjectTag/", "RequestObjectTag/"];
