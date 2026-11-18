//! What the lower crates read from the server, handed to them explicitly: the endpoint context of `s3lite-types`
//! (`types_env::withEndpointCtx`). The hosts of `s3lite-erasure`, `s3lite-rpc-client`, `s3lite-xl-storage` and
//! `s3lite-metacache` are passed to the engine, the clients, the drives and the listing cache through `ObjectLayerDeps`
//! and the constructors; nothing is installed process-wide.
#![warn(unused_must_use)]
pub mod types_env;

/// The names of the lower crates' `cmd` namespaces that the installers (and the services they call) use.
pub(crate) mod lower {
    pub use s3lite_types::cmd::*;
    
    
    
    
    
    
    
}
