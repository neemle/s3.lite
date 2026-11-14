//! vendor shim `ssh` (owner: G4) -- stand-in for golang.org/x/crypto/ssh.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::future::Future;
use std::pin::Pin;

// Public key algorithm names (ssh/keys.go).
pub const KeyAlgoRSA: &str = "ssh-rsa";
pub const KeyAlgoDSA: &str = "ssh-dss";
pub const KeyAlgoECDSA256: &str = "ecdsa-sha2-nistp256";
pub const KeyAlgoSKECDSA256: &str = "sk-ecdsa-sha2-nistp256@openssh.com";
pub const KeyAlgoECDSA384: &str = "ecdsa-sha2-nistp384";
pub const KeyAlgoECDSA521: &str = "ecdsa-sha2-nistp521";
pub const KeyAlgoED25519: &str = "ssh-ed25519";
pub const KeyAlgoSKED25519: &str = "sk-ssh-ed25519@openssh.com";
// KeyAlgoRSASHA256 and KeyAlgoRSASHA512 are only public key algorithms, not
// public key formats, so they can't appear as a PublicKey.Type.
pub const KeyAlgoRSASHA256: &str = "rsa-sha2-256";
pub const KeyAlgoRSASHA512: &str = "rsa-sha2-512";

pub const UserCert: u32 = 1;
pub const HostCert: u32 = 2;

/// net.Addr stand-in.
#[derive(Clone, Debug, Default)]
pub struct Addr(pub String);
impl Addr {
    pub fn Network(&self) -> String {
        "tcp".to_string()
    }
    pub fn String(&self) -> String {
        self.0.clone()
    }
}

/// ConnMetadata holds metadata for the connection.
pub trait ConnMetadata: Send + Sync {
    fn User(&self) -> String;
    fn SessionID(&self) -> Vec<u8>;
    fn ClientVersion(&self) -> Vec<u8>;
    fn ServerVersion(&self) -> Vec<u8>;
    fn RemoteAddr(&self) -> Addr;
    fn LocalAddr(&self) -> Addr;
}

/// PublicKey represents a public key using an unspecified algorithm.
pub trait PublicKey: Send + Sync {
    /// Type returns the key format name, e.g. "ssh-rsa".
    fn Type(&self) -> String;
    /// Marshal returns the serialized key data in SSH wire format, with the name prefix.
    fn Marshal(&self) -> Vec<u8>;
    /// Verify that sig is a signature on the given data using this key.
    fn Verify(&self, data: &[u8], sig: &Signature) -> Result<()> {
        // Keys parsed by this module (WirePublicKey) override this; other implementors must provide their own.
        Err(anyhow!("ssh: signature verification for key type {:?} is not implemented", self.Type()))
    }
    /// Non-Go helper: Go callers do a `key.(*ssh.Certificate)` type assertion.
    fn as_certificate(&self) -> Option<&Certificate> {
        None
    }
}

#[derive(Clone, Debug, Default)]
pub struct Signature {
    pub Format: String,
    pub Blob: Vec<u8>,
    pub Rest: Vec<u8>,
}

/// A Signer can create signatures that verify against a public key.
pub trait SignerImpl: Send + Sync {
    fn PublicKey(&self) -> Arc<dyn PublicKey>;
    fn Sign(&self, data: &[u8]) -> Result<Signature>;
}

/// Signer wraps a parsed private key (ParsePrivateKey result).
#[derive(Clone)]
pub struct Signer {
    pub inner: Option<Arc<dyn SignerImpl>>,
}
impl Signer {
    pub fn PublicKey(&self) -> Arc<dyn PublicKey> {
        self.inner.as_ref().expect("nil signer").PublicKey()
    }
    pub fn Sign(&self, data: &[u8]) -> Result<Signature> {
        self.inner.as_ref().expect("nil signer").Sign(data)
    }
}

/// Permissions holds restrictions on what a user can do.
#[derive(Clone, Debug, Default)]
pub struct Permissions {
    pub CriticalOptions: HashMap<String, String>,
    pub Extensions: HashMap<String, String>,
}

