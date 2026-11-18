//! Resource and ResourceSet (resource.go, resourceset.go).
use super::*;
use crate::domain::kernel::wildcard;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::{Deref, DerefMut};

/// ResourceARNPrefix - resource S3 ARN prefix as per S3 specification.
pub const RESOURCE_ARN_PREFIX: &str = "arn:aws:s3:::";
/// ResourceARNS3TablesPrefix - resource prefix for Amazon S3 Tables resources.
pub const RESOURCE_ARNS3_TABLES_PREFIX: &str = "arn:aws:s3tables:::";
/// ResourceARNKMSPrefix is for KMS key resources. s3.lite specific API.
pub const RESOURCE_ARNKMS_PREFIX: &str = "arn:minio:kms:::";

/// ResourceARNType - ARN prefix type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct ResourceARNType(pub u32);

/// unknownARN - zero value for detecting errors.
pub const UNKNOWN_ARN: ResourceARNType = ResourceARNType(0);
/// ResourceARNS3 is the ARN prefix type for S3 resources.
pub const RESOURCE_ARNS3: ResourceARNType = ResourceARNType(1);
/// ResourceARNS3Tables is the ARN prefix type for Amazon S3 Tables resources.
pub const RESOURCE_ARNS3_TABLES: ResourceARNType = ResourceARNType(2);
/// ResourceARNKMS is the ARN prefix type for s3.lite KMS resources.
pub const RESOURCE_ARNKMS: ResourceARNType = ResourceARNType(3);
/// ResourceARNAll is the ARN '*'
pub const RESOURCE_ARN_ALL: ResourceARNType = ResourceARNType(4);

/// ARNPrefixToType - maps prefix to types (the map's content, in the order Go's init builds it).
pub static ARN_PREFIX_TO_TYPE: [(&str, ResourceARNType); 4] = [
    (RESOURCE_ARN_PREFIX, RESOURCE_ARNS3),
    (RESOURCE_ARNS3_TABLES_PREFIX, RESOURCE_ARNS3_TABLES),
    (RESOURCE_ARNKMS_PREFIX, RESOURCE_ARNKMS),
    ("*", RESOURCE_ARN_ALL),
];

impl ResourceARNType {
    /// String - the prefix of the type ("" for an unknown type).
    pub fn string(&self) -> &'static str {
        ARN_PREFIX_TO_TYPE.iter().find(|(_, kind)| kind == self).map(|(prefix, _)| *prefix).unwrap_or("")
    }
}

/// Resource - resource in policy statement.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Resource {
    pub pattern: String,
    pub type_: ResourceARNType,
}

/// NewResource - creates new resource with the default ARN type of S3.
pub fn new_resource(pattern: &str) -> Resource {
    Resource { pattern: pattern.to_string(), type_: RESOURCE_ARNS3 }
}

