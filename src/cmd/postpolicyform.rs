//! PORT OF go-src/cmd/postpolicyform.go (358 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::io::Read;
use once_cell::sync::Lazy;
use chrono::{DateTime, Utc};
use crate::vendor::net_http as http;
use crate::s3_client::pkg::encrypt;
use crate::s3_client::pkg::set;
use crate::internal::http as xhttp;
use crate::internal::s3select::jstream;

// startWithConds - map which indicates if a given condition supports starts-with policy operator
pub static startsWithConds: Lazy<HashMap<&'static str, bool>> = Lazy::new(|| {
    HashMap::from([
        ("$acl", true),
        ("$bucket", false),
        ("$cache-control", true),
        ("$content-type", true),
        ("$content-disposition", true),
        ("$content-encoding", true),
        ("$expires", true),
        ("$key", true),
        ("$success_action_redirect", true),
        ("$redirect", true),
        ("$success_action_status", true),
        ("$x-amz-algorithm", false),
        ("$x-amz-credential", false),
        ("$x-amz-date", false),
        ("$tagging", false),
    ])
});

// Add policy conditionals.
pub const policyCondEqual: &str = "eq";
pub const policyCondStartsWith: &str = "starts-with";
pub const policyCondContentLength: &str = "content-length-range";

// toString - Safely convert interface to string without causing panic.
pub fn toString(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(v) => v.clone(),
        _ => String::new(),
    }
}

// toLowerString - safely convert interface to lower string
pub fn toLowerString(val: &serde_json::Value) -> String {
    toString(val).to_lowercase()
}

// toInteger _ Safely convert interface to integer without causing panic.
pub fn toInteger(val: &serde_json::Value) -> Result<i64> {
    match val {
        serde_json::Value::Number(v) => {
            // float64 / int64 / int
            if let Some(i) = v.as_i64() {
                Ok(i)
            } else {
                Ok(v.as_f64().unwrap_or(0.0) as i64)
            }
        }
        serde_json::Value::String(v) => {
            let i = v.parse::<i64>()?;
            Ok(i)
        }
        _ => Err(anyhow!("Invalid number format")),
    }
}

// isString - Safely check if val is of type string without causing panic.
pub fn isString(val: &serde_json::Value) -> bool {
    matches!(val, serde_json::Value::String(_))
}

// reflect.TypeOf(..).String() of a decoded JSON value
fn reflectTypeString(val: &serde_json::Value) -> &'static str {
    match val {
        serde_json::Value::Object(_) => "map[string]interface {}",
        serde_json::Value::Array(_) => "[]interface {}",
        serde_json::Value::String(_) => "string",
        serde_json::Value::Number(_) => "float64",
        serde_json::Value::Bool(_) => "bool",
        serde_json::Value::Null => "<nil>",
    }
}

// ContentLengthRange - policy content-length-range field.
#[derive(Debug, Clone, Default)]
pub struct contentLengthRange {
    pub Min: i64,
    pub Max: i64,
    pub Valid: bool, // If content-length-range was part of policy
}

// anonymous struct { Operator, Key, Value string } in PostPolicyForm.Conditions.Policies
#[derive(Debug, Clone, Default)]
pub struct PostPolicyFormConditionsPolicy {
    pub Operator: String,
    pub Key: String,
    pub Value: String,
}

// anonymous struct in PostPolicyForm.Conditions
#[derive(Debug, Clone, Default)]
pub struct PostPolicyFormConditions {
    pub Policies: Vec<PostPolicyFormConditionsPolicy>,
    pub ContentLengthRange: contentLengthRange,
}

// PostPolicyForm provides strict static type conversion and validation for Amazon S3's POST policy JSON string.
#[derive(Debug, Clone)]
pub struct PostPolicyForm {
    pub Expiration: crate::domain::kernel::gotime::Time, // Expiration date and time of the POST policy.
    pub Conditions: PostPolicyFormConditions, // Conditional policy structure.
}

