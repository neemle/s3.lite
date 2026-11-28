//! The pieces of the SigV4 header verification that need no server: the parse of the authorization, the signed headers and the date.
mod authorization;
mod sigv4_header;
mod jwt_and_region;
