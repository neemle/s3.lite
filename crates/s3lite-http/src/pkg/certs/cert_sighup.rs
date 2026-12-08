use parking_lot::RwLock as PLRwLock;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use s3lite_tlskit::TlsCertificate;
use s3lite_ctx::Ctx;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::pkg::certs::constants::SIGHUP_RELOADS;
use crate::pkg::certs::CertPool;
use crate::pkg::certs::sig_stream::SigStream;
use crate::pkg::certs::LoadX509KeyPairFunc;
use crate::pkg::certs::certificate_inner::CertificateInner;
use crate::pkg::certs::Certificate;
use crate::pkg::certs::manager_inner::ManagerInner;
use crate::pkg::certs::Manager;
use crate::pkg::certs::hostname_matcher::HostnameMatcher;

/// NewCertPool returns an empty pool.
pub fn new_cert_pool() -> CertPool {
    CertPool(Vec::new())
}

/// loadSystemRoots loads the platform root CAs (best effort).
pub(super) fn load_system_roots() -> Option<CertPool> {
    let mut files: Vec<String> = s3lite_kernel::pkg::envname::var("SSL_CERT_FILE").into_iter().collect();
    files.extend(
        [
            "/etc/ssl/certs/ca-certificates.crt",                // Debian/Ubuntu/Gentoo etc.
            "/etc/pki/tls/certs/ca-bundle.crt",                  // Fedora/RHEL 6
            "/etc/ssl/ca-bundle.pem",                            // OpenSUSE
            "/etc/pki/tls/cacert.pem",                           // OpenELEC
            "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem", // CentOS/RHEL 7
            "/etc/ssl/cert.pem",                                 // Alpine Linux
        ]
        .map(String::from),
    );
    load_roots_from(&files)
}

/// The pool of the first of the files that holds a certificate.
pub(super) fn load_roots_from(files: &[String]) -> Option<CertPool> {
    files.iter().find_map(|file| {
        let mut pool = new_cert_pool();
        std::fs::read(file).ok().filter(|data| pool.append_certs_from_pem(data)).map(|_| pool)
    })
}