impl Default for PostPolicyForm {
    fn default() -> Self {
        PostPolicyForm { Expiration: crate::domain::kernel::gotime::Time::default(), Conditions: PostPolicyFormConditions::default() }
    }
}

// implemented to ensure that duplicate keys in JSON
// are merged together into a single JSON key, also
// to remove any extraneous JSON bodies.
//
// Go stdlib doesn't support parsing JSON with duplicate
// keys, so we need to use this technique to merge the
// keys.
pub fn sanitizePolicy(r: Box<dyn Read + Send>) -> Result<Box<dyn Read + Send>> {
    let mut buf: Vec<u8> = Vec::new();
    let mut d = jstream::NewDecoder(r, 0).ObjectAsKVS().MaxDepth(10);
    let mut sset: HashSet<String> = HashSet::new();
    for mv in d.Stream().iter() {
        if mv.ValueType == jstream::Object {
            // This is a JSON object type (that preserves key order)
            let kvs = jstream::KVSFromValue(&mv.Value);
            // TODO(port): Go does `mv.Value.(jstream.KVS)` type assertion; the ordered KVS is rebuilt from the value here
            for kv in kvs.0.iter() {
                if sset.contains(&kv.Key) {
                    // Reject duplicate conditions or expiration.
                    return Err(anyhow!("input policy has multiple {}, please fix your client code", kv.Key));
                }
                sset.insert(kv.Key.clone());
            }
            // e.Encode(kvs)
            if let Ok(b) = kvs.MarshalJSON() {
                buf.extend_from_slice(&b);
                buf.push(b'\n');
            }
        }
    }
    if let Some(err) = d.Err() {
        return Err(err);
    }
    Ok(Box::new(std::io::Cursor::new(buf)))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct rawPolicyT {
    #[serde(rename = "expiration", default)]
    Expiration: String,
    #[serde(rename = "conditions", default)]
    Conditions: Vec<serde_json::Value>,
}

// parsePostPolicyForm - Parse JSON policy string into typed PostPolicyForm structure.
pub fn parsePostPolicyForm(r: &mut dyn Read) -> Result<PostPolicyForm> {
    // TODO(port): sanitizePolicy takes ownership of an owned reader; buffer the input
    let mut inbuf: Vec<u8> = Vec::new();
    r.read_to_end(&mut inbuf)?;
    let reader = sanitizePolicy(Box::new(std::io::Cursor::new(inbuf)))?;

    // Convert po into interfaces and
    // perform strict type conversion using reflection.
    // d.DisallowUnknownFields() is expressed with #[serde(deny_unknown_fields)]
    // encoding/json matches object keys case-insensitively ("CONDITIONS" is accepted): normalize the two known keys.
    let mut rawValue: serde_json::Value = serde_json::from_reader(reader)?;
    if let serde_json::Value::Object(m) = &mut rawValue {
        let keys: Vec<String> = m.keys().cloned().collect();
        for k in keys {
            let lk = k.to_lowercase();
            if (lk == "expiration" || lk == "conditions") && k != lk && !m.contains_key(&lk) {
                if let Some(v) = m.remove(&k) {
                    m.insert(lk, v);
                }
            }
        }
    }
    let rawPolicy: rawPolicyT = serde_json::from_value(rawValue)?;

    let mut parsedPolicy = PostPolicyForm::default();

    // Parse expiry time.
    // Go's RFC3339 layout has a literal 'T' (chrono also accepts a space or 't' there)
    if rawPolicy.Expiration.as_bytes().get(10) != Some(&b'T') {
        return Err(anyhow!("parsing time {:?} as \"2006-01-02T15:04:05.999999999Z07:00\": cannot parse as \"T\"", rawPolicy.Expiration));
    }
    parsedPolicy.Expiration = crate::domain::kernel::gotime::Time(DateTime::parse_from_rfc3339(&rawPolicy.Expiration)?.with_timezone(&Utc));

    // Parse conditions.
    for val in rawPolicy.Conditions.iter() {
        match val {
            serde_json::Value::Object(condt) => {
                // Handle key:value map types.
                for (k, v) in condt.iter() {
                    if !isString(v) {
                        // Pre-check value type.
                        // All values must be of type string.
                        return Err(anyhow!("Unknown type {} of conditional field value {:?} found in POST policy form", reflectTypeString(val), condt));
                    }
                    // {"acl": "public-read" } is an alternate way to indicate - [ "eq", "$acl", "public-read" ]
                    // In this case we will just collapse this into "eq" for all use cases.
                    parsedPolicy.Conditions.Policies.push(PostPolicyFormConditionsPolicy {
                        Operator: policyCondEqual.to_string(),
                        Key: "$".to_string() + &k.to_lowercase(),
                        Value: toString(v),
                    });
                }
            }
            serde_json::Value::Array(condt) => {
                // Handle array types.
                if condt.len() != 3 {
                    // Return error if we have insufficient elements.
                    return Err(anyhow!("Malformed conditional fields {:?} of type {} found in POST policy form", condt, reflectTypeString(val)));
                }
                let c0 = toLowerString(&condt[0]);
                if c0 == policyCondEqual || c0 == policyCondStartsWith {
                    for v in condt.iter() {
                        // Pre-check all values for type.
                        if !isString(v) {
                            // All values must be of type string.
                            return Err(anyhow!("Unknown type {} of conditional field value {:?} found in POST policy form", reflectTypeString(val), condt));
                        }
                    }
                    let (operator, matchType, value) = (toLowerString(&condt[0]), toLowerString(&condt[1]), toString(&condt[2]));
                    if !matchType.starts_with("$") {
                        return Err(anyhow!("Invalid according to Policy: Policy Condition failed: [{}, {}, {}]", operator, matchType, value));
                    }
                    parsedPolicy.Conditions.Policies.push(PostPolicyFormConditionsPolicy {
                        Operator: operator,
                        Key: matchType,
                        Value: value,
                    });
                } else if c0 == policyCondContentLength {
                    let minLen = toInteger(&condt[1])?;

                    let maxLen = toInteger(&condt[2])?;

                    parsedPolicy.Conditions.ContentLengthRange = contentLengthRange {
                        Min: minLen,
                        Max: maxLen,
                        Valid: true,
                    };
                } else {
                    // Condition should be valid.
                    return Err(anyhow!("Unknown type {} of conditional field value {:?} found in POST policy form", reflectTypeString(val), condt));
                }
            }
            condt => {
                return Err(anyhow!("Unknown field {:?} of type {} found in POST policy form", condt, reflectTypeString(condt)));
            }
        }
    }
    Ok(parsedPolicy)
}

// checkPolicyCond returns a boolean to indicate if a condition is satisfied according
// to the passed operator
pub fn checkPolicyCond(op: &str, input1: &str, input2: &str) -> bool {
    match op {
        policyCondEqual => return input1 == input2,
        policyCondStartsWith => return input1.starts_with(input2),
        _ => {}
    }
    false
}

// S3 docs: "Each form field that you specify in a form (except x-amz-signature, file, policy, and field names
// that have an x-ignore- prefix) must appear in the list of conditions."
// https://docs.aws.amazon.com/AmazonS3/latest/API/sigv4-HTTPPOSTConstructPolicy.html
// keyInPolicyExceptions - list of keys that, when present in the form, can be missing in the conditions of the policy.
pub static keyInPolicyExceptions: Lazy<HashMap<&'static str, bool>> = Lazy::new(|| {
    HashMap::from([
        (xhttp::AmzSignature, true),
        ("File", true),
        ("Policy", true),
        // s3.lite specific exceptions to the general S3 rule above.
        (encrypt::SseKmsKeyID, true),
        (encrypt::SseEncryptionContext, true),
        (encrypt::SseCustomerAlgorithm, true),
        (encrypt::SseCustomerKey, true),
        (encrypt::SseCustomerKeyMD5, true),
    ])
});

