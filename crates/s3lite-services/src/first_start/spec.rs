//! First-start bootstrap from environment variables (DOS-81): the pure half.
//!
//! `parse_env` turns the process environment (any lookup function, so tests use a fake map) into a
//! validated [`BootstrapSpec`]; nothing here touches the object layer or IAM. Variables (every name is also
//! read under the legacy spellings, resolved by the lookup function):
//!
//! * `S3LITE_DEFAULT_BUCKETS`    comma separated bucket list, each entry `name` or `name:flag[+flag]`
//!   with the flags `versioning` and `lock` (object lock, implies versioning).
//! * `S3LITE_DEFAULT_ACCESS_KEY` + `S3LITE_DEFAULT_SECRET_KEY`  an extra access key pair (a service account of
//!   the root user), both or none.
//!
//! The root credentials keep their existing variables (`S3LITE_ROOT_USER`/`S3LITE_ROOT_PASSWORD`, the legacy
//! `S3LITE_ACCESS_KEY`/`S3LITE_SECRET_KEY`); they are not parsed here. Error text never contains a secret.
use std::collections::HashSet;
use std::fmt;

pub(crate) const ENV_BUCKETS: &str = "S3LITE_DEFAULT_BUCKETS";
pub(crate) const ENV_ACCESS_KEY: &str = "S3LITE_DEFAULT_ACCESS_KEY";
pub(crate) const ENV_SECRET_KEY: &str = "S3LITE_DEFAULT_SECRET_KEY";

const ACCESS_KEY_MIN: usize = 3;
const ACCESS_KEY_MAX: usize = 20;
const SECRET_KEY_MIN: usize = 8;
const FLAGS_HELP: &str = "supported flags: versioning, lock";

/// BucketSpec is one default bucket. The flags only apply when the bucket is created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketSpec {
    pub name: String,
    pub versioning: bool,
    pub object_lock: bool,
}

/// Secret hides its value from `Debug`; `expose` is the only way to read it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: &str) -> Secret {
        Secret(value.to_string())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// AccessKeySpec is the extra key pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessKeySpec {
    pub access_key: String,
    pub secret_key: Secret,
}

/// BootstrapSpec is the validated description of what the environment asks to exist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootstrapSpec {
    pub buckets: Vec<BucketSpec>,
    pub access_key: Option<AccessKeySpec>,
}

impl BootstrapSpec {
    pub fn is_empty(&self) -> bool {
        self.buckets.is_empty() && self.access_key.is_none()
    }

    /// check_against_root rejects an extra key that collides with the root access key.
    pub(crate) fn check_against_root(&self, root_access_key: &str) -> Result<(), SpecError> {
        match &self.access_key {
            Some(k) if k.access_key == root_access_key => Err(SpecError::new(
                ENV_ACCESS_KEY,
                "must differ from the root access key (S3LITE_ROOT_USER / S3LITE_ACCESS_KEY)",
            )),
            _ => Ok(()),
        }
    }
}

/// SpecError names the offending variable and says what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecError {
    pub var: &'static str,
    pub message: String,
}

impl SpecError {
    pub fn new(var: &'static str, message: &str) -> SpecError {
        SpecError {
            var,
            message: message.to_string(),
        }
    }
}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.var, self.message)
    }
}

/// SpecErrors is every problem found in one pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpecErrors(pub Vec<SpecError>);

impl fmt::Display for SpecErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parts: Vec<String> = self.0.iter().map(std::string::ToString::to_string).collect();
        f.write_str(&parts.join("; "))
    }
}

impl std::error::Error for SpecErrors {}

/// parse_env reads the bootstrap variables through `get` (empty values must be reported as `None`).
pub(crate) fn parse_env(get: &dyn Fn(&str) -> Option<String>) -> Result<BootstrapSpec, SpecErrors> {
    let mut errs = Vec::new();
    let buckets = match get(ENV_BUCKETS) {
        Some(raw) => parse_buckets(&raw, &mut errs),
        None => Vec::new(),
    };
    let access_key = parse_access_key(get(ENV_ACCESS_KEY), get(ENV_SECRET_KEY), &mut errs);
    if errs.is_empty() {
        Ok(BootstrapSpec { buckets, access_key })
    } else {
        Err(SpecErrors(errs))
    }
}

