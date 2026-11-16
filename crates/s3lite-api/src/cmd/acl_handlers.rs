//! PORT OF go-src/cmd/acl-handlers.go (280 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use s3lite_xmlio as xml; // encoding/xml
use crate::pkg::policy;

// Data types used for returning dummy access control
// policy XML, these variables shouldn't be used elsewhere
// they are only defined to be used in this file alone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct grantee {
    #[serde(rename = "@xmlns:xsi", default)]
    pub XMLNS: String,
    #[serde(rename = "@xsi:type", default)]
    pub XMLXSI: String,
    #[serde(rename = "Type", default)]
    pub Type: String,
    #[serde(rename = "ID", default, skip_serializing_if = "String::is_empty")]
    pub ID: String,
    #[serde(rename = "DisplayName", default, skip_serializing_if = "String::is_empty")]
    pub DisplayName: String,
    #[serde(rename = "URI", default, skip_serializing_if = "String::is_empty")]
    pub URI: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct grant {
    #[serde(rename = "Grantee", default)]
    pub Grantee: grantee,
    #[serde(rename = "Permission", default)]
    pub Permission: String,
}

// anonymous struct { Grants []grant `xml:"Grant"` }
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct accessControlPolicy_AccessControlList {
    #[serde(rename = "Grant", default)]
    pub Grants: Vec<grant>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "AccessControlPolicy")]
pub struct accessControlPolicy {
    #[serde(skip)]
    pub XMLName: xml::Name, // `xml:"AccessControlPolicy"`
    #[serde(rename = "Owner", default)]
    pub Owner: Owner,
    #[serde(rename = "AccessControlList", default)]
    pub AccessControlList: accessControlPolicy_AccessControlList,
}

impl objectAPIHandlers {
    // PutBucketACLHandler - PUT Bucket ACL
    // -----------------
    // This operation uses the ACL subresource
    // to set ACL for a bucket, this is a dummy call
    // only responds success if the ACL is private.
    pub async fn PutBucketACLHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketACL");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow putBucketACL if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Before proceeding validate if bucket exists.
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let aclHeader = r.Header.Get(xhttp::AmzACL);
        if aclHeader == "" {
            let mut acl = accessControlPolicy::default();
            if let Err(err) = xmlDecoder(&mut r.Body, &mut acl, r.ContentLength) {
                if let Some(terr) = s3lite_errkit::find::<_, xml::SyntaxError>(&err) {
                    if terr.msg == "EOF" {
                        writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMalformedXML),
                            &r.URL);
                        return;
                    }
                }
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }

            if acl.AccessControlList.Grants.len() == 0 {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
                return;
            }

            if acl.AccessControlList.Grants[0].Permission != "FULL_CONTROL" {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
                return;
            }
        }

        if aclHeader != "" && aclHeader != "private" {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
            return;
        }
    }

    // GetBucketACLHandler - GET Bucket ACL
    // -----------------
    // This operation uses the ACL
    // subresource to return the ACL of a specified bucket.
    pub async fn GetBucketACLHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketACL");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow getBucketACL if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Before proceeding validate if bucket exists.
        let res = objAPI.GetBucketInfo(&ctx, &bucket, BucketOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let mut acl = accessControlPolicy::default();
        acl.AccessControlList.Grants.push(grant {
            Grantee: grantee {
                XMLNS: "http://www.w3.org/2001/XMLSchema-instance".to_string(),
                XMLXSI: "CanonicalUser".to_string(),
                Type: "CanonicalUser".to_string(),
                ..Default::default()
            },
            Permission: "FULL_CONTROL".to_string(),
        });

        match xml::marshal(&acl) {
            Ok(b) => {
                // Go's net/http adds these two for a handler that writes a small body without setting them
                w.Header().Set("Content-Type", "text/plain; charset=utf-8");
                w.Header().Set("Content-Length", &b.len().to_string());
                let _ = w.Write(&b);
            }
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }
    }

    // PutObjectACLHandler - PUT Object ACL
    // -----------------
    // This operation uses the ACL subresource
    // to set ACL for a bucket, this is a dummy call
    // only responds success if the ACL is private.
    pub async fn PutObjectACLHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutObjectACL");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();
        let object = match unescapePath(vars.get("object").map(|s| s.as_str()).unwrap_or("")) {
            Ok(o) => o,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow putObjectACL if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Before proceeding validate if object exists.
        let res = objAPI.GetObjectInfo(&ctx, &bucket, &object, ObjectOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let aclHeader = r.Header.Get(xhttp::AmzACL);
        if aclHeader == "" {
            let mut acl = accessControlPolicy::default();
            if let Err(err) = xmlDecoder(&mut r.Body, &mut acl, r.ContentLength) {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }

            if acl.AccessControlList.Grants.len() == 0 {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
                return;
            }

            if acl.AccessControlList.Grants[0].Permission != "FULL_CONTROL" {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
                return;
            }
        }

        if aclHeader != "" && aclHeader != "private" {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, anyhow::Error::new(NotImplemented::default())), &r.URL);
            return;
        }
    }

    // GetObjectACLHandler - GET Object ACL
    // -----------------
    // This operation uses the ACL
    // subresource to return the ACL of a specified object.
    pub async fn GetObjectACLHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetObjectACL");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();
        let object = match unescapePath(vars.get("object").map(|s| s.as_str()).unwrap_or("")) {
            Ok(o) => o,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        // Allow getObjectACL if policy action is set, since this is a dummy call
        // we are simply re-purposing the bucketPolicyAction.
        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketPolicyAction, ObjRef { bucket: &bucket, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Before proceeding validate if object exists.
        let res = objAPI.GetObjectInfo(&ctx, &bucket, &object, ObjectOptions::default()).await;
        if let Err(err) = res {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let mut acl = accessControlPolicy::default();
        acl.AccessControlList.Grants.push(grant {
            Grantee: grantee {
                XMLNS: "http://www.w3.org/2001/XMLSchema-instance".to_string(),
                XMLXSI: "CanonicalUser".to_string(),
                Type: "CanonicalUser".to_string(),
                ..Default::default()
            },
            Permission: "FULL_CONTROL".to_string(),
        });
        match xml::marshal(&acl) {
            Ok(b) => {
                w.Header().Set("Content-Type", "text/plain; charset=utf-8");
                w.Header().Set("Content-Length", &b.len().to_string());
                let _ = w.Write(&b);
            }
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }
    }
}
