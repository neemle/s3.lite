//! Resource and ResourceSet (resource.go, resourceset.go).
use super::*;
use crate::domain::kernel::wildcard;
use std::collections::BTreeSet;
use std::fmt;
use std::ops::{Deref, DerefMut};

/// ResourceARNPrefix - resource S3 ARN prefix as per S3 specification.
pub const ResourceARNPrefix: &str = "arn:aws:s3:::";
/// ResourceARNS3TablesPrefix - resource prefix for Amazon S3 Tables resources.
pub const ResourceARNS3TablesPrefix: &str = "arn:aws:s3tables:::";
/// ResourceARNKMSPrefix is for KMS key resources. s3.lite specific API.
pub const ResourceARNKMSPrefix: &str = "arn:minio:kms:::";

/// ResourceARNType - ARN prefix type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct ResourceARNType(pub u32);

/// unknownARN - zero value for detecting errors.
pub const unknownARN: ResourceARNType = ResourceARNType(0);
/// ResourceARNS3 is the ARN prefix type for S3 resources.
pub const ResourceARNS3: ResourceARNType = ResourceARNType(1);
/// ResourceARNS3Tables is the ARN prefix type for Amazon S3 Tables resources.
pub const ResourceARNS3Tables: ResourceARNType = ResourceARNType(2);
/// ResourceARNKMS is the ARN prefix type for s3.lite KMS resources.
pub const ResourceARNKMS: ResourceARNType = ResourceARNType(3);
/// ResourceARNAll is the ARN '*'
pub const ResourceARNAll: ResourceARNType = ResourceARNType(4);

/// ARNPrefixToType - maps prefix to types (the map's content, in the order Go's init builds it).
pub static ARNPrefixToType: [(&str, ResourceARNType); 4] = [
    (ResourceARNPrefix, ResourceARNS3),
    (ResourceARNS3TablesPrefix, ResourceARNS3Tables),
    (ResourceARNKMSPrefix, ResourceARNKMS),
    ("*", ResourceARNAll),
];

impl ResourceARNType {
    /// String - the prefix of the type ("" for an unknown type).
    pub fn String(&self) -> &'static str {
        ARNPrefixToType.iter().find(|(_, t)| t == self).map(|(p, _)| *p).unwrap_or("")
    }
}

/// Resource - resource in policy statement.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Resource {
    pub Pattern: String,
    pub Type: ResourceARNType,
}

/// NewResource - creates new resource with the default ARN type of S3.
pub fn NewResource(pattern: &str) -> Resource {
    Resource { Pattern: pattern.to_string(), Type: ResourceARNS3 }
}

/// NewKMSResource - creates new resource with type KMS
pub fn NewKMSResource(pattern: &str) -> Resource {
    Resource { Pattern: pattern.to_string(), Type: ResourceARNKMS }
}

/// NewS3TablesResource - creates new resource with type S3 Tables
pub fn NewS3TablesResource(pattern: &str) -> Resource {
    Resource { Pattern: pattern.to_string(), Type: ResourceARNS3Tables }
}

/// ParseResource - parses string to Resource.
pub fn ParseResource(s: &str) -> Result<Resource> {
    let mut r = Resource::default();
    for (k, v) in ARNPrefixToType.iter() {
        if s == *k {
            // all pattern
            r.Type = ResourceARNAll;
            r.Pattern = k.to_string();
            continue;
        }
        if let Some(rem) = s.strip_prefix(*k) {
            r.Type = *v;
            r.Pattern = rem.to_string();
            break;
        }
    }
    if r.Type == unknownARN {
        return Err(perr!("invalid resource '{}'", s));
    }
    if r.Pattern.starts_with('/') {
        return Err(perr!("invalid resource '{}' - starts with '/' will not match a bucket", s));
    }
    Ok(r)
}

/// isTableResourceString - reports whether s has the form bucket/<bucket-name>/(table|view)[/<id>].
pub(super) fn isTableResourceString(s: &str) -> bool {
    let rest = match s.strip_prefix("bucket/") {
        Some(r) => r,
        None => return false,
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return false;
    }
    !parts[0].is_empty() && (parts[1] == "table" || parts[1] == "view")
}

impl Resource {
    /// IsBareARN reports whether the resource names an ARN namespace but no resource within it.
    pub fn IsBareARN(&self) -> bool {
        if self.Type != ResourceARNAll || self.Pattern == ResourceARNAll.String() {
            return false;
        }
        ARNPrefixToType.iter().any(|(p, _)| *p == self.Pattern)
    }