/// NewS3TablesResource - creates new resource with type S3 Tables
pub fn new_s3_tables_resource(pattern: &str) -> Resource {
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
pub(super) fn is_table_resource_string(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("bucket/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    !parts[0].is_empty() && (parts[1] == "table" || parts[1] == "view")
}

impl Resource {
    /// IsBareARN reports whether the resource names an ARN namespace but no resource within it.
    pub fn is_bare_arn(&self) -> bool {
        if self.type_ != RESOURCE_ARN_ALL || self.pattern == RESOURCE_ARN_ALL.string() {
            return false;
        }
        ARN_PREFIX_TO_TYPE.iter().any(|(prefix, _)| *prefix == self.pattern)
    }

    fn is_kms(&self) -> bool {
        self.type_ == RESOURCE_ARNKMS || self.type_ == RESOURCE_ARN_ALL
    }

    fn is_s3(&self) -> bool {
        self.type_ == RESOURCE_ARNS3 || self.type_ == RESOURCE_ARN_ALL
    }

    fn is_table(&self) -> bool {
        self.type_ == RESOURCE_ARNS3_TABLES || self.type_ == RESOURCE_ARN_ALL
    }

    pub(super) fn is_bucket_pattern(&self) -> bool {
        !self.pattern.contains('/') || self.pattern == "*"
    }

    pub(super) fn is_object_pattern(&self) -> bool {
        self.pattern.contains('/') || self.pattern.contains('*')
    }

    /// IsValid - checks whether Resource is valid or not.
    pub fn is_valid(&self) -> bool {
        if self.type_ == UNKNOWN_ARN {
            return false;
        }
        if (self.is_s3() || self.is_table()) && self.pattern.starts_with('/') {
            return false;
        }
        if self.is_kms() && self.pattern.contains(['/', '\\', '.']) {
            return false;
        }
        self.pattern != ""
    }

    /// MatchResource - matches object name with resource pattern only.
    pub fn match_resource(&self, resource: &str) -> bool {
        self.match_(resource, &HashMap::new())
    }

    /// Match - matches object name with resource pattern, including specific conditionals.
    pub fn match_(&self, resource: &str, condition_values: &HashMap<String, Vec<String>>) -> bool {
        // Happy path, with no replacements
        let pattern = match self.pattern.find('$') {
            None => std::borrow::Cow::Borrowed(self.pattern.as_str()),
            Some(index) => std::borrow::Cow::Owned(substitute_variables(&self.pattern, index, condition_values)),
        };
        let cp = path_clean(resource);
        if cp != "." && cp == pattern.as_ref() {
            return true;
        }
        wildcard::match_(&pattern, resource)
    }

    /// Validate - validates Resource.
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.is_valid() {
            return Err(perr!("invalid resource"));
        }
        Ok(())
    }

    /// ValidateBucket - validates that given bucketName is matched by Resource.
    pub fn validate_bucket(&self, bucket_name: &str) -> Result<()> {
        if !self.is_valid() {
            return Err(perr!("invalid resource"));
        }
        // For the resource to match the bucket, there are two cases: the whole resource pattern must match the
        // bucket name, or the bucket name followed by '/' must match as a prefix of the resource pattern.
        if !wildcard::match_(&self.pattern, bucket_name)
            && !wildcard::match_as_pattern_prefix(&self.pattern, &format!("{}/", bucket_name))
        {
            return Err(perr!("bucket name does not match"));
        }
        Ok(())
    }

    /// String - the ARN prefix of the type followed by the pattern.
    pub fn string(&self) -> String {
        format!("{}{}", self.type_.string(), self.pattern)
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if !self.is_valid() {
            return Err(format!("invalid resource {}", self.string()));
        }
        marshal_string(&self.string(), out);
        Ok(())
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// substitute_variables - the ${key} replacement of Resource.Match: only the CommonKeys are replaced, with the
/// first request value of the key when it is non-empty (Go indexes `rvalues[0]` and panics on an empty list;
/// here an empty list means no replacement).
fn substitute_variables(pattern: &str, index: usize, values: &HashMap<String, Vec<String>>) -> String {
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

/// ResourceSet - set of resources in policy statement.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceSet(pub BTreeSet<Resource>);

impl Deref for ResourceSet {
    type Target = BTreeSet<Resource>;
    fn deref(&self) -> &BTreeSet<Resource> {
        &self.0
    }
}
impl DerefMut for ResourceSet {
    fn deref_mut(&mut self) -> &mut BTreeSet<Resource> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a ResourceSet {
    type Item = &'a Resource;
    type IntoIter = std::collections::btree_set::Iter<'a, Resource>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for ResourceSet {
    type Item = Resource;
    type IntoIter = std::collections::btree_set::IntoIter<Resource>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// IntoResourceList - variadic helper for `NewResourceSet`.
pub trait IntoResourceList {
    fn into_resource_list(self) -> Vec<Resource>;
}
impl IntoResourceList for Resource {
    fn into_resource_list(self) -> Vec<Resource> {
        vec![self]
    }
}
impl IntoResourceList for Vec<Resource> {
    fn into_resource_list(self) -> Vec<Resource> {
        self
    }
}
impl<const N: usize> IntoResourceList for [Resource; N] {
    fn into_resource_list(self) -> Vec<Resource> {
        self.into_iter().collect()
    }
}
impl IntoResourceList for () {
    fn into_resource_list(self) -> Vec<Resource> {
        Vec::new()
    }
}

/// NewResourceSet - creates new resource set.
pub fn new_resource_set<T: IntoResourceList>(resources: T) -> ResourceSet {
    ResourceSet(resources.into_resource_list().into_iter().collect())
}

/// NewResourceStrings - creates new resource set from strings.
pub fn new_resource_strings(resources: &[&str]) -> ResourceSet {
    ResourceSet(resources.iter().map(|pattern| new_resource(pattern)).collect())
}

impl ResourceSet {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

    /// BucketResourceExists - checks if at least one bucket resource exists in the set.
    pub fn bucket_resource_exists(&self) -> bool {
        self.0.iter().any(Resource::is_bucket_pattern)
    }

    /// ObjectResourceExists - checks if at least one object resource exists in the set.
    pub fn object_resource_exists(&self) -> bool {
        self.0.iter().any(Resource::is_object_pattern)
    }

    /// Add - adds resource to resource set.
    pub fn add_entry(&mut self, resource: Resource) {
        self.0.insert(resource);
    }

    /// Equals - checks whether given resource set is equal to current resource set or not.
    pub fn equals(&self, other: &ResourceSet) -> bool {
        self.0 == other.0
    }

    /// Intersection - returns resources available in both ResourceSet.
    pub fn intersection(&self, other: &ResourceSet) -> ResourceSet {
        ResourceSet(self.0.intersection(&other.0).cloned().collect())
    }

    /// MatchResource - matches object name with resource patterns only.
    pub fn match_resource(&self, resource: &str) -> bool {
        self.0.iter().any(|member| member.match_resource(resource))
    }

    /// Match - matches object name with anyone of resource pattern in resource set.
    pub fn match_(&self, resource: &str, condition_values: &HashMap<String, Vec<String>>) -> bool {
        self.0.iter().any(|member| member.match_(resource, condition_values))
    }

    /// String - fmt.Sprintf("%v", sorted resource strings).
    pub fn string(&self) -> String {
        let mut texts: Vec<String> = self.0.iter().map(Resource::string).collect();
        texts.sort();
        format!("[{}]", texts.join(" "))
    }

    /// ToSlice - returns slice of resources from the resource set.
    pub fn to_slice(&self) -> Vec<Resource> {
        self.0.iter().cloned().collect()
    }

    /// Clone clones ResourceSet structure
    pub fn duplicate(&self) -> ResourceSet {
        self.clone()
    }

    /// ValidateStrict rejects resources tolerated only when loading existing policies.
    pub fn validate_strict(&self) -> Result<()> {
        for resource in self.0.iter() {
            if resource.is_bare_arn() {
                return Err(perr!(
                    "invalid resource '{}' - an ARN prefix with no resource after it does not name a resource; specify a resource, or use '{}*' to mean every resource under that prefix",
                    resource.pattern,
                    resource.pattern
                ));
            }
        }
        Ok(())
    }

    fn validate_with(&self, ok: fn(&Resource) -> bool, what: &str) -> Result<()> {
        for resource in self.0.iter() {
            if !ok(resource) {
                return Err(perr!("resource '{}' type is not {}", resource, what));
            }
            resource.ensure_valid()?;
        }
        Ok(())
    }

    /// ValidateS3 - validates ResourceSet is S3.
    pub fn validate_s3(&self) -> Result<()> {
        self.validate_with(Resource::is_s3, "S3")
    }

    /// ValidateKMS - validates ResourceSet is KMS.
    pub fn validate_kms(&self) -> Result<()> {
        self.validate_with(Resource::is_kms, "KMS")
    }

    /// ValidateTable - validates ResourceSet is S3 Tables.
    pub fn validate_table(&self) -> Result<()> {
        self.validate_with(Resource::is_table, "S3 Tables")
    }

    /// ValidateVectors - validates ResourceSet for S3 Vectors (S3 ARN format).
    pub fn validate_vectors(&self) -> Result<()> {
        self.validate_with(Resource::is_s3, "S3")
    }

    /// Validate - the S3 validation (name of the earlier port).
    pub fn ensure_valid(&self) -> Result<()> {
        self.validate_s3()
    }

    /// ValidateBucket - validates ResourceSet is for given bucket or not.
    pub fn validate_bucket(&self, bucket_name: &str) -> Result<()> {
        for resource in self.0.iter() {
            resource.validate_bucket(bucket_name)?;
        }
        Ok(())
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        out.push('[');
        for (i, resource) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            resource.marshal(out)?;
        }
        out.push(']');
        Ok(())
    }
}