/// Certificate represents an OpenSSH certificate.
#[derive(Clone, Default)]
pub struct Certificate {
    pub Nonce: Vec<u8>,
    pub Key: Option<Arc<dyn PublicKey>>,
    pub Serial: u64,
    pub CertType: u32,
    pub KeyId: String,
    pub ValidPrincipals: Vec<String>,
    pub ValidAfter: u64,
    pub ValidBefore: u64,
    pub Permissions: Permissions,
    pub Reserved: Vec<u8>,
    pub SignatureKey: Option<Arc<dyn PublicKey>>,
    pub Signature: Option<Signature>,
}

impl PublicKey for Certificate {
    fn Type(&self) -> String {
        "ssh-cert-v01@openssh.com".to_string()
    }
    fn Marshal(&self) -> Vec<u8> {
        // PROTOCOL.certkeys: cert-type string, nonce, the public key fields, serial, type, key id, principals,
        // validity, critical options, extensions, reserved, signature key and the signature.
        let key = match &self.Key {
            Some(k) => k.clone(),
            None => return Vec::new(),
        };
        let keyBlob = key.Marshal();
        let mut kr = sshReader(&keyBlob);
        let _ = kr.string();
        let pubFields = kr.0.to_vec();
        let mut out = Vec::new();
        sshPutString(&mut out, format!("{}-cert-v01@openssh.com", key.Type()).as_bytes());
        sshPutString(&mut out, &self.Nonce);
        out.extend_from_slice(&pubFields);
        out.extend_from_slice(&self.Serial.to_be_bytes());
        out.extend_from_slice(&self.CertType.to_be_bytes());
        sshPutString(&mut out, self.KeyId.as_bytes());
        let mut principals = Vec::new();
        for p in &self.ValidPrincipals {
            sshPutString(&mut principals, p.as_bytes());
        }
        sshPutString(&mut out, &principals);
        out.extend_from_slice(&self.ValidAfter.to_be_bytes());
        out.extend_from_slice(&self.ValidBefore.to_be_bytes());
        let tuples = |m: &HashMap<String, String>| -> Vec<u8> {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let mut b = Vec::new();
            for k in keys {
                sshPutString(&mut b, k.as_bytes());
                let v = &m[k];
                if v.is_empty() {
                    sshPutString(&mut b, b"");
                } else {
                    let mut inner = Vec::new();
                    sshPutString(&mut inner, v.as_bytes());
                    sshPutString(&mut b, &inner);
                }
            }
            b
        };
        sshPutString(&mut out, &tuples(&self.Permissions.CriticalOptions));
        sshPutString(&mut out, &tuples(&self.Permissions.Extensions));
        sshPutString(&mut out, &self.Reserved);
        sshPutString(&mut out, &self.SignatureKey.as_ref().map(|k| k.Marshal()).unwrap_or_default());
        let mut sig = Vec::new();
        if let Some(s) = &self.Signature {
            sshPutString(&mut sig, s.Format.as_bytes());
            sshPutString(&mut sig, &s.Blob);
        }
        sshPutString(&mut out, &sig);
        out
    }
    fn as_certificate(&self) -> Option<&Certificate> {
        Some(self)
    }
}

/// CertChecker does the work of verifying a certificate.
#[derive(Default, Clone)]
pub struct CertChecker {
    pub SupportedCriticalOptions: Vec<String>,
    pub IsUserAuthority: Option<Arc<dyn Fn(&dyn PublicKey) -> bool + Send + Sync>>,
    pub IsHostAuthority: Option<Arc<dyn Fn(&dyn PublicKey, &str) -> bool + Send + Sync>>,
    pub Clock: Option<Arc<dyn Fn() -> SystemTime + Send + Sync>>,
    pub UserKeyFallback: Option<Arc<dyn Fn(&dyn ConnMetadata, &dyn PublicKey) -> Result<Permissions> + Send + Sync>>,
    pub HostKeyFallback: Option<Arc<dyn Fn(&str, &Addr, &dyn PublicKey) -> Result<()> + Send + Sync>>,
    pub IsRevoked: Option<Arc<dyn Fn(&Certificate) -> bool + Send + Sync>>,
}