    fn isKMS(&self) -> bool {
        self.Type == ResourceARNKMS || self.Type == ResourceARNAll
    }

    fn isS3(&self) -> bool {
        self.Type == ResourceARNS3 || self.Type == ResourceARNAll
    }

    fn isTable(&self) -> bool {
        self.Type == ResourceARNS3Tables || self.Type == ResourceARNAll
    }

    pub(super) fn isBucketPattern(&self) -> bool {
        !self.Pattern.contains('/') || self.Pattern == "*"
    }

    pub(super) fn isObjectPattern(&self) -> bool {
        self.Pattern.contains('/') || self.Pattern.contains('*')
    }

    /// IsBucketPattern - IsBucketPattern of the earlier port: the pattern names a bucket only.
    pub fn IsBucketPattern(&self) -> bool {
        self.isBucketPattern()
    }

    /// IsValid - checks whether Resource is valid or not.
    pub fn IsValid(&self) -> bool {
        if self.Type == unknownARN {
            return false;
        }
        if (self.isS3() || self.isTable()) && self.Pattern.starts_with('/') {
            return false;
        }
        if self.isKMS() && self.Pattern.contains(['/', '\\', '.']) {
            return false;
        }
        self.Pattern != ""
    }

    /// MatchResource - matches object name with resource pattern only.
    pub fn MatchResource(&self, resource: &str) -> bool {
        self.Match(resource, &HashMap::new())
    }

    /// Match - matches object name with resource pattern, including specific conditionals.
    pub fn Match(&self, resource: &str, conditionValues: &HashMap<String, Vec<String>>) -> bool {
        // Happy path, with no replacements
        let pattern = match self.Pattern.find('$') {
            None => std::borrow::Cow::Borrowed(self.Pattern.as_str()),
            Some(idx) => std::borrow::Cow::Owned(substitute_variables(&self.Pattern, idx, conditionValues)),
        };
        let cp = path_clean(resource);
        if cp != "." && cp == pattern.as_ref() {
            return true;
        }
        wildcard::Match(&pattern, resource)
    }

    /// Validate - validates Resource.
    pub fn Validate(&self) -> Result<()> {
        if !self.IsValid() {
            return Err(perr!("invalid resource"));
        }
        Ok(())
    }

    /// ValidateBucket - validates that given bucketName is matched by Resource.
    pub fn ValidateBucket(&self, bucketName: &str) -> Result<()> {
        if !self.IsValid() {
            return Err(perr!("invalid resource"));
        }
        // For the resource to match the bucket, there are two cases: the whole resource pattern must match the
        // bucket name, or the bucket name followed by '/' must match as a prefix of the resource pattern.
        if !wildcard::Match(&self.Pattern, bucketName)
            && !wildcard::MatchAsPatternPrefix(&self.Pattern, &format!("{}/", bucketName))
        {
            return Err(perr!("bucket name does not match"));
        }
        Ok(())
    }