// checkPostPolicy - apply policy conditions and validate input values.
// Note that content-length-range is checked in the API handler function PostPolicyBucketHandler.
// formValues is the already-canonicalized form values from the POST request.
pub fn checkPostPolicy(formValues: &http::Header, postPolicyForm: &PostPolicyForm) -> Result<()> {
    // Check if policy document expiry date is still not reached
    if !(postPolicyForm.Expiration > UTCNow()) {
        return Err(anyhow!("Invalid according to Policy: Policy expired"));
    }

    // mustFindInPolicy is a map to list all the keys that we must find in the policy as
    // we process it below. At the end of checkPostPolicy function, if any key is left in
    // this map, that's an error.
    let mut mustFindInPolicy: HashMap<String, Vec<String>> = HashMap::with_capacity(formValues.len());
    for (key, values) in formValues.iter() {
        if keyInPolicyExceptions.get(key.as_str()).copied().unwrap_or(false) || key.starts_with("X-Ignore-") {
            continue;
        }
        mustFindInPolicy.insert(key.clone(), values.clone());
    }

    // Iterate over policy conditions and check them against received form fields
    for policy in postPolicyForm.Conditions.Policies.iter() {
        // Form fields names are in canonical format, convert conditions names
        // to canonical for simplification purpose, so `$key` will become `Key`
        let formCanonicalName = http::CanonicalHeaderKey(policy.Key.strip_prefix("$").unwrap_or(&policy.Key));

        // Operator for the current policy condition
        let op = policy.Operator.as_str();

        // Multiple values are not allowed for a single form field
        if mustFindInPolicy.get(&formCanonicalName).map(|v| v.len()).unwrap_or(0) >= 2 {
            return Err(anyhow!("Invalid according to Policy: Policy Condition failed: [{}, {}, {}]. FormValues have multiple values: [{}]", op, policy.Key, policy.Value, mustFindInPolicy[&formCanonicalName].join(", ")));
        }

        // If the current policy condition is known
        if let Some(startsWithSupported) = startsWithConds.get(policy.Key.as_str()) {
            // Check if the current condition supports starts-with operator
            if op == policyCondStartsWith && !*startsWithSupported {
                return Err(anyhow!("Invalid according to Policy: Policy Condition failed"));
            }
            // Check if current policy condition is satisfied
            if !checkPolicyCond(op, &formValues.Get(&formCanonicalName), &policy.Value) {
                return Err(anyhow!("Invalid according to Policy: Policy Condition failed"));
            }
        } else if policy.Key.starts_with("$x-amz-meta-") || policy.Key.starts_with("$x-amz-") {
            // This covers all conditions X-Amz-Meta-* and X-Amz-*
            // Check if policy condition is satisfied
            if !checkPolicyCond(op, &formValues.Get(&formCanonicalName), &policy.Value) {
                return Err(anyhow!("Invalid according to Policy: Policy Condition failed: [{}, {}, {}]", op, policy.Key, policy.Value));
            }
        }
        mustFindInPolicy.remove(&formCanonicalName);
    }

    // For SignV2 - Signature/AWSAccessKeyId fields do not need to be in the policy
    if formValues.contains_key(xhttp::AmzSignatureV2) {
        mustFindInPolicy.remove(xhttp::AmzSignatureV2);
        let mut found: Option<String> = None;
        for k in mustFindInPolicy.keys() {
            // case-insensitivity for AWSAccessKeyId
            if k.eq_ignore_ascii_case(xhttp::AmzAccessKeyID) {
                found = Some(k.clone());
                break;
            }
        }
        if let Some(k) = found {
            mustFindInPolicy.remove(&k);
        }
    }

    // Check mustFindInPolicy to see if any key is left, if so, it was not found in policy and we return an error.
    if mustFindInPolicy.len() != 0 {
        let mut logKeys: Vec<String> = Vec::with_capacity(mustFindInPolicy.len());
        for key in mustFindInPolicy.keys() {
            logKeys.push(key.clone());
        }
        return Err(anyhow!("Each form field that you specify in a form must appear in the list of policy conditions. {:?} not specified in the policy.", logKeys.join(", ")));
    }

    Ok(())
}