impl CertChecker {
    /// Authenticate checks a user certificate. Authenticate can be used as a
    /// value for ServerConfig.PublicKeyCallback.
    pub fn Authenticate(&self, conn: &dyn ConnMetadata, pubKey: &dyn PublicKey) -> Result<Permissions> {
        let cert = match pubKey.as_certificate() {
            Some(c) => c,
            None => {
                return match &self.UserKeyFallback {
                    Some(f) => f(conn, pubKey),
                    None => Err(anyhow!("ssh: normal key pairs not accepted")),
                };
            }
        };
        if cert.CertType != UserCert {
            return Err(anyhow!("ssh: cert has type {}", cert.CertType));
        }
        match (&self.IsUserAuthority, &cert.SignatureKey) {
            (Some(f), Some(sk)) if f(sk.as_ref()) => {}
            _ => return Err(anyhow!("ssh: certificate signed by unrecognized authority")),
        }
        self.CheckCert(&conn.User(), cert)?;
        Ok(cert.Permissions.clone())
    }

    /// CheckCert checks CriticalOptions, ValidPrincipals, revocation, timestamp and
    /// the signature of a certificate.
    pub fn CheckCert(&self, principal: &str, cert: &Certificate) -> Result<()> {
        if let Some(f) = &self.IsRevoked {
            if f(cert) {
                return Err(anyhow!("ssh: certificate serial {} revoked", cert.Serial));
            }
        }
        for opt in cert.Permissions.CriticalOptions.keys() {
            // sourceAddressCriticalOption will be enforced by serverAuthenticate
            if opt != "source-address" && !self.SupportedCriticalOptions.iter().any(|o| o == opt) {
                return Err(anyhow!("ssh: unsupported critical option {:?} in certificate", opt));
            }
        }
        if !cert.ValidPrincipals.is_empty() && !cert.ValidPrincipals.iter().any(|p| p == principal) {
            let all: Vec<String> = cert.ValidPrincipals.iter().map(|p| format!("{:?}", p)).collect();
            return Err(anyhow!(
                "ssh: principal {:?} not in the set of valid principals for given certificate: [{}]",
                principal,
                all.join(" ")
            ));
        }
        self.checkValidity(cert)?;
        let key = cert.SignatureKey.as_ref().ok_or_else(|| anyhow!("ssh: certificate signature does not verify"))?;
        let sig = cert.Signature.as_ref().ok_or_else(|| anyhow!("ssh: certificate signature does not verify"))?;
        key.Verify(&cert.bytesForSigning(), sig).map_err(|_| anyhow!("ssh: certificate signature does not verify"))
    }

    // checkValidity - the ValidAfter / ValidBefore window against the clock (a ValidBefore of CertTimeInfinity never expires)
    fn checkValidity(&self, cert: &Certificate) -> Result<()> {
        let now = match &self.Clock {
            Some(c) => c(),
            None => SystemTime::now(),
        };
        let unixNow = now.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        if (cert.ValidAfter as i64) < 0 || unixNow < cert.ValidAfter as i64 {
            return Err(anyhow!("ssh: cert is not yet valid"));
        }
        let before = cert.ValidBefore as i64;
        if cert.ValidBefore != u64::MAX && (unixNow >= before || before < 0) {
            return Err(anyhow!("ssh: cert has expired"));
        }
        Ok(())
    }
}

impl Certificate {
    // bytesForSigning - the certificate wire data without the signature field (the trailing signature length is dropped)
    fn bytesForSigning(&self) -> Vec<u8> {
        let mut c2 = self.clone();
        c2.Signature = None;
        let out = c2.Marshal();
        out[..out.len().saturating_sub(4)].to_vec()
    }
}

/// Config contains configuration data common to both ServerConfig and ClientConfig.
#[derive(Clone, Default)]
pub struct Config {
    pub RekeyThreshold: u64,
    pub KeyExchanges: Vec<String>,
    pub Ciphers: Vec<String>,
    pub MACs: Vec<String>,
}

pub type PublicKeyCallbackFn = Arc<
    dyn for<'a> Fn(&'a dyn ConnMetadata, Arc<dyn PublicKey>) -> Pin<Box<dyn Future<Output = Result<Arc<Permissions>>> + Send + 'a>>
        + Send
        + Sync,
>;
pub type PasswordCallbackFn = Arc<
    dyn for<'a> Fn(&'a dyn ConnMetadata, &'a [u8]) -> Pin<Box<dyn Future<Output = Result<Arc<Permissions>>> + Send + 'a>>
        + Send
        + Sync,
