//! The client against a scripted endpoint: every bucket and object call with the request it sends and the reply it reads,
//! uploads in one and in many parts, and the failures of the server and of the connection.
mod buckets;
mod endpoint;
mod errors;
mod headers;
mod objects;
mod uploads;
