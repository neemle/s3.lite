//! PORT OF go-src/internal/auth/credentials.go (382 lines)

#![warn(unused_must_use)]

mod constants;
mod credentials_key;
mod sorted_claims;
mod credentials;
mod exp_any;
mod rand_reader;
mod credential_error;

pub use constants::{
    ACCESS_KEY_MAX_LEN, ACCESS_KEY_MIN_LEN, ACCOUNT_OFF, ACCOUNT_ON, ALPHA_NUMERIC_TABLE,
    ALPHA_NUMERIC_TABLE_LEN, default_access_key, default_secret_key, IAM_POLICY_CLAIM_NAME_SA,
    RESERVED_CHARS, SECRET_KEY_MAX_LEN, SECRET_KEY_MIN_LEN,
};
pub use credentials_key::{
    anonymous_credentials, contains_reserved_chars, create_new_credentials_with_metadata,
    default_credentials, default_credentials_of, exp_to_int64, generate_access_key, generate_credentials,
    generate_credentials_from, generate_secret_key, get_new_credentials_with_metadata,
    get_new_credentials_with_metadata_from, is_access_key_valid, is_secret_key_valid,
    jwt_sign_with_access_key, time_sentinel, zero_time,
};
pub use sorted_claims::{create_credentials, extract_claims};
pub use credentials::Credentials;
pub use exp_any::ExpAny;
pub use credential_error::CredentialError;

use sorted_claims::{sorted_claims};
