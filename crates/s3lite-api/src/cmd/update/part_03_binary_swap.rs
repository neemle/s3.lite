// Staging and swapping of the server binary: the downloaded binary is checked (SHA-256, minisign signature) and
// written next to the executable as `.<name>.new`; the commit step swaps it in with `self-replace`.
use crate::prelude::*;
use sha2::Digest;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn current_exe_path() -> Result<PathBuf> {
    Ok(std::env::current_exe()?)
}

/// The staged copy of `exe`: `<dir>/.<name>.new`.
fn staged_path(exe: &Path) -> PathBuf {
    let name = exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    exe.with_file_name(format!(".{}.new", name))
}

fn create_staged(path: &Path) -> std::io::Result<std::fs::File> {
    let mut oo = std::fs::OpenOptions::new();
    oo.write(true).create(true).truncate(true);
    {
        use std::os::unix::fs::OpenOptionsExt;
        oo.mode(0o755);
    }
    oo.open(path)
}

/// Fails with the io error an update would hit when the directory of the executable is not writable.
pub(crate) fn check_binary_permissions() -> Result<()> {
    let staged = staged_path(&current_exe_path()?);
    drop(create_staged(&staged)?);
    let _ = std::fs::remove_file(&staged);
    Ok(())
}

/// Verifies `data` against the minisign `signature` file text with the base64 public key (a `.pub` file with its
/// "untrusted comment" line is accepted as well).
pub(crate) fn verify_minisign(pubkey: &str, signature: &[u8], data: &[u8]) -> Result<()> {
    let is_key_line = |line: &&str| !line.is_empty() && !line.starts_with("untrusted comment:");
    let line = pubkey.lines().map(str::trim).find(is_key_line).unwrap_or("");
    let key = minisign_verify::PublicKey::from_base64(line).map_err(|error| anyhow!("invalid minisign public key: {}", error))?;
    let signal = std::str::from_utf8(signature).map_err(|_| anyhow!("invalid minisign signature file"))?;
    let signal = minisign_verify::Signature::decode(signal).map_err(|error| anyhow!("invalid minisign signature: {}", error))?;
    key.verify(data, &signal, true).map_err(|error| anyhow!("signature verification failed: {}", error))
}

/// Downloads the minisign signature file.
pub(crate) async fn download_signature(transport: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let response = transport.get(url).send().await?;
    if !response.status().is_success() {
        return Err(anyhow!("downloading the signature from {} returned {}", url, response.status()));
    }
    Ok(response.bytes().await?.to_vec())
}

/// Reads the new binary from `update`, verifies the checksum and the signature `(public key, signature file)` when
/// given, and stages it next to the running executable; `commitStagedBinary` swaps it in.
pub(crate) fn stage_binary(mut update: impl Read, sha256: &[u8], signature: Option<(&str, &[u8])>) -> Result<()> {
    let mut data = Vec::new();
    update.read_to_end(&mut data)?;
    if !sha256.is_empty() {
        let sum = sha2::Sha256::digest(&data);
        if sum.as_slice() != sha256 {
            let (want, got) = (hex::encode(sha256), hex::encode(sum));
            return Err(anyhow!("Updated file has wrong checksum. Expected: {}, got: {}", want, got));
        }
    }
    if let Some((pubkey, signal)) = signature {
        verify_minisign(pubkey, signal, &data)?;
    }
    let staged = staged_path(&current_exe_path()?);
    let mut fp = create_staged(&staged)?;
    if let Err(error) = fp.write_all(&data) {
        drop(fp);
        let _ = std::fs::remove_file(&staged);
        return Err(error.into());
    }
    Ok(())
}

/// Replaces the running executable with the staged binary.
pub(crate) fn commit_staged_binary() -> Result<()> {
    let staged = staged_path(&current_exe_path()?);
    self_replace::self_replace(&staged)?;
    let _ = std::fs::remove_file(&staged);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use ed25519_dalek::Signer;

    const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

    // Builds a minisign public key line and signature file for `data` with a fixed key.
    fn sign(data: &[u8], prehashed: bool, trusted: &str) -> (String, String) {
        let sk = ed25519_dalek::SigningKey::from_bytes(&[5u8; 32]);
        let key_id = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut pk = b"Ed".to_vec();
        pk.extend_from_slice(&key_id);
        pk.extend_from_slice(sk.verifying_key().as_bytes());
        let signal = if prehashed { sk.sign(blake2::Blake2b512::digest(data).as_slice()) } else { sk.sign(data) };
        let mut blob = if prehashed { b"ED".to_vec() } else { b"Ed".to_vec() };
        blob.extend_from_slice(&key_id);
        blob.extend_from_slice(&signal.to_bytes());
        let mut bytes = signal.to_bytes().to_vec();
        bytes.extend_from_slice(trusted.as_bytes());
        let global = sk.sign(&bytes);
        let file = format!("untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {}\n{}\n", B64.encode(blob), trusted, B64.encode(global.to_bytes()));
        (B64.encode(pk), file)
    }

    #[test]
    fn minisign_round_trip() {
        let data = b"the new s3.lite binary";
        for prehashed in [false, true] {
            let (pk, file) = sign(data, prehashed, "timestamp:1 file:s3.lite");
            verify_minisign(&pk, file.as_bytes(), data).unwrap();
            assert!(verify_minisign(&pk, file.as_bytes(), b"tampered binary").is_err());
            // tampered trusted comment is caught by the global signature
            assert!(verify_minisign(&pk, file.replace("file:s3.lite", "file:evil").as_bytes(), data).is_err());
            // wrong key / garbage
            let wrong_key: String = pk.chars().rev().collect();
            assert!(verify_minisign(&wrong_key, file.as_bytes(), data).is_err());
            assert!(verify_minisign(&pk, b"junk", data).is_err());
        }
    }

    #[test]
    fn staged_path_is_hidden_next_to_the_binary() {
        assert_eq!(staged_path(Path::new("/opt/s3lite")), PathBuf::from("/opt/.s3lite.new"));
    }
}
