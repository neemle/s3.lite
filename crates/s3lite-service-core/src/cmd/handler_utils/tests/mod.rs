//! What the handlers read of a request before they act on it: the copy and tagging directives, the user metadata a request
//! carries, the effective value of a field that may sit in a header or in the query, and the parameters and elements an event
//! notification reports.

mod header_metadata;
mod replication_are;
mod resource_paths_tests;

mod volume_resource_tests;
