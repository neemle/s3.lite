//! The credential provider of a cloud instance against a scripted endpoint. The provider reads its environment from the
//! process, so each case runs in a process of this test binary; the fixed link-local addresses are reached through the
//! HTTP proxy of that environment.
mod container;
mod instance;
mod process;
