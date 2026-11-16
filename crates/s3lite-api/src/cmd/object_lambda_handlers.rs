//! PORT OF go-src/cmd/object-lambda-handlers.go (227 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use s3lite_time::Timestamp;
use super::*;
use crate::prelude::*;
use crate::internal::auth;
use crate::internal::config::lambda::event as levent;
use crate::internal::hash::sha256;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::s3_client as s3client;
use crate::s3_client::pkg::credentials;
use crate::pkg::policy;
use crate::vendor::mux;
use crate::vendor::gzhttp; // github.com/klauspost/compress/gzhttp
use crate::vendor::net_http::{self as http, Request};
use crate::vendor::net_url as url;

// var getLambdaEventData = func(...)
pub fn getLambdaEventData(app: &AppState, bucket: &str, object: &str, cred: auth::Credentials, r: &Request) -> Result<levent::Event> {
    let mut host = app.rt.local_node_name.read().clone();
    let mut secure = app.rt.is_tls.load(std::sync::atomic::Ordering::SeqCst);
    if let Some(u) = app.rt.srv_endpoint_url.as_ref() {
        host = u.Host.clone();
        secure = u.Scheme == "https";
    }

    let mut duration = cred.Expiration.signed_duration_since(*Timestamp::now()).to_std().unwrap_or(Duration::ZERO);
    if duration > Duration::from_secs(3600) || duration < Duration::from_secs(3600) {
        // Always limit to 1 hour.
        duration = Duration::from_secs(3600);
    }

    let clnt = s3client::New(&host, s3client::Options {
        Creds: credentials::NewStaticV4(&cred.AccessKey, &cred.SecretKey, &cred.SessionToken),
        Secure: secure,
        Transport: app.repl.remote_target_transport.clone(),
        Region: app.cfg.site.read().Region(),
        MaxRetries: s3client::NoRetries,
        ..Default::default()
    })?;

    let mut reqParams = url::Values::default();
    let partNumberStr = r.Form.Get("partNumber");
    if partNumberStr != "" {
        reqParams.Set("partNumber", &partNumberStr);
    }
    for k in supportedHeadGetReqParams.keys() {
        let v = r.Form.Get(k);
        if v != "" {
            reqParams.Set(k, &v);
        }
    }

    let extraHeaders = http::Header::default();
    let u = clnt.PresignHeader(&r.Context(), http::MethodGet, bucket, object, duration, &reqParams, &extraHeaders)?;

    let ckSum = sha256::Sum256((cred.AccessKey.clone() + &u.RawQuery).as_bytes());

    let eventData = levent::Event {
        GetObjectContext: Some(levent::GetObjectContext {
            InputS3URL: u.String(),
            OutputRoute: crate::domain::kernel::ids::short_uuid(),
            OutputToken: hex::encode(&ckSum[..]),
            ..Default::default()
        }),
        UserRequest: levent::UserRequest {
            URL: r.URL.String(),
            Headers: r.Header.0.clone(),
            ..Default::default()
        },
        UserIdentity: levent::Identity {
            Type: "IAMUser".to_string(),
            PrincipalID: cred.ParentUser.clone(),
            AccessKeyID: cred.AccessKey.clone(),
            ..Default::default()
        },
        ..Default::default()
    };
    Ok(eventData)
}

pub fn fwdHeadersToS3(h: &http::Header, w: &mut dyn xhttp::ResponseWriter) {
    const trim: &str = "x-amz-fwd-header-";
    for (k, v) in h.iter() {
        if stringsHasPrefixFold(k, trim) {
            w.Header().insert(k[trim.len()..].to_string(), v.clone());
        }
    }
}

