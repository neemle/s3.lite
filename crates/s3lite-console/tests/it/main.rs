//! Contract tests of s3lite-console through its public API only: the REST adapter over real sockets against in-memory
//! doubles of `ConsoleBackend` / `IamBackend`, and the object-layer adapter over a fake `ObjectLayer`.
mod api;
mod doubles;
mod harness;
mod object_layer_backend;
mod panics;
mod shims;
