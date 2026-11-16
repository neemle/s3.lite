//! vendor shim `selfupdate` (owner: G4) -- stand-in for selfupdate.
//! File handling (prepare `.name.new`, commit with `.name.old` rollback) is real; minisign signature
//! verification (Verifier: Ed25519 and BLAKE2b-prehashed Ed25519 signatures plus the global trusted-comment signature) is real.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// crypto.Hash
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CryptoHash(pub u32);

/// crypto.SHA256
pub const SHA256: CryptoHash = CryptoHash(5);

/// Verifier validates the signature of an update (minisign).
#[derive(Debug, Clone, Default)]
pub struct Verifier {
    /// The minisign public key (the base64 line of a `.pub` file; the "untrusted comment" line is optional).
    pub publicKey: String,
    /// The raw text of the `.minisig` signature file.
    pub signature: Vec<u8>,
}

/// NewVerifier returns an empty verifier.
pub fn NewVerifier() -> Verifier {
    Verifier::default()
}

// minisign wire values
const minisignAlgEd: [u8; 2] = *b"Ed"; // signature over the message itself
const minisignAlgEdPrehashed: [u8; 2] = *b"ED"; // signature over BLAKE2b-512(message)

impl Verifier {
    /// LoadFromURL downloads the minisign signature from `url` and keeps the given public key.
    /// Needs a tokio runtime (the download is awaited from this synchronous API).
    pub fn LoadFromURL(&mut self, url: &str, pubkey: &str, transport: reqwest::Client) -> Result<()> {
        let h = tokio::runtime::Handle::try_current().map_err(|_| anyhow!("selfupdate: LoadFromURL needs a tokio runtime"))?;
        let url = url.to_string();
        let body = tokio::task::block_in_place(|| {
            h.block_on(async move {
                let resp = transport.get(&url).send().await.map_err(|e| anyhow!("selfupdate: {}", e))?;
                let status = resp.status();
                if !status.is_success() {
                    return Err(anyhow!("selfupdate: downloading the signature from {} returned {}", url, status));
                }
                Ok(resp.bytes().await.map_err(|e| anyhow!("selfupdate: {}", e))?.to_vec())
            })
        })?;
        self.publicKey = pubkey.to_string();
        self.signature = body;
        Ok(())
    }

    /// LoadFromFile loads the signature from a local file.
    pub fn LoadFromFile(&mut self, sigPath: &str, pubkey: &str) -> Result<()> {
        self.signature = std::fs::read(sigPath)?;
        self.publicKey = pubkey.to_string();
        Ok(())
    }

