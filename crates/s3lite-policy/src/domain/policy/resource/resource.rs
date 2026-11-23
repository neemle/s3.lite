use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::constants::{ARN_PREFIX_TO_TYPE, RESOURCE_ARNKMS, RESOURCE_ARNS3, RESOURCE_ARNS3_TABLES, RESOURCE_ARN_ALL, UNKNOWN_ARN};
use crate::domain::policy::resource::resource_arn_type::ResourceARNType;
use crate::domain::policy::resource::resource_s3::substitute_variables;
use crate::domain::policy::resource::into_resource_list::IntoResourceList;

/// Resource - resource in policy statement.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Resource {
    pub pattern: String,
    pub type_: ResourceARNType,
}

impl Resource {
/// IsBareARN reports whether the resource names an ARN namespace but no resource within it.
    pub fn is_bare_arn(&self) -> bool {
        if self.type_ != RESOURCE_ARN_ALL || self.pattern == RESOURCE_ARN_ALL.string() {
            return false;
        }
        ARN_PREFIX_TO_TYPE.iter().any(|(prefix, _)| *prefix == self.pattern)
    }

pub(super) fn is_kms(&self) -> bool {
        self.type_ == RESOURCE_ARNKMS || self.type_ == RESOURCE_ARN_ALL
    }

pub(super) fn is_s3(&self) -> bool {
        self.type_ == RESOURCE_ARNS3 || self.type_ == RESOURCE_ARN_ALL
    }

pub(super) fn is_table(&self) -> bool {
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

pub(crate) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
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

impl IntoResourceList for Resource {
    fn into_resource_list(self) -> Vec<Resource> {
        vec![self]
    }
}
