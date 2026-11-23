use s3lite_msgp as msgp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

// xlMetaInlineDataVer indicates the version of the inline data structure.
pub(crate) const XL_META_INLINE_DATA_VER: u8 = 1;
