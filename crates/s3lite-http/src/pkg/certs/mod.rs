//! pkg shim `certs` (owner: G5) -- pkg/certs
//! (certs.Manager with hot reload, certs.Certificate, GetRootCAs, CertPool stand-in)

#![warn(unused_must_use)]

mod constants;
mod cert_pool;
mod cert_sighup;
mod vec_impls;
mod sig_stream;
mod load_x509_key_pair_func;
mod certificate_inner;
mod certificate;
mod manager_inner;
mod manager;
mod hostname_matcher;

pub use constants::SIGHUP;
pub use cert_pool::CertPool;
pub use cert_sighup::{get_root_c_as, new_cert_pool, new_certificate, new_manager, sighup_reloads_certs};
pub(crate) use load_x509_key_pair_func::LoadX509KeyPairFunc;
pub use certificate::Certificate;
pub use manager::Manager;
pub use s3lite_tlskit::ClientHelloInfo;
pub use s3lite_tlskit::GetCertificateFunc;
pub use s3lite_tlskit::GetClientCertificateFunc;

use constants::{SIGHUP_RELOADS};
use cert_sighup::{load_system_roots, read_dir, recv_sig, spawn_reloader, verify_hostname};
use sig_stream::{SigStream};
use certificate_inner::{CertificateInner};
use manager_inner::{ManagerInner};
use hostname_matcher::{HostnameMatcher};
