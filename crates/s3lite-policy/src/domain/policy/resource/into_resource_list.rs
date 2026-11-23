use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::resource::Resource;

/// IntoResourceList - variadic helper for `NewResourceSet`.
pub trait IntoResourceList {
    fn into_resource_list(self) -> Vec<Resource>;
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