>;

/// ServerConfig holds server specific configuration data.
#[derive(Clone, Default)]
pub struct ServerConfig {
    pub Config: Config,
    pub PublicKeyAuthAlgorithms: Vec<String>,
    pub NoClientAuth: bool,
    pub MaxAuthTries: i32,
    pub PasswordCallback: Option<PasswordCallbackFn>,
    pub PublicKeyCallback: Option<PublicKeyCallbackFn>,
    pub ServerVersion: String,
    pub hostKeys: Vec<Signer>,
}

impl ServerConfig {
    /// AddHostKey adds a private key as a host key.
    pub fn AddHostKey(&mut self, key: Signer) {
        self.hostKeys.push(key);
    }
}

/// An ssh channel (golang ssh.Channel is an io.ReadWriteCloser).
pub struct Channel {
    // TODO(port): backed by a real ssh transport
    _p: (),
}

impl Channel {
    pub fn Close(&self) -> Result<()> {
        // No SSH transport backs a Channel in this build (see ServerConn): nothing to close.
        Ok(())
    }
}

/// ServerConn is an authenticated SSH connection, as seen from the server.
pub struct ServerConn {
    pub Permissions: Arc<Permissions>,
    pub user: String,
    pub remote: Addr,
    pub local: Addr,
}

impl ServerConn {
    pub fn User(&self) -> String {
        self.user.clone()
    }
    pub fn RemoteAddr(&self) -> Addr {
        self.remote.clone()
    }
    pub fn LocalAddr(&self) -> Addr {
        self.local.clone()
    }
    pub fn Close(&self) -> Result<()> {
        // No SSH transport backs a ServerConn in this build.
        Ok(())
    }
    pub fn Wait(&self) -> Result<()> {
        Err(anyhow!("ssh: the SSH server transport is not implemented in this build"))
    }
}

// ---------------------------------------------------------------------------------------------
// Key parsing / signatures (RFC 4253 section 6.6 wire format; ed25519 and RSA keys)
// ---------------------------------------------------------------------------------------------

// sshReader - a cursor over SSH wire data (uint32, string, mpint).
struct sshReader<'a>(&'a [u8]);

impl<'a> sshReader<'a> {
    fn u32(&mut self) -> Result<u32> {
        if self.0.len() < 4 {
            return Err(anyhow!("ssh: short read"));
        }
        let v = u32::from_be_bytes([self.0[0], self.0[1], self.0[2], self.0[3]]);
        self.0 = &self.0[4..];
        Ok(v)
    }
    fn string(&mut self) -> Result<&'a [u8]> {
        let n = self.u32()? as usize;
        if self.0.len() < n {
            return Err(anyhow!("ssh: short read"));
        }
        let (s, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(s)
    }
}