fn parse_buckets(raw: &str, errs: &mut Vec<SpecError>) -> Vec<BucketSpec> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (i, entry) in raw.split(',').enumerate() {
        match parse_bucket_entry(entry) {
            Err(message) => errs.push(SpecError::new(
                ENV_BUCKETS,
                &format!("entry {} ({:?}): {}", i + 1, entry, message),
            )),
            Ok(bucket) if !seen.insert(bucket.name.clone()) => errs.push(SpecError::new(
                ENV_BUCKETS,
                &format!("bucket {:?} is listed more than once", bucket.name),
            )),
            Ok(bucket) => out.push(bucket),
        }
    }
    out
}

fn parse_bucket_entry(entry: &str) -> Result<BucketSpec, String> {
    let entry = entry.trim();
    if entry.is_empty() {
        return Err("empty entry (stray comma?)".to_string());
    }
    let (name, flags) = match entry.split_once(':') {
        Some((n, f)) => (n, Some(f)),
        None => (entry, None),
    };
    check_bucket_name(name)?;
    let (versioning, object_lock) = parse_flags(flags)?;
    Ok(BucketSpec {
        name: name.to_string(),
        versioning,
        object_lock,
    })
}

fn check_bucket_name(name: &str) -> Result<(), String> {
    if name.starts_with('.') || !crate::cmd::is_valid_bucket_name(name) {
        return Err(
            "not a valid S3 bucket name (3-63 characters of lowercase letters, digits, '.' and '-', \
             starting and ending with a letter or digit, not shaped like an IP address)"
                .to_string(),
        );
    }
    Ok(())
}

fn parse_flags(flags: Option<&str>) -> Result<(bool, bool), String> {
    let (mut versioning, mut object_lock) = (false, false);
    let Some(flags) = flags else { return Ok((false, false)) };
    for flag in flags.split('+') {
        match flag.trim().to_ascii_lowercase().as_str() {
            "versioning" => versioning = true,
            "lock" => {
                object_lock = true;
                versioning = true;
            }
            other => return Err(format!("unknown flag {other:?} ({FLAGS_HELP})")),
        }
    }
    Ok((versioning, object_lock))
}

fn parse_access_key(ak: Option<String>, sk: Option<String>, errs: &mut Vec<SpecError>) -> Option<AccessKeySpec> {
    match (ak, sk) {
        (None, None) => None,
        (Some(_), None) => {
            errs.push(SpecError::new(
                ENV_SECRET_KEY,
                "must be set together with S3LITE_DEFAULT_ACCESS_KEY",
            ));
            None
        }
        (None, Some(_)) => {
            errs.push(SpecError::new(
                ENV_ACCESS_KEY,
                "must be set together with S3LITE_DEFAULT_SECRET_KEY",
            ));
            None
        }
        (Some(ak), Some(sk)) => {
            let before = errs.len();
            check_access_key(&ak, errs);
            check_secret_key(&sk, errs);
            (errs.len() == before).then(|| AccessKeySpec {
                access_key: ak,
                secret_key: Secret::new(&sk),
            })
        }
    }
}

fn check_access_key(ak: &str, errs: &mut Vec<SpecError>) {
    if ak.len() < ACCESS_KEY_MIN || ak.len() > ACCESS_KEY_MAX {
        let message = format!(
            "length must be between {ACCESS_KEY_MIN} and {ACCESS_KEY_MAX} characters"
        );
        errs.push(SpecError::new(ENV_ACCESS_KEY, &message));
    }
    if ak.contains(['=', ',']) {
        errs.push(SpecError::new(ENV_ACCESS_KEY, "must not contain '=' or ','"));
    }
}

fn check_secret_key(sk: &str, errs: &mut Vec<SpecError>) {
    if sk.len() < SECRET_KEY_MIN {
        let message = format!("must be at least {SECRET_KEY_MIN} characters long");
        errs.push(SpecError::new(ENV_SECRET_KEY, &message));
    }
}

#[cfg(test)]
pub mod tests;
