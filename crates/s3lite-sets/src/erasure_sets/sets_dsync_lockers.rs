use crate::prelude::*;
use crate::internal::dsync;

// s3client/pkg/set
 // s3client/pkg/tags
 // github.com/puzpuzpuz/xsync/v3










 // github.com/dchest/siphash (extra crate: siphasher)


// setsDsyncLockers is encapsulated type for Close()
pub type SetsDsyncLockers = Vec<Vec<Arc<dyn dsync::NetLocker>>>;