fn sshPutString(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

// sshPutMpint - big-endian magnitude with a leading zero byte when the top bit is set (RFC 4251 mpint).
fn sshPutMpint(out: &mut Vec<u8>, be: &[u8]) {
    let mut v: &[u8] = be;
    while v.first() == Some(&0) {
        v = &v[1..];
    }
    let mut m = Vec::with_capacity(v.len() + 1);
    if v.first().map(|b| b & 0x80 != 0).unwrap_or(false) {
        m.push(0);
    }
    m.extend_from_slice(v);
    sshPutString(out, &m);
}

/// A public key in SSH wire format (the result of ParsePublicKey / ParseAuthorizedKey / ParsePrivateKey).
/// Signature verification is available for ssh-ed25519 and RSA (rsa-sha2-256 / rsa-sha2-512).
#[derive(Clone, Debug)]
pub struct WirePublicKey {
    algo: String,
    blob: Vec<u8>,
}

impl PublicKey for WirePublicKey {
    fn Type(&self) -> String {
        self.algo.clone()
    }
    fn Marshal(&self) -> Vec<u8> {
        self.blob.clone()
    }
    fn Verify(&self, data: &[u8], sig: &Signature) -> Result<()> {
        let mut r = sshReader(&self.blob);
        let _ = r.string()?;
        match self.algo.as_str() {
            KeyAlgoED25519 => {
                use ed25519_dalek::Verifier;
                if sig.Format != KeyAlgoED25519 {
                    return Err(anyhow!("ssh: signature type {} for key type {}", sig.Format, self.algo));
                }
                let pk: [u8; 32] = r.string()?.try_into().map_err(|_| anyhow!("ssh: invalid size for Ed25519 public key"))?;
                let sig: [u8; 64] = sig.Blob.as_slice().try_into().map_err(|_| anyhow!("ssh: invalid size for Ed25519 signature"))?;
                ed25519_dalek::VerifyingKey::from_bytes(&pk)
                    .map_err(|e| anyhow!("ssh: invalid Ed25519 public key: {}", e))?
                    .verify(data, &ed25519_dalek::Signature::from_bytes(&sig))
                    .map_err(|_| anyhow!("ssh: signature did not verify"))
            }
            KeyAlgoRSA => {
                use rsa::signature::Verifier;
                let e = rsa::BigUint::from_bytes_be(r.string()?);
                let n = rsa::BigUint::from_bytes_be(r.string()?);
                let key = rsa::RsaPublicKey::new(n, e).map_err(|e| anyhow!("ssh: invalid RSA public key: {}", e))?;
                let s = rsa::pkcs1v15::Signature::try_from(sig.Blob.as_slice()).map_err(|_| anyhow!("ssh: invalid RSA signature"))?;
                let ok = match sig.Format.as_str() {
                    KeyAlgoRSASHA256 => rsa::pkcs1v15::VerifyingKey::<sha2::Sha256>::new(key).verify(data, &s),
                    KeyAlgoRSASHA512 => rsa::pkcs1v15::VerifyingKey::<sha2::Sha512>::new(key).verify(data, &s),
                    other => return Err(anyhow!("ssh: unsupported RSA signature algorithm {:?} (SHA-1 signatures are disabled)", other)),
                };
                ok.map_err(|_| anyhow!("ssh: signature did not verify"))
            }
            other => Err(anyhow!("ssh: signature verification for key type {:?} is not implemented", other)),
        }
    }
}

/// ParsePublicKey parses an SSH public key formatted for use in the SSH wire protocol.
pub fn ParsePublicKey(inp: &[u8]) -> Result<Arc<dyn PublicKey>> {
    let mut r = sshReader(inp);
    let algo = String::from_utf8(r.string()?.to_vec()).map_err(|_| anyhow!("ssh: invalid key type"))?;
    match algo.as_str() {
        KeyAlgoED25519 => {
            if r.string()?.len() != 32 {
                return Err(anyhow!("ssh: invalid size for Ed25519 public key"));
            }
        }
        KeyAlgoRSA => {
            r.string()?;
            r.string()?;
        }
        KeyAlgoECDSA256 | KeyAlgoECDSA384 | KeyAlgoECDSA521 => {
            r.string()?; // curve name
            r.string()?; // point
        }
        KeyAlgoDSA => {
            for _ in 0..4 {
                r.string()?;
            }
        }
        other => return Err(anyhow!("ssh: unknown key algorithm: {}", other)),
    }
    Ok(Arc::new(WirePublicKey { algo, blob: inp.to_vec() }))
}

/// ParseAuthorizedKey parses a public key from an authorized_keys file used in OpenSSH.
/// Returns (out, comment, options, rest).
pub fn ParseAuthorizedKey(inp: &[u8]) -> Result<(Arc<dyn PublicKey>, String, Vec<String>, Vec<u8>)> {
    use base64::Engine;
    let known = [KeyAlgoRSA, KeyAlgoDSA, KeyAlgoECDSA256, KeyAlgoECDSA384, KeyAlgoECDSA521, KeyAlgoED25519, KeyAlgoSKED25519, KeyAlgoSKECDSA256];
    let mut rest = inp;
    while !rest.is_empty() {
        let (line, next) = match rest.iter().position(|b| *b == b'\n') {
            Some(i) => (&rest[..i], &rest[i + 1..]),
            None => (rest, &rest[rest.len()..]),
        };
        rest = next;
        let text = String::from_utf8_lossy(line).trim().to_string();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        // the key type is the first field, or follows the options field (options may hold quoted spaces)
        let mut options: Vec<String> = Vec::new();
        let mut fields = text.as_str();
        let first = fields.split_whitespace().next().unwrap_or("");
        if !known.contains(&first) {
            let mut inQuote = false;
            let mut end = None;
            for (i, c) in fields.char_indices() {
                match c {
                    '"' => inQuote = !inQuote,
                    c if c.is_whitespace() && !inQuote => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let end = match end {
                Some(e) => e,
                None => continue,
            };
            let mut cur = String::new();
            let mut q = false;
            for c in fields[..end].chars() {
                match c {
                    '"' => {
                        q = !q;
                        cur.push(c);
                    }
                    ',' if !q => options.push(std::mem::take(&mut cur)),
                    c => cur.push(c),
                }
            }
            options.push(cur);
            fields = fields[end..].trim_start();
        }
        let mut it = fields.splitn(3, char::is_whitespace);
        let (typ, b64) = match (it.next(), it.next()) {
            (Some(t), Some(b)) if known.contains(&t) => (t, b),
            _ => continue,
        };
        let comment = it.next().unwrap_or("").trim().to_string();
        let blob = match base64::engine::general_purpose::STANDARD.decode(b64) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let key = match ParsePublicKey(&blob) {
            Ok(k) if k.Type() == typ => k,
            _ => continue,
        };
        return Ok((key, comment, options, rest.to_vec()));
    }
    Err(anyhow!("ssh: no key found"))
}

struct Ed25519Signer {
    key: ed25519_dalek::SigningKey,
    public: Arc<dyn PublicKey>,
}

impl SignerImpl for Ed25519Signer {
    fn PublicKey(&self) -> Arc<dyn PublicKey> {
        self.public.clone()
    }
    fn Sign(&self, data: &[u8]) -> Result<Signature> {
        use ed25519_dalek::Signer;
        Ok(Signature { Format: KeyAlgoED25519.to_string(), Blob: self.key.sign(data).to_bytes().to_vec(), Rest: Vec::new() })
    }
}

struct RsaSigner {
    key: rsa::RsaPrivateKey,
    public: Arc<dyn PublicKey>,
}

impl SignerImpl for RsaSigner {
    fn PublicKey(&self) -> Arc<dyn PublicKey> {
        self.public.clone()
    }
    // rsa-sha2-256: SHA-1 ("ssh-rsa") signatures are not produced.
    fn Sign(&self, data: &[u8]) -> Result<Signature> {
        use rsa::signature::{SignatureEncoding, Signer};
        let sk = rsa::pkcs1v15::SigningKey::<sha2::Sha256>::new(self.key.clone());
        let sig = sk.try_sign(data).map_err(|e| anyhow!("ssh: {}", e))?;
        Ok(Signature { Format: KeyAlgoRSASHA256.to_string(), Blob: sig.to_vec(), Rest: Vec::new() })
    }
}

fn rsaWirePublic(k: &rsa::RsaPublicKey) -> Arc<dyn PublicKey> {
    use rsa::traits::PublicKeyParts;
    let mut blob = Vec::new();
    sshPutString(&mut blob, KeyAlgoRSA.as_bytes());
    sshPutMpint(&mut blob, &k.e().to_bytes_be());
    sshPutMpint(&mut blob, &k.n().to_bytes_be());
    Arc::new(WirePublicKey { algo: KeyAlgoRSA.to_string(), blob })
}

/// ParsePrivateKey returns a Signer from a PEM encoded private key.  Unencrypted OpenSSH ed25519 / RSA keys and
/// PKCS#1 / PKCS#8 RSA keys are supported; ECDSA and passphrase protected keys are rejected with an error.
pub fn ParsePrivateKey(pemBytes: &[u8]) -> Result<Signer> {
    use base64::Engine;
    let text = String::from_utf8_lossy(pemBytes).into_owned();
    let block = pem::parse(pemBytes).map_err(|_| anyhow!("ssh: no key found"))?;
    if block.headers().get("DEK-Info").is_some() || text.contains("ENCRYPTED PRIVATE KEY") {
        return Err(anyhow!("ssh: this private key is passphrase protected"));
    }
    let wrap = |s: Arc<dyn SignerImpl>| Signer { inner: Some(s) };
    match block.tag() {
        "OPENSSH PRIVATE KEY" => {
            let b = block.contents();
            let magic = b"openssh-key-v1\0";
            if !b.starts_with(magic) {
                return Err(anyhow!("ssh: invalid openssh private key format"));
            }
            let mut r = sshReader(&b[magic.len()..]);
            let (cipher, kdf, _kdfopts) = (r.string()?, r.string()?, r.string()?);
            if cipher != b"none" || kdf != b"none" {
                return Err(anyhow!("ssh: this private key is passphrase protected"));
            }
            if r.u32()? != 1 {
                return Err(anyhow!("ssh: only one key per file is supported"));
            }
            let _pub = r.string()?;
            let mut p = sshReader(r.string()?);
            if p.u32()? != p.u32()? {
                return Err(anyhow!("ssh: checkint mismatch"));
            }
            let typ = String::from_utf8_lossy(p.string()?).into_owned();
            match typ.as_str() {
                KeyAlgoED25519 => {
                    let pk = p.string()?;
                    let sk = p.string()?;
                    if pk.len() != 32 || sk.len() != 64 {
                        return Err(anyhow!("ssh: invalid size for Ed25519 key"));
                    }
                    let mut blob = Vec::new();
                    sshPutString(&mut blob, KeyAlgoED25519.as_bytes());
                    sshPutString(&mut blob, pk);
                    let seed: [u8; 32] = sk[..32].try_into().unwrap();
                    Ok(wrap(Arc::new(Ed25519Signer { key: ed25519_dalek::SigningKey::from_bytes(&seed), public: Arc::new(WirePublicKey { algo: typ, blob }) })))
                }
                KeyAlgoRSA => {
                    let (n, e, d, _iqmp, pp, q) = (p.string()?, p.string()?, p.string()?, p.string()?, p.string()?, p.string()?);
                    let big = |x: &[u8]| rsa::BigUint::from_bytes_be(x);
                    let key = rsa::RsaPrivateKey::from_components(big(n), big(e), big(d), vec![big(pp), big(q)]).map_err(|e| anyhow!("ssh: invalid RSA key: {}", e))?;
                    let public = rsaWirePublic(&rsa::RsaPublicKey::from(&key));
                    Ok(wrap(Arc::new(RsaSigner { key, public })))
                }
                other => Err(anyhow!("ssh: unsupported private key type {:?}", other)),
            }
        }
        "RSA PRIVATE KEY" | "PRIVATE KEY" => {
            use rsa::pkcs1::DecodeRsaPrivateKey;
            use rsa::pkcs8::DecodePrivateKey;
            let key = if block.tag() == "RSA PRIVATE KEY" { rsa::RsaPrivateKey::from_pkcs1_der(block.contents()).map_err(|e| anyhow!("ssh: {}", e))? } else { rsa::RsaPrivateKey::from_pkcs8_der(block.contents()).map_err(|e| anyhow!("ssh: unsupported PKCS#8 private key (only RSA): {}", e))? };
            let public = rsaWirePublic(&rsa::RsaPublicKey::from(&key));
            Ok(wrap(Arc::new(RsaSigner { key, public })))
        }
        other => Err(anyhow!("ssh: unsupported key type {:?}", other)),
    }
}

/// SessionHandler is invoked for every authenticated session channel that requested the "sftp" subsystem.
pub type SessionHandler = Arc<dyn Fn(Channel, Arc<ServerConn>) + Send + Sync>;

/// serve_connection - the SSH server side of one accepted connection (ssh.NewServerConn plus the channel loop of
/// silo-pkg/sftp.handleConnection). `log(tag, msg, err)` reports session level events, `handler` receives every channel
/// that requested the "sftp" subsystem.
pub async fn serve_connection(
    stream: tokio::net::TcpStream,
    remote: std::net::SocketAddr,
    cfg: Arc<ServerConfig>,
    log: Arc<dyn Fn(&str, &str, Option<&Error>) + Send + Sync>,
    handler: SessionHandler,
) -> Result<()> {
    drop(stream);
    Err(anyhow!("ssh: the SSH server transport is not implemented in this build (connection from {})", remote))
}

#[cfg(test)]
mod key_tests {
    use super::*;
    use base64::Engine;
    use ed25519_dalek::Signer as _;

    fn edWire(sk: &ed25519_dalek::SigningKey) -> Vec<u8> {
        let mut b = Vec::new();
        sshPutString(&mut b, KeyAlgoED25519.as_bytes());
        sshPutString(&mut b, sk.verifying_key().as_bytes());
        b
    }

    #[test]
    fn authorizedKeysAndVerify() {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[3u8; 32]);
        let blob = edWire(&sk);
        let line = format!("# comment\n\ncommand=\"echo hi there\",no-pty ssh-ed25519 {} alice@host\nssh-ed25519 AAAA other\n", base64::engine::general_purpose::STANDARD.encode(&blob));
        let (key, comment, opts, rest) = ParseAuthorizedKey(line.as_bytes()).unwrap();
        assert_eq!(key.Type(), "ssh-ed25519");
        assert_eq!(comment, "alice@host");
        assert_eq!(opts, vec!["command=\"echo hi there\"".to_string(), "no-pty".to_string()]);
        assert!(String::from_utf8(rest).unwrap().starts_with("ssh-ed25519 AAAA"));
        assert!(ParseAuthorizedKey(b"garbage line\n").is_err());
        assert_eq!(key.Marshal(), blob);
        assert!(FingerprintSHA256(key.as_ref()).starts_with("SHA256:"));
        let again = ParsePublicKey(&key.Marshal()).unwrap();
        assert_eq!(again.Type(), "ssh-ed25519");

        let sig = Signature { Format: KeyAlgoED25519.to_string(), Blob: sk.sign(b"payload").to_bytes().to_vec(), Rest: vec![] };
        key.Verify(b"payload", &sig).unwrap();
        assert!(key.Verify(b"other", &sig).is_err());
        assert!(ParsePublicKey(b"\0\0\0\x03foo").is_err());
    }

    #[test]
    fn openSSHPrivateKey() {
        // build an unencrypted OpenSSH ed25519 key file
        let seed = [9u8; 32];
        let sk = ed25519_dalek::SigningKey::from_bytes(&seed);
        let pubBlob = edWire(&sk);
        let mut priv_ = Vec::new();
        priv_.extend_from_slice(&[1, 2, 3, 4, 1, 2, 3, 4]); // check ints
        sshPutString(&mut priv_, KeyAlgoED25519.as_bytes());
        sshPutString(&mut priv_, sk.verifying_key().as_bytes());
        let mut full = seed.to_vec();
        full.extend_from_slice(sk.verifying_key().as_bytes());
        sshPutString(&mut priv_, &full);
        sshPutString(&mut priv_, b"comment");
        let mut pad = 1u8;
        while priv_.len() % 8 != 0 {
            priv_.push(pad);
            pad += 1;
        }
        let mut file = b"openssh-key-v1\0".to_vec();
        sshPutString(&mut file, b"none");
        sshPutString(&mut file, b"none");
        sshPutString(&mut file, b"");
        file.extend_from_slice(&1u32.to_be_bytes());
        sshPutString(&mut file, &pubBlob);
        sshPutString(&mut file, &priv_);
        let b64 = base64::engine::general_purpose::STANDARD.encode(&file);
        let pem = format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END OPENSSH PRIVATE KEY-----\n", b64);
        let signer = ParsePrivateKey(pem.as_bytes()).unwrap();
        assert_eq!(signer.PublicKey().Marshal(), pubBlob);
        let sig = signer.Sign(b"hello").unwrap();
        signer.PublicKey().Verify(b"hello", &sig).unwrap();
        assert!(ParsePrivateKey(b"nothing").is_err());
    }
}

/// MarshalAuthorizedKey serializes key for inclusion in an OpenSSH authorized_keys file.
pub fn MarshalAuthorizedKey(key: &dyn PublicKey) -> Vec<u8> {
    use base64::Engine;
    let mut b = Vec::new();
    b.extend_from_slice(key.Type().as_bytes());
    b.push(b' ');
    b.extend_from_slice(base64::engine::general_purpose::STANDARD.encode(key.Marshal()).as_bytes());
    b.push(b'\n');
    b
}

/// FingerprintSHA256 returns the user presentation of the key's fingerprint as unpadded base64 encoded sha256 hash.
pub fn FingerprintSHA256(pubKey: &dyn PublicKey) -> String {
    use base64::Engine;
    use sha2::Digest;
    let h = sha2::Sha256::digest(pubKey.Marshal());
    format!("SHA256:{}", base64::engine::general_purpose::STANDARD_NO_PAD.encode(h))
}
