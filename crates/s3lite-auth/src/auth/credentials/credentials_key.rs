use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use chrono::{TimeZone, Utc};
use rand::Rng as _;
use std::io::Read;
use crate::auth::credentials::constants::{ACCESS_KEY_MAX_LEN, ACCESS_KEY_MIN_LEN, ACCOUNT_ON, ALPHA_NUMERIC_TABLE, ALPHA_NUMERIC_TABLE_LEN, RESERVED_CHARS, SECRET_KEY_MAX_LEN, SECRET_KEY_MIN_LEN};
use crate::auth::credentials::sorted_claims;
use crate::auth::credentials::Credentials;
use crate::auth::credentials::ExpAny;
use crate::auth::credentials::rand_reader::RandReader;

/// AnonymousCredentials simply points to empty credentials
pub fn anonymous_credentials() -> Credentials {
    Credentials::default()
}

/// ContainsReservedChars - returns whether the input string contains reserved characters.
pub fn contains_reserved_chars(text: &str) -> bool {
    text.chars().any(|character| RESERVED_CHARS.contains(character))
}

/// IsAccessKeyValid - validate access key for right length.
pub fn is_access_key_valid(access_key: &str) -> bool {
    access_key.len() >= ACCESS_KEY_MIN_LEN
}

/// IsSecretKeyValid - validate secret key for right length.
pub fn is_secret_key_valid(secret_key: &str) -> bool {
    secret_key.len() >= SECRET_KEY_MIN_LEN
}

/// Default access credentials
pub fn default_credentials() -> Credentials {
    default_credentials_of(s3lite_kernel::domain::kernel::vendor::active())
}

/// Default access credentials of the given vendor profile.
pub fn default_credentials_of(vendor: &s3lite_kernel::domain::kernel::vendor::Vendor) -> Credentials {
    Credentials {
        access_key: vendor.default_credential().to_string(),
        secret_key: vendor.default_credential().to_string(),
        ..Default::default()
    }
}

/// Go zero time.Time{} (0001-01-01T00:00:00Z)
pub fn zero_time() -> Timestamp {
    // 62135596800 seconds before the Unix epoch
    Timestamp(chrono::DateTime::<Utc>::UNIX_EPOCH - chrono::TimeDelta::seconds(62_135_596_800))
}

pub(super) fn is_zero(timestamp: &Timestamp) -> bool {
    *timestamp == zero_time()
}

pub(crate) fn default_expiration() -> Timestamp {
    zero_time()
}

/// var timeSentinel = time.Unix(0, 0).UTC()
pub fn time_sentinel() -> Timestamp {
    Timestamp::epoch()
}

/// ExpToInt64 - convert input interface value to int64.
pub fn exp_to_int64(exp_i: ExpAny) -> Result<i64> {
    let (exp_at, err): (i64, Option<Error>) = match exp_i {
        ExpAny::String(exp) => match exp.parse::<i64>() {
            Ok(seconds) => (seconds, None),
            Err(error) => (0, Some(error.into())),
        },
        ExpAny::Float64(exp) => (exp as i64, None),
        ExpAny::Int64(exp) => (exp, None),
        ExpAny::Int(exp) => (exp as i64, None),
        ExpAny::Uint64(exp) => (exp as i64, None),
        ExpAny::Uint(exp) => (exp as i64, None),
        ExpAny::JsonNumber(exp) => match exp.parse::<i64>() {
            Ok(seconds) => (seconds, None),
            Err(error) => (0, Some(error.into())),
        },
        ExpAny::Duration(exp) => {
            let secs = i64::try_from(exp.as_secs()).unwrap_or(i64::MAX);
            (Timestamp::now().timestamp().saturating_add(secs), None)
        }
        ExpAny::Nil => (0, None),
        ExpAny::Other => (0, Some(anyhow!("invalid token expiry"))),
    };
    if exp_at < 0 {
        return Err(anyhow!("invalid token expiry"));
    }
    match err {
        Some(error) => Err(error),
        None => Ok(exp_at),
    }
}

