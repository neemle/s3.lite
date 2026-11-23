use std::collections::HashMap;
use crate::types::{
    CopySrcOptions, PutObjectOptions,
};

/// What `Core.CopyObject` applies on top of the two object names: the metadata to set and the options of both sides.
#[derive(Debug, Clone, Default)]
pub struct CopyObjectOptions {
    pub metadata: HashMap<String, String>,
    pub source: CopySrcOptions,
    pub destination: PutObjectOptions,
}
