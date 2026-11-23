//! PutObject, GetObject, HeadObject and DeleteObject: the data path, the headers, the conditions and the refusals.

mod object_conditional;
mod write_policy;

use object_conditional::{bucket};
