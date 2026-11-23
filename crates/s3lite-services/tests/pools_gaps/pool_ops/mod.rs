//! Operations of a node with several pools that act on the copies of an object in all of them: tags, health, the
//! transition into a tier, the check of abandoned parts, the copy of an object and the delete of an object whose
//! lookup fails.

mod that_pool;
mod object_copy;
mod an_that;

use that_pool::{tags_in};
use object_copy::{batch, named, spec_of};