    /// String - the ARN prefix of the type followed by the pattern.
    pub fn String(&self) -> String {
        format!("{}{}", self.Type.String(), self.Pattern)
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        if !self.IsValid() {
            return Err(format!("invalid resource {}", self.String()));
        }
        marshal_string(&self.String(), out);
        Ok(())
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

/// substitute_variables - the ${key} replacement of Resource.Match: only the CommonKeys are replaced, with the
/// first request value of the key when it is non-empty (Go indexes `rvalues[0]` and panics on an empty list;
/// here an empty list means no replacement).
fn substitute_variables(pattern: &str, idx: usize, values: &HashMap<String, Vec<String>>) -> String {
    let mut pat: Vec<u8> = Vec::with_capacity(pattern.len());
    pat.extend_from_slice(&pattern.as_bytes()[..idx]);
    let mut remain = &pattern.as_bytes()[idx..];
    while !remain.is_empty() {
        let val = remain[0];
        if val != b'$' || remain.len() < 3 {
            pat.push(val);
            remain = &remain[1..];
            continue;
        }
        let key_ends = remain.iter().position(|b| *b == b'}');
        // If no curly brackets, emit as-is.
        let key_ends = match key_ends {
            Some(e) if remain[1] == b'{' => e,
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
    if condition::is_common_key(&ckey.0) {
        if let Some(first) = values.get(&ckey.Name()).and_then(|r| r.first()).filter(|v| !v.is_empty()) {
            pat.extend_from_slice(first.as_bytes());
            return;
        }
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
pub fn NewResourceSet<T: IntoResourceList>(resources: T) -> ResourceSet {
    ResourceSet(resources.into_resource_list().into_iter().collect())
}

/// NewResourceStrings - creates new resource set from strings.
pub fn NewResourceStrings(resources: &[&str]) -> ResourceSet {
    ResourceSet(resources.iter().map(|r| NewResource(r)).collect())
}

impl ResourceSet {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }

    /// BucketResourceExists - checks if at least one bucket resource exists in the set.
    pub fn BucketResourceExists(&self) -> bool {
        self.0.iter().any(|r| r.isBucketPattern())
    }

    /// ObjectResourceExists - checks if at least one object resource exists in the set.
    pub fn ObjectResourceExists(&self) -> bool {
        self.0.iter().any(|r| r.isObjectPattern())
    }

    /// Add - adds resource to resource set.
    pub fn Add(&mut self, r: Resource) {
        self.0.insert(r);
    }

    /// Equals - checks whether given resource set is equal to current resource set or not.
    pub fn Equals(&self, other: &ResourceSet) -> bool {
        self.0 == other.0
    }

    /// Intersection - returns resources available in both ResourceSet.
    pub fn Intersection(&self, other: &ResourceSet) -> ResourceSet {
        ResourceSet(self.0.intersection(&other.0).cloned().collect())
    }

    /// MatchResource - matches object name with resource patterns only.
    pub fn MatchResource(&self, resource: &str) -> bool {
        self.0.iter().any(|r| r.MatchResource(resource))
    }

    /// Match - matches object name with anyone of resource pattern in resource set.
    pub fn Match(&self, resource: &str, conditionValues: &HashMap<String, Vec<String>>) -> bool {
        self.0.iter().any(|r| r.Match(resource, conditionValues))
    }

    /// String - fmt.Sprintf("%v", sorted resource strings).
    pub fn String(&self) -> String {
        let mut v: Vec<String> = self.0.iter().map(|r| r.String()).collect();
        v.sort();
        format!("[{}]", v.join(" "))
    }

    /// ToSlice - returns slice of resources from the resource set.
    pub fn ToSlice(&self) -> Vec<Resource> {
        self.0.iter().cloned().collect()
    }

    /// Clone clones ResourceSet structure
    pub fn Clone(&self) -> ResourceSet {
        self.clone()
    }

    /// ValidateStrict rejects resources tolerated only when loading existing policies.
    pub fn ValidateStrict(&self) -> Result<()> {
        for resource in self.0.iter() {
            if resource.IsBareARN() {
                return Err(perr!(
                    "invalid resource '{}' - an ARN prefix with no resource after it does not name a resource; specify a resource, or use '{}*' to mean every resource under that prefix",
                    resource.Pattern,
                    resource.Pattern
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
            resource.Validate()?;
        }
        Ok(())
    }

    /// ValidateS3 - validates ResourceSet is S3.
    pub fn ValidateS3(&self) -> Result<()> {
        self.validate_with(|r| r.isS3(), "S3")
    }

    /// ValidateKMS - validates ResourceSet is KMS.
    pub fn ValidateKMS(&self) -> Result<()> {
        self.validate_with(|r| r.isKMS(), "KMS")
    }

    /// ValidateTable - validates ResourceSet is S3 Tables.
    pub fn ValidateTable(&self) -> Result<()> {
        self.validate_with(|r| r.isTable(), "S3 Tables")
    }

    /// ValidateVectors - validates ResourceSet for S3 Vectors (S3 ARN format).
    pub fn ValidateVectors(&self) -> Result<()> {
        self.validate_with(|r| r.isS3(), "S3")
    }

    /// Validate - the S3 validation (name of the earlier port).
    pub fn Validate(&self) -> Result<()> {
        self.ValidateS3()
    }

    /// ValidateBucket - validates ResourceSet is for given bucket or not.
    pub fn ValidateBucket(&self, bucketName: &str) -> Result<()> {
        for resource in self.0.iter() {
            resource.ValidateBucket(bucketName)?;
        }
        Ok(())
    }

    pub(super) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        out.push('[');
        for (i, r) in self.0.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            r.marshal(out)?;
        }
        out.push(']');
        Ok(())
    }
}
