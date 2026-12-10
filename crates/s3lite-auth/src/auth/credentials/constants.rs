
// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// base_claims "internal/jwt"

/// Minimum length for s3.lite access key.
pub const ACCESS_KEY_MIN_LEN: usize = 3;

/// Maximum length for s3.lite access key.
/// There is no max length enforcement for access keys
pub const ACCESS_KEY_MAX_LEN: usize = 20;

/// Minimum length for s3.lite secret key for both server
pub const SECRET_KEY_MIN_LEN: usize = 8;

/// Maximum secret key length for s3.lite, this
/// is used when autogenerating new credentials.
/// There is no max length enforcement for secret keys
pub const SECRET_KEY_MAX_LEN: usize = 40;

/// Alpha numeric table used for generating access keys.
pub const ALPHA_NUMERIC_TABLE: &str = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Total length of the alpha numeric table.
pub const ALPHA_NUMERIC_TABLE_LEN: u8 = ALPHA_NUMERIC_TABLE.len() as u8;

pub const RESERVED_CHARS: &str = "=,";

/// The default root credential: the access key and the secret key are the same word.
const DEFAULT_CREDENTIAL: &str = "s3liteadmin";

pub fn default_access_key() -> &'static str {
    DEFAULT_CREDENTIAL
}

pub fn default_secret_key() -> &'static str {
    DEFAULT_CREDENTIAL
}

/// claim key found in credentials which are service accounts
pub const IAM_POLICY_CLAIM_NAME_SA: &str = "sa-policy";

/// AccountOn indicates that credentials are enabled
pub const ACCOUNT_ON: &str = "on";

/// AccountOff indicates that credentials are disabled
pub const ACCOUNT_OFF: &str = "off";