    /// Verify checks the update's signature.
    pub fn Verify(&self, data: &[u8]) -> Result<()> {
        use base64::Engine;
        use blake2::Digest as _;
        use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
        let b64 = base64::engine::general_purpose::STANDARD;

        // public key: base64( "Ed" | key id (8) | ed25519 public key (32) ), possibly preceded by the comment line
        let pkLine = self.publicKey.lines().map(|l| l.trim()).find(|l| !l.is_empty() && !l.starts_with("untrusted comment:")).unwrap_or("");
        let pk = b64.decode(pkLine).map_err(|e| anyhow!("selfupdate: invalid minisign public key: {}", e))?;
        if pk.len() != 42 || pk[..2] != minisignAlgEd {
            return Err(anyhow!("selfupdate: invalid minisign public key"));
        }
        let (keyID, pkBytes) = (&pk[2..10], &pk[10..42]);
        let vk = VerifyingKey::from_bytes(pkBytes.try_into().unwrap()).map_err(|e| anyhow!("selfupdate: invalid minisign public key: {}", e))?;

        // signature file: untrusted comment / base64(alg | key id | sig (64)) / trusted comment / base64(global sig (64))
        let text = String::from_utf8_lossy(&self.signature).into_owned();
        let lines: Vec<&str> = text.lines().map(|l| l.trim_end_matches('\r')).collect();
        if lines.len() < 2 || !lines[0].starts_with("untrusted comment:") {
            return Err(anyhow!("selfupdate: invalid minisign signature file"));
        }
        let sig = b64.decode(lines[1].trim()).map_err(|e| anyhow!("selfupdate: invalid minisign signature: {}", e))?;
        if sig.len() != 74 {
            return Err(anyhow!("selfupdate: invalid minisign signature length"));
        }
        let alg: [u8; 2] = [sig[0], sig[1]];
        if sig[2..10] != *keyID {
            return Err(anyhow!("selfupdate: signature was made with a different key (key id mismatch)"));
        }
        let sigBytes: [u8; 64] = sig[10..74].try_into().unwrap();
        let signature = Signature::from_bytes(&sigBytes);
        let verified = if alg == minisignAlgEdPrehashed {
            vk.verify(blake2::Blake2b512::digest(data).as_slice(), &signature)
        } else if alg == minisignAlgEd {
            vk.verify(data, &signature)
        } else {
            return Err(anyhow!("selfupdate: unsupported minisign signature algorithm"));
        };
        verified.map_err(|_| anyhow!("selfupdate: signature verification failed"))?;

        // the trusted comment is covered by a second signature over (signature | trusted comment)
        if let (Some(tc), Some(global)) = (lines.get(2).and_then(|l| l.strip_prefix("trusted comment:")), lines.get(3)) {
            let tc = tc.strip_prefix(' ').unwrap_or(tc);
            let g = b64.decode(global.trim()).map_err(|e| anyhow!("selfupdate: invalid minisign global signature: {}", e))?;
            let g: [u8; 64] = g.as_slice().try_into().map_err(|_| anyhow!("selfupdate: invalid minisign global signature length"))?;
            let mut msg = sigBytes.to_vec();
            msg.extend_from_slice(tc.as_bytes());
            vk.verify(&msg, &Signature::from_bytes(&g)).map_err(|_| anyhow!("selfupdate: trusted comment verification failed"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod verifier_tests {
    use super::*;
    use base64::Engine;
    use blake2::Digest as _;
    use ed25519_dalek::Signer;

    const b64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

    // Builds a minisign public key line and signature file for `data` with a fixed key.
    fn sign(data: &[u8], prehashed: bool, trusted: &str) -> (String, String) {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[5u8; 32]);
        let keyID = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut pk = b"Ed".to_vec();
        pk.extend_from_slice(&keyID);
        pk.extend_from_slice(sk.verifying_key().as_bytes());
        let sig = if prehashed { sk.sign(blake2::Blake2b512::digest(data).as_slice()) } else { sk.sign(data) };
        let mut blob = if prehashed { b"ED".to_vec() } else { b"Ed".to_vec() };
        blob.extend_from_slice(&keyID);
        blob.extend_from_slice(&sig.to_bytes());
        let mut g = sig.to_bytes().to_vec();
        g.extend_from_slice(trusted.as_bytes());
        let global = sk.sign(&g);
        let file = format!("untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {}\n{}\n", b64.encode(blob), trusted, b64.encode(global.to_bytes()));
        (b64.encode(pk), file)
    }

    #[test]
    fn minisignRoundTrip() {
        let data = b"the new s3.lite binary";
        for prehashed in [false, true] {
            let (pk, file) = sign(data, prehashed, "timestamp:1 file:s3.lite");
            let v = Verifier { publicKey: pk.clone(), signature: file.clone().into_bytes() };
            v.Verify(data).unwrap();
            assert!(v.Verify(b"tampered binary").is_err());
            // tampered trusted comment is caught by the global signature
            let forged = Verifier { publicKey: pk.clone(), signature: file.replace("file:s3.lite", "file:evil").into_bytes() };
            assert!(forged.Verify(data).is_err());
            // key id mismatch / garbage
            let (_, other) = sign(data, prehashed, "x");
            let mut wrongKey = pk.clone().into_bytes();
            wrongKey.reverse();
            assert!(Verifier { publicKey: String::from_utf8(wrongKey).unwrap(), signature: other.into_bytes() }.Verify(data).is_err());
            assert!(Verifier { publicKey: pk, signature: b"junk".to_vec() }.Verify(data).is_err());
        }
    }

    #[test]
    fn loadFromFile() {
        let (pk, file) = sign(b"abc", true, "t");
        let p = std::env::temp_dir().join(format!("s3lite-selfupdate-{}.minisig", std::process::id()));
        std::fs::write(&p, file).unwrap();
        let mut v = NewVerifier();
        v.LoadFromFile(p.to_str().unwrap(), &pk).unwrap();
        v.Verify(b"abc").unwrap();
        let _ = std::fs::remove_file(&p);
    }
}

/// Options give additional parameters when calling Apply.
#[derive(Debug, Clone)]
pub struct Options {
    /// TargetPath defines the path to the file to update. The empty string means 'the executable file of the running program'.
    pub TargetPath: String,
    /// Create TargetPath replacement with this file mode. If zero, defaults to 0755.
    pub TargetMode: u32,
    /// Checksum of the new binary to verify against. If nil, no checksum or signature verification is done.
    pub Checksum: Vec<u8>,
    /// Verifier for the signature of the update.
    pub Verifier: Option<Verifier>,
    /// Use SHA256 if empty.
    pub Hash: CryptoHash,
    /// Store the old executable file at this path after a successful update. The empty string means the old executable file will be removed after the update.
    pub OldSavePath: String,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            TargetPath: String::new(),
            TargetMode: 0,
            Checksum: Vec::new(),
            Verifier: None,
            Hash: CryptoHash(0),
            OldSavePath: String::new(),
        }
    }
}

/// rollbackErr is returned when a rollback after a failed update also failed.
#[derive(Debug)]
pub struct rollbackErr {
    pub error: String,
    pub rollbackErr: String,
}

impl std::fmt::Display for rollbackErr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error)
    }
}

