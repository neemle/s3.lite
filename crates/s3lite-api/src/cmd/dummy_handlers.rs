//! PORT OF go-src/cmd/dummy-handlers.go (167 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::pkg::policy;

// Data types used for returning dummy tagging XML.
// These variables shouldn't be used elsewhere.
// They are only defined to be used in this file alone.

impl objectAPIHandlers {
    // GetBucketWebsite  - GET bucket website, a dummy api
    pub async fn GetBucketWebsiteHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketWebsite");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow GetBucketWebsite if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Validate if bucket exists, before proceeding further...
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrNoSuchWebsiteConfiguration), &r.URL);
    }

    // GetBucketAccelerate  - GET bucket accelerate, a dummy api
    pub async fn GetBucketAccelerateHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketAccelerate");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow GetBucketAccelerate if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Validate if bucket exists, before proceeding further...
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        const accelerateDefaultConfig: &str = r#"<?xml version="1.0" encoding="UTF-8"?><AccelerateConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"/>"#;
        writeSuccessResponseXML(w, accelerateDefaultConfig.as_bytes());
    }

    // GetBucketRequestPaymentHandler - GET bucket requestPayment, a dummy api
    pub async fn GetBucketRequestPaymentHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketRequestPayment");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow GetBucketRequestPaymentHandler if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Validate if bucket exists, before proceeding further...
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        const requestPaymentDefaultConfig: &str = r#"<?xml version="1.0" encoding="UTF-8"?><RequestPaymentConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Payer>BucketOwner</Payer></RequestPaymentConfiguration>"#;

        writeSuccessResponseXML(w, requestPaymentDefaultConfig.as_bytes());
    }

    // GetBucketLoggingHandler - GET bucket logging, a dummy api
    pub async fn GetBucketLoggingHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketLogging");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow GetBucketLoggingHandler if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Validate if bucket exists, before proceeding further...
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        const loggingDefaultConfig: &str = r#"<?xml version="1.0" encoding="UTF-8"?><BucketLoggingStatus xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><!--<LoggingEnabled><TargetBucket>myLogsBucket</TargetBucket><TargetPrefix>add/this/prefix/to/my/log/files/access_log-</TargetPrefix></LoggingEnabled>--></BucketLoggingStatus>"#;
        writeSuccessResponseXML(w, loggingDefaultConfig.as_bytes());
    }

    // DeleteBucketWebsiteHandler - DELETE bucket website, a dummy api
    pub async fn DeleteBucketWebsiteHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        writeSuccessResponseHeadersOnly(w);
    }
}