/// GenerateCredentials - creates randomly generated credentials of maximum
/// allowed length. The lengths are valid and the thread random generator does not fail, so this does not either.
pub fn generate_credentials() -> (String, String) {
    let mut random = rand::rng();
    let mut access_bytes = [0u8; ACCESS_KEY_MAX_LEN];
    random.fill_bytes(&mut access_bytes);
    let mut secret_bytes = [0u8; secret_key_byte_len(SECRET_KEY_MAX_LEN)];
    random.fill_bytes(&mut secret_bytes);
    (access_key_from_bytes(&access_bytes), secret_key_from_bytes(&secret_bytes))
}

/// generate_credentials_from - the same with the random bytes read from `random`; the lengths are valid, so only the reader can
/// fail.
pub fn generate_credentials_from(random: &mut dyn Read) -> Result<(String, String)> {
    let access_key = generate_access_key(ACCESS_KEY_MAX_LEN as isize, Some(&mut *random))?;
    let secret_key = generate_secret_key(SECRET_KEY_MAX_LEN as isize, Some(random))?;
    Ok((access_key, secret_key))
}

/// GenerateAccessKey returns a new access key generated randomly using
/// the given io.Reader. If random is nil, crypto/rand.Reader is used.
/// If length <= 0, the access key length is chosen automatically.
///
/// GenerateAccessKey returns an error if length is too small for a valid
/// access key.
pub fn generate_access_key(mut length: isize, random: Option<&mut dyn Read>) -> Result<String> {
    let mut osrng = RandReader;
    let random: &mut dyn Read = match random {
        Some(reader) => reader,
        None => &mut osrng,
    };
    if length <= 0 {
        length = ACCESS_KEY_MAX_LEN as isize;
    }
    if length < ACCESS_KEY_MIN_LEN as isize {
        return Err(anyhow!("auth: access key length is too short"));
    }

    let mut key = vec![0u8; length as usize];
    random.read_exact(&mut key)?;
    Ok(access_key_from_bytes(&key))
}

/// The access key the random bytes make: one character of the alphanumeric table per byte.
fn access_key_from_bytes(bytes: &[u8]) -> String {
    let table = ALPHA_NUMERIC_TABLE.as_bytes();
    bytes.iter().map(|byte| char::from(table[(byte % ALPHA_NUMERIC_TABLE_LEN) as usize])).collect()
}

/// GenerateSecretKey returns a new secret key generated randomly using
/// the given io.Reader. If random is nil, crypto/rand.Reader is used.
/// If length <= 0, the secret key length is chosen automatically.
///
/// GenerateSecretKey returns an error if length is too small for a valid
/// secret key.
pub fn generate_secret_key(mut length: isize, random: Option<&mut dyn Read>) -> Result<String> {
    let mut osrng = RandReader;
    let random: &mut dyn Read = match random {
        Some(reader) => reader,
        None => &mut osrng,
    };
    if length <= 0 {
        length = SECRET_KEY_MAX_LEN as isize;
    }
    if length < SECRET_KEY_MIN_LEN as isize {
        return Err(anyhow!("auth: secret key length is too short"));
    }

    let mut key = vec![0u8; secret_key_byte_len(length as usize)];
    random.read_exact(&mut key)?;
    Ok(secret_key_from_bytes(&key))
}

/// base64.RawStdEncoding.DecodedLen(length): the random bytes of a secret key of `length` characters.
const fn secret_key_byte_len(length: usize) -> usize {
    length * 6 / 8
}

/// The secret key the random bytes make: their unpadded base64 with `/` replaced by `+`.
fn secret_key_from_bytes(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes).replace('/', "+")
}

/// GetNewCredentialsWithMetadata generates and returns new credential with expiry.
pub fn get_new_credentials_with_metadata(
    claims: &mut serde_json::Map<String, serde_json::Value>,
    token_secret: &str,
) -> Result<Credentials> {
    get_new_credentials_with_metadata_from(&mut RandReader, claims, token_secret)
}

