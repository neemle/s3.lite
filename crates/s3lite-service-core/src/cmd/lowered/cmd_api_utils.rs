//! Items lowered out of `cmd/api_utils` so that the crates form a DAG (services split, phase A).



pub const MAX_OBJECT_LIST: i64 = 1000; // Limit number of objects in a listObjectsResponse/listObjectsVersionsResponse.

pub(crate) const MAX_DELETE_LIST: i64 = 1000; // Limit number of objects deleted in a delete call.

pub const MAX_UPLOADS_LIST: i64 = 1000; // Limit number of uploads in a listUploadsResponse.