/// GetRootCAs - returns all the root CAs into certPool: `path` is a PEM file or a directory of PEM files
/// (pkg certs.GetRootCAs).
pub fn get_root_c_as(certs_c_as_dir: &str) -> Result<CertPool> {
    let mut root_c_as = load_system_roots().unwrap_or_default();

    // Open the file path and check whether its a regular file or a directory.
    let meta = match std::fs::metadata(certs_c_as_dir) {
        Ok(metadata) => metadata,
        // Return success if CA's directory is missing or not accessible.
        Err(ioe) if matches!(ioe.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => return Ok(root_c_as),
        Err(ioe) => return Err(anyhow::Error::new(ioe)),
    };

    // In case of a file add it to the root CAs.
    if !meta.is_dir() {
        return std::fs::read(certs_c_as_dir).map_err(anyhow::Error::from).and_then(|bytes| {
            if root_c_as.append_certs_from_pem(&bytes) {
                Ok(root_c_as)
            } else {
                Err(anyhow!("cert: {:?} does not contain a valid X.509 PEM-encoded certificate", certs_c_as_dir))
            }
        });
    }

    // Otherwise iterate over the files in the directory and add each on to the root CAs.
    read_dir(certs_c_as_dir).map(|names| {
        for name in names {
            // ignore files which are not readable.
            if let Ok(ca_cert) = std::fs::read(std::path::Path::new(certs_c_as_dir).join(&name)) {
                root_c_as.append_certs_from_pem(&ca_cert);
            }
        }
        root_c_as
    })
}

/// readDir - returns the (sorted) names of all entries of the directory (directories get a trailing '/').
pub(super) fn read_dir(dirname: &str) -> Result<Vec<String>> {
    let described = |entry: std::fs::DirEntry| {
        let mut name = entry.file_name().to_string_lossy().to_string();
        let is_dir = entry.file_type().is_ok_and(|file_type| {
            if file_type.is_symlink() { std::fs::metadata(entry.path()).is_ok_and(|metadata| metadata.is_dir()) } else { file_type.is_dir() }
        });
        if is_dir {
            name.push('/');
        }
        name
    };
    std::fs::read_dir(dirname)
        .and_then(|entries| entries.map(|entry| entry.map(described)).collect::<std::io::Result<Vec<String>>>())
        .map(|mut names| {
            names.sort();
            names
        })
        .map_err(Into::into)
}

pub(super) async fn recv_sig(stream: &mut Option<SigStream>) {
    match stream {
        Some(stream) => {
            stream.recv().await;
        }
        None => std::future::pending::<()>().await,
    }
}

/// sighupReloadsCerts - whether SIGHUP reloads TLS certificates (certs.Manager.ReloadOnSignal(SIGHUP) is active).
pub fn sighup_reloads_certs() -> bool {
    SIGHUP_RELOADS.load(std::sync::atomic::Ordering::SeqCst)
}

// markSighupReload - remembers that a listener for SIGHUP (signal 1) is installed.
fn mark_sighup_reload(signal: Option<i32>, installed: bool) {
    if signal == Some(1) && installed {
        SIGHUP_RELOADS.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// spawnReloader runs `reload` every `interval()` (if given) and each time the signal `sig`
/// (if given) is delivered, until `token` is canceled. Runs on its own thread with a private
/// current-thread runtime so it works with or without an ambient tokio runtime.
pub(super) fn spawn_reloader(
    token: CancellationToken,
    interval: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,
    sig: Option<i32>,
    reload: Arc<dyn Fn() + Send + Sync>,
) {
    spawn_reloader_ticking(token, interval, sig, reload, Duration::from_millis(500));
}

/// The reloader that looks at its interval every `tick`.
pub(super) fn spawn_reloader_ticking(
    token: CancellationToken,
    interval: Option<Arc<dyn Fn() -> Duration + Send + Sync>>,
    sig: Option<i32>,
    reload: Arc<dyn Fn() + Send + Sync>,
    tick: Duration,
) {
    std::thread::spawn(move || {
        // a runtime that cannot be built leaves the reloader without a thread to run on, nothing else
        let _ = tokio::runtime::Builder::new_current_thread().enable_all().build().map(|rt| rt.block_on(async move {
            let mut sigs: Option<SigStream> =
                sig.and_then(|signal| tokio::signal::unix::signal(tokio::signal::unix::SignalKind::from_raw(signal)).ok());
            mark_sighup_reload(sig, sigs.is_some());
            let mut last = std::time::Instant::now();
            loop {
                tokio::select! {
                    _ = token.cancelled() => return,
                    _ = tokio::time::sleep(tick) => {
                        if let Some(f) = &interval {
                            let duration = f();
                            if duration > Duration::ZERO && last.elapsed() >= duration {
                                reload();
                                last = std::time::Instant::now();
                            }
                        }
                    }
                    _ = recv_sig(&mut sigs) => {
                        reload();
                        last = std::time::Instant::now();
                    }
                }
            }
        }));
    });
}

/// NewCertificate returns a new Certificate loaded with loadCert from certFile and keyFile.
pub fn new_certificate<T, F>(cert_file: &str, key_file: &str, load_cert: F) -> Result<Certificate<T>>
where
    T: Send + Sync + 'static,
    F: Fn(&str, &str) -> Result<T> + Send + Sync + 'static,
{
    let load_cert: LoadX509KeyPairFunc<T> = Arc::new(load_cert);
    let certificate = load_cert(cert_file, key_file)?;
    Ok(Certificate {
        inner: Arc::new(CertificateInner {
            cert_file: cert_file.to_string(),
            key_file: key_file.to_string(),
            load_cert,
            cert: PLRwLock::new(Arc::new(certificate)),
        }),
    })
}

/// NewManager creates a new certificate manager which loads (and then reloads) the
/// default key pair certFile/keyFile using loadCert.
pub fn new_manager<F>(ctx: &Ctx, cert_file: &str, key_file: &str, load_cert: F) -> Result<Manager>
where
    F: Fn(&str, &str) -> Result<TlsCertificate> + Send + Sync + 'static,
{
    let load_cert: LoadX509KeyPairFunc<TlsCertificate> = Arc::new(load_cert);
    let l2 = load_cert.clone();
    let cert = new_certificate(cert_file, key_file, move |cert_path: &str, k: &str| l2(cert_path, k))?;
    let token = ctx.clone().to_token().clone();
    let inner = Arc::new(ManagerInner {
        ctx: token.clone(),
        load_cert,
        certs: PLRwLock::new(vec![cert]),
        // by default only reload on signals / explicit interval; the reference default is a long
        // interval.
        reload_nanos: AtomicU64::new(Duration::from_secs(3600).as_nanos() as u64),
    });

    // periodic reload loop
    let i1 = inner.clone();
    let i2 = inner.clone();
    spawn_reloader(
        token,
        Some(Arc::new(move || Duration::from_nanos(i1.reload_nanos.load(Ordering::Relaxed)))),
        None,
        Arc::new(move || {
            for certificate in i2.certs.read().iter() {
                let _ = certificate.reload();
            }
        }),
    );
    Ok(Manager { inner })
}

/// verifyHostname - equivalent of x509.Certificate.VerifyHostname == nil.
pub(super) fn verify_hostname(der: &[u8], host: &str) -> bool {
    use x509_parser::prelude::*;

    match X509Certificate::from_der(der) {
        Ok((_, certificate)) => HostnameMatcher::new(host).accepts(&certificate),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests;