/// get_new_credentials_with_metadata_from - the same with the random bytes read from `random`.
pub fn get_new_credentials_with_metadata_from(
    random: &mut dyn Read,
    claims: &mut serde_json::Map<String, serde_json::Value>,
    token_secret: &str,
) -> Result<Credentials> {
    let (access_key, secret_key) = generate_credentials_from(random)?;
    create_new_credentials_with_metadata(&access_key, &secret_key, claims, token_secret)
}

/// CreateNewCredentialsWithMetadata - creates new credentials using the specified access & secret keys
/// and generate a session token if a secret token is provided.
pub fn create_new_credentials_with_metadata(
    access_key: &str,
    secret_key: &str,
    claims: &mut serde_json::Map<String, serde_json::Value>,
    token_secret: &str,
) -> Result<Credentials> {
    let mut cred = Credentials::default();
    if access_key.len() < ACCESS_KEY_MIN_LEN || access_key.len() > ACCESS_KEY_MAX_LEN {
        return Err(anyhow!(
            "access key length should be between {} and {}",
            ACCESS_KEY_MIN_LEN,
            ACCESS_KEY_MAX_LEN
        ));
    }

    if secret_key.len() < SECRET_KEY_MIN_LEN || secret_key.len() > SECRET_KEY_MAX_LEN {
        return Err(anyhow!(
            "secret key length should be between {} and {}",
            SECRET_KEY_MIN_LEN,
            SECRET_KEY_MAX_LEN
        ));
    }

    cred.access_key = access_key.to_string();
    cred.secret_key = secret_key.to_string();
    cred.status = ACCOUNT_ON.to_string();

    if token_secret == "" {
        cred.expiration = time_sentinel();
        return Ok(cred);
    }

    let expiry = exp_to_int64(claims.get("exp").map_or(ExpAny::Nil, |value| ExpAny::from(value)))?;
    cred.expiration = expiration_time(expiry)?;

    cred.session_token = jwt_sign_with_access_key(&cred.access_key, claims, token_secret);

    Ok(cred)
}

/// expiration_time - the instant of a Unix expiry; one beyond the calendar range is not representable (Go's
/// time.Unix would wrap) and rejected.
fn expiration_time(expiry: i64) -> Result<Timestamp> {
    Utc.timestamp_opt(expiry, 0)
        .single()
        .map(Timestamp)
        .ok_or_else(|| anyhow!("invalid token expiry"))
}

/// JWTSignWithAccessKey - generates a session token.
pub fn jwt_sign_with_access_key(
    access_key: &str,
    claim_map: &mut serde_json::Map<String, serde_json::Value>,
    token_secret: &str,
) -> String {
    claim_map.insert(
        "accessKey".to_string(),
        serde_json::Value::String(access_key.to_string()),
    );
    // base_claims.NewWithClaims(base_claims.SigningMethodHS512, base_claims.MapClaims(m)).SignedString([]byte(tokenSecret))
    use base64::Engine;
    use hmac::{Hmac, Mac};
    let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let header = enc.encode(br#"{"alg":"HS512","typ":"JWT"}"#);
    // json.Marshal of a map[string]interface{} sorts the keys, at every nesting level, and escapes <, >, & (and U+2028/9)
    // as \u00XX; those characters can only occur inside strings
    let json = serde_json::Value::Object(sorted_claims(claim_map)).to_string();
    let json = json
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let claims = enc.encode(json.as_bytes());
    let signing = format!("{}.{}", header, claims);
    let mut mac = crate::mac::keyed_mac::<Hmac<sha2::Sha512>>(token_secret.as_bytes());
    mac.update(signing.as_bytes());
    let signal = enc.encode(mac.finalize().into_bytes());
    format!("{}.{}", signing, signal)
}
#[cfg(test)]
#[path = "credentials_key_tests.rs"]
mod credentials_key_tests;
