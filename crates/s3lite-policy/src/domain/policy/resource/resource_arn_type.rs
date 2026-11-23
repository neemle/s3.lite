use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::constants::ARN_PREFIX_TO_TYPE;

/// ResourceARNType - ARN prefix type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default)]
pub struct ResourceARNType(pub u32);

impl ResourceARNType {
/// String - the prefix of the type ("" for an unknown type).
    pub fn string(&self) -> &'static str {
        ARN_PREFIX_TO_TYPE.iter().find(|(_, kind)| kind == self).map(|(prefix, _)| *prefix).unwrap_or("")
    }
}
