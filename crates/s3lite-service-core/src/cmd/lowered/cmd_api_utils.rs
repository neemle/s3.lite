//! Items lowered out of `cmd/api_utils` so that the crates form a DAG (services split, phase A).

use s3lite_kernel::domain::kernel::pathx;
use crate::internal::handlers;
use s3lite_urlkit as url;

pub const MAX_OBJECT_LIST: i64 = 1000; // Limit number of objects in a listObjectsResponse/listObjectsVersionsResponse.

pub const MAX_DELETE_LIST: i64 = 1000; // Limit number of objects deleted in a delete call.

pub const MAX_UPLOADS_LIST: i64 = 1000; // Limit number of uploads in a listUploadsResponse.
