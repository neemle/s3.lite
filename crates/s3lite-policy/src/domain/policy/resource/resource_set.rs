use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::resource::Resource;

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

impl ResourceSet {
pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

/// BucketResourceExists - checks if at least one bucket resource exists in the set.
    pub(crate) fn bucket_resource_exists(&self) -> bool {
        self.0.iter().any(Resource::is_bucket_pattern)
    }

/// ObjectResourceExists - checks if at least one object resource exists in the set.
    pub(crate) fn object_resource_exists(&self) -> bool {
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
    pub(crate) fn validate_s3(&self) -> Result<()> {
        self.validate_with(Resource::is_s3, "S3")
    }

/// ValidateKMS - validates ResourceSet is KMS.
    pub(crate) fn validate_kms(&self) -> Result<()> {
        self.validate_with(Resource::is_kms, "KMS")
    }

/// ValidateTable - validates ResourceSet is S3 Tables.
    pub(crate) fn validate_table(&self) -> Result<()> {
        self.validate_with(Resource::is_table, "S3 Tables")
    }

/// ValidateVectors - validates ResourceSet for S3 Vectors (S3 ARN format).
    pub(crate) fn validate_vectors(&self) -> Result<()> {
        self.validate_with(Resource::is_s3, "S3")
    }

/// ValidateBucket - validates ResourceSet is for given bucket or not.
    pub fn validate_bucket(&self, bucket_name: &str) -> Result<()> {
        for resource in self.0.iter() {
            resource.validate_bucket(bucket_name)?;
        }
        Ok(())
    }

pub(crate) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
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