impl std::error::Error for rollbackErr {}

/// RollbackError takes an error value returned by Apply and returns the error, if any,
/// that occurred when attempting to roll back from a failed update.
pub fn RollbackError(err: &Error) -> Option<Error> {
    match s3lite_errkit::find::<_, rollbackErr>(&err) {
        Some(e) => Some(anyhow!("{}", e.rollbackErr)),
        None => None,
    }
}

impl Options {
    fn getPath(&self) -> Result<PathBuf> {
        if self.TargetPath == "" {
            Ok(std::env::current_exe()?)
        } else {
            Ok(PathBuf::from(&self.TargetPath))
        }
    }

    fn getMode(&self) -> u32 {
        if self.TargetMode == 0 {
            0o755
        } else {
            self.TargetMode
        }
    }

    fn newPathOf(&self, path: &Path) -> PathBuf {
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        dir.join(format!(".{}.new", name))
    }

    fn oldPathOf(&self, path: &Path) -> PathBuf {
        if self.OldSavePath != "" {
            return PathBuf::from(&self.OldSavePath);
        }
        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        dir.join(format!(".{}.old", name))
    }

    fn openNew(&self, newPath: &Path) -> std::io::Result<std::fs::File> {
        let mut oo = std::fs::OpenOptions::new();
        oo.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            oo.mode(self.getMode());
        }
        oo.open(newPath)
    }

    /// CheckPermissions determines whether the process has the correct permissions to
    /// perform the requested update. If the update can proceed, it returns nil, otherwise
    /// it returns the error that would occur if an update were attempted.
    pub fn CheckPermissions(&self) -> Result<()> {
        // get the directory the file exists in
        let path = self.getPath()?;
        let newPath = self.newPathOf(&path);

        // attempt to open a file in the file's directory
        let fp = self.openNew(&newPath)?;
        drop(fp);
        let _ = std::fs::remove_file(&newPath);
        Ok(())
    }
}

/// PrepareAndCheckBinary reads the new binary from `update`, verifies its checksum / signature and
/// stages it next to the target as `.<name>.new`. Call CommitBinary to swap it in.
pub fn PrepareAndCheckBinary<R: Read>(mut update: R, opts: Options) -> Result<()> {
    use sha2::Digest;
    // get target path
    let targetPath = opts.getPath()?;
    let newPath = opts.newPathOf(&targetPath);

    let mut data = Vec::new();
    update.read_to_end(&mut data)?;

    // verify checksum if provided
    if opts.Checksum.len() > 0 {
        let sum = sha2::Sha256::digest(&data).to_vec();
        if sum != opts.Checksum {
            return Err(anyhow!(
                "Updated file has wrong checksum. Expected: {}, got: {}",
                hex::encode(&opts.Checksum),
                hex::encode(&sum)
            ));
        }
    }

    // verify signature if provided
    if let Some(v) = &opts.Verifier {
        v.Verify(&data)?;
    }

    // Copy the contents of newbinary to a new executable file
    let mut fp = opts.openNew(&newPath)?;
    let res = fp.write_all(&data);
    drop(fp);
    if let Err(e) = res {
        let _ = std::fs::remove_file(&newPath);
        return Err(e.into());
    }
    Ok(())
}

/// CommitBinary swaps the staged `.<name>.new` binary into place of the target, keeping the old one as
/// `.<name>.old` (or OldSavePath) and rolling back on failure.
pub fn CommitBinary(opts: Options) -> Result<()> {
    let targetPath = opts.getPath()?;
    let newPath = opts.newPathOf(&targetPath);
    let oldPath = opts.oldPathOf(&targetPath);

    // delete any existing old exec file - this is necessary on Windows for two reasons:
    // 1. after a successful update, Windows can't remove the .old file because the process is still running
    // 2. windows rename operations fail if the destination file already exists
    let _ = std::fs::remove_file(&oldPath);

    // move the existing executable to a new file in the same directory
    std::fs::rename(&targetPath, &oldPath)?;

    // move the new executable in to become the new program
    if let Err(err) = std::fs::rename(&newPath, &targetPath) {
        // move unsuccessful
        //
        // The filesystem is now in a bad state. We have successfully
        // moved the existing binary to a new location, but we couldn't move the new
        // binary to take its place. That means there is no file where the current executable binary
        // used to be!
        // Try to rollback by restoring the old binary to its original path.
        if let Err(rerr) = std::fs::rename(&oldPath, &targetPath) {
            return Err(anyhow::Error::new(rollbackErr { error: err.to_string(), rollbackErr: rerr.to_string() }));
        }
        return Err(err.into());
    }

    // move successful, remove the old binary if needed
    if opts.OldSavePath == "" {
        // errRemove is ignored on purpose: on Windows the running executable can't be removed
        let _ = std::fs::remove_file(&oldPath);
    }
    Ok(())
}