pub fn fwdStatusToAPIError(statusCode: i32, respHeader: &http::Header) -> Option<APIError> {
    if statusCode < http::StatusBadRequest {
        return None;
    }
    let desc = respHeader.Get(xhttp::AmzFwdErrorMessage);
    if desc.trim() == "" {
        let apiErr = errorCodes.ToAPIErr(ErrInvalidRequest);
        return Some(apiErr);
    }
    let code = respHeader.Get(xhttp::AmzFwdErrorCode);
    if code.trim() == "" {
        let mut apiErr = errorCodes.ToAPIErr(ErrInvalidRequest);
        apiErr.Description = desc;
        return Some(apiErr);
    }
    Some(APIError {
        HTTPStatusCode: statusCode,
        Description: desc,
        Code: code,
        ..Default::default()
    })
}

impl objectAPIHandlers {
    // GetObjectLambdaHandler - GET Object with transformed data via lambda functions
    // ----------
    // This implementation of the GET operation applies lambda functions and returns the
    // response generated via the lambda functions. To use this API, you must have READ access
    // to the object.
    pub async fn GetObjectLambdaHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetObjectLambda");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();
        let object = match unescapePath(vars.get("object").map(|s| s.as_str()).unwrap_or("")) {
            Ok(o) => o,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, &err), &r.URL);
                return;
            }
        };

        // Check for auth type to return S3 compatible error.
        let (cred, _, s3Error) = checkRequestAuthTypeCredentialWith(&self.auth(), &ctx, r, policy::GetObjectAction).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        let target = match self.app.notify.lambda_target_list.Lookup(&r.Form.Get("lambdaArn")) {
            Ok(t) => t,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, &err), &r.URL);
                return;
            }
        };

        let eventData = match getLambdaEventData(self.app, &bucket, &object, cred, r) {
            Ok(e) => e,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, &err), &r.URL);
                return;
            }
        };

        let resp = match target.Send(eventData.clone()).await {
            Ok(rsp) => rsp,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, &err), &r.URL);
                return;
            }
        };
        // The lambda target answers with a reqwest::Response; expose it Go-style (header map, status code).
        let mut respHeader = http::Header::default();
        for (k, v) in resp.headers().iter() {
            respHeader.Add(k.as_str(), v.to_str().unwrap_or(""));
        }
        let respStatusCode = resp.status().as_u16() as i32;

        if eventData.GetObjectContext.as_ref().unwrap().OutputRoute != respHeader.Get(xhttp::AmzRequestRoute) {
            let mut tokenErr = errorCodes.ToAPIErr(ErrInvalidRequest);
            tokenErr.Description = "The request route included in the request is invalid".to_string();
            writeErrorResponse(&ctx, w, tokenErr, &r.URL);
            return;
        }

        let tokenMatches = respHeader.Get(xhttp::AmzRequestToken).as_bytes().ct_eq(eventData.GetObjectContext.as_ref().unwrap().OutputToken.as_bytes());
        if !bool::from(tokenMatches) {
            let mut tokenErr = errorCodes.ToAPIErr(ErrInvalidToken);
            tokenErr.Description = "The request token included in the request is invalid".to_string();
            writeErrorResponse(&ctx, w, tokenErr, &r.URL);
            return;
        }

        let mut statusCode = respStatusCode;
        let status = respHeader.Get(xhttp::AmzFwdStatus);
        if status != "" {
            match status.parse::<i32>() {
                Ok(sc) => statusCode = sc,
                Err(err) => {
                    writeErrorResponse(&ctx, w, APIError {
                        Code: "LambdaFunctionStatusError".to_string(),
                        HTTPStatusCode: http::StatusBadRequest,
                        Description: err.to_string(),
                        ..Default::default()
                    }, &r.URL);
                    return;
                }
            }
        }

        // Set all the relevant lambda forward headers if found.
        fwdHeadersToS3(&respHeader, w);

        if let Some(apiErr) = fwdStatusToAPIError(statusCode, &respHeader) {
            writeErrorResponse(&ctx, w, apiErr, &r.URL);
            return;
        }

        if !self.app.cfg.api_config.shouldGzipObjects() {
            w.Header().Set(gzhttp::HeaderNoCompression, "true");
        }

        w.WriteHeader(statusCode);
        if let Ok(body) = resp.bytes().await {
            let _ = w.Write(&body);
        }
    }
}

use subtle::ConstantTimeEq;
