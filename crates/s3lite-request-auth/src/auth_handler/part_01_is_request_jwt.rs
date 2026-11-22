use s3lite_service_core::cmd::AuthCtx;
use s3lite_service_core::cmd::ReqHead;
use s3lite_service_core::cmd::Result;
use s3lite_service_core::cmd::get_claims_from_token_with_secret_with;
use std::collections::HashMap;
use s3lite_auth::auth;
use crate::internal::http as xhttp;
use s3lite_auth::jwt as xjwt;
use crate::internal::logger;
use s3lite_policy::domain::policy;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.





















// Fetch the security token set by the client.
pub fn get_session_token(request_head: &ReqHead) -> String {
    let token = xhttp::hdr::get(&request_head.headers, xhttp::AMZ_SECURITY_TOKEN);
    if !token.is_empty() {
        return token;
    }
    request_head.form().get_value(xhttp::AMZ_SECURITY_TOKEN)
}




// Fetch claims in the security token returned by the client.
pub fn get_claims_from_token_with(auth: &AuthCtx<'_>, token: &str) -> Result<HashMap<String, serde_json::Value>> {
    let jwt_claims = get_claims_from_token_with_secret_with(auth, token, &auth.iam.active_cred.read().secret_key)?;
    Ok(jwt_claims.map().into_iter().collect())
}
