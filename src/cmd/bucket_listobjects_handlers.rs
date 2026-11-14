//! PORT OF go-src/cmd/bucket-listobjects-handlers.go (333 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::vendor::context;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::vendor::strconv;
use crate::vendor::strings;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::vendor::mux;
use crate::pkg::policy;

// Validate all the ListObjects query arguments, returns an APIErrorCode
// if one of the args do not meet the required conditions.
// Special conditions required by s3.lite server are as below
//   - delimiter if set should be equal to '/', otherwise the request is rejected.
//   - marker if set should have a common prefix with 'prefix' param, otherwise
//     the request is rejected.
pub fn validateListObjectsArgs(prefix: &str, marker: &str, delimiter: &str, encodingType: &str, maxKeys: i32) -> APIErrorCode {
    // Max keys cannot be negative.
    if maxKeys < 0 {
        return ErrInvalidMaxKeys;
    }

    if encodingType != "" {
        // AWS S3 spec only supports 'url' encoding type
        if !strings::EqualFold(encodingType, "url") {
            return ErrInvalidEncodingMethod;
        }
    }

    if !IsValidObjectPrefix(prefix) {
        return ErrInvalidObjectName;
    }

    if marker != "" && !HasPrefix(marker, prefix) {
        return ErrNotImplemented;
    }

    return ErrNone;
}

impl objectAPIHandlers {
    pub async fn ListObjectVersionsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        self.listObjectVersionsHandler(w, r, false).await;
    }

    pub async fn ListObjectVersionsMHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        self.listObjectVersionsHandler(w, r, true).await;
    }

    // ListObjectVersionsHandler - GET Bucket Object versions
    // You can use the versions subresource to list metadata about all
    // of the versions of objects in a bucket.
    pub async fn listObjectVersionsHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, metadata: bool) {
        let ctx = newContext(r, w, "ListObjectVersions");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let s3Error = checkRequestAuthType(&ctx, r, policy::ListBucketVersionsAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }
        let mut checkObjMeta: Option<Box<metaCheckFn>> = None;
        if metadata {
            // shared by every per-object check (the future owns its Arc, it cannot borrow the closure)
            let shared = Arc::new((ctx.clone(), bucket.clone(), r.clone()));
            checkObjMeta = Some(mkMetaCheckFn(move |obj: &ObjectInfo, action: policy::Action| {
                let shared = shared.clone();
                Box::pin(async move {
                    let (ctx, bucket, r_ref) = (&shared.0, &shared.1, &shared.2);
                    let mut vid = obj.VersionID.clone();
                    if vid == "" {
                        vid = nullVersionID.to_string();
                    }
                    withScopedReqObject(ctx, bucket, &obj.Name, &vid, || async {
                        authorizeVersionedRequestWithExistingTags(ctx, r_ref, action, &vid, &obj.UserTags).await
                    }).await
                })
            }));
        }
        let urlValues = r.Form.clone();

        // Extract all the listBucketVersions query params to their native values.
        let (prefix, marker, delimiter, maxkeys, encodingType, versionIDMarker, errCode) = getListBucketObjectVersionsArgs(&urlValues);
        if errCode != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(errCode), &r.URL);
            return;
        }

        // Validate the query params before beginning to serve the request.
        let s3Error = validateListObjectsArgs(&prefix, &marker, &delimiter, &encodingType, maxkeys as i32);
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // listObjectVersions := objectAPI.ListObjectVersions

        // Initiate a list object versions operation based on the input params.
        // On success would return back ListObjectsInfo object to be
        // marshaled into S3 compatible XML header.
        let mut listObjectVersionsInfo = match objectAPI.ListObjectVersions(&ctx, ListVersionsArgs { bucket: &bucket, prefix: &prefix, marker: &marker, versionMarker: &versionIDMarker, delimiter: &delimiter, maxKeys: maxkeys as i32 }).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if let Err(err) = DecryptETags(&ctx, GlobalKMS.as_ref().as_deref(), &mut listObjectVersionsInfo.Objects).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }
        let response = generateListVersionsResponse(&ctx, &bucket, &prefix, &marker, &versionIDMarker, &delimiter, &encodingType, maxkeys, listObjectVersionsInfo, checkObjMeta.as_deref()).await;

        // Write success response.
        writeSuccessResponseXML(w, encodeResponseList(&response));
    }

    // ListObjectsV2MHandler - GET Bucket (List Objects) Version 2 with metadata.
    // --------------------------
    // This implementation of the GET operation returns some or all (up to 1000)
    // of the objects in a bucket. You can use the request parameters as selection
    // criteria to return a subset of the objects in a bucket.
    //
    // NOTE: It is recommended that this API to be used for application development.
    // s3.lite continues to support ListObjectsV1 and V2 for supporting legacy tools.
    pub async fn ListObjectsV2MHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "ListObjectsV2M");
        self.listObjectsV2Handler(ctx, w, r, true).await;
    }

    // ListObjectsV2Handler - GET Bucket (List Objects) Version 2.
    // --------------------------
    // This implementation of the GET operation returns some or all (up to 1000)
    // of the objects in a bucket. You can use the request parameters as selection
    // criteria to return a subset of the objects in a bucket.
    //
    // NOTE: It is recommended that this API to be used for application development.
    // s3.lite continues to support ListObjectsV1 for supporting legacy tools.
    pub async fn ListObjectsV2Handler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "ListObjectsV2");
        self.listObjectsV2Handler(ctx, w, r, false).await;
    }

    // listObjectsV2Handler performs listing either with or without extra metadata.
    pub async fn listObjectsV2Handler(&self, ctx: context::Context, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, metadata: bool) {
        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let s3Error = checkRequestAuthType(&ctx, r, policy::ListBucketAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        let mut checkObjMeta: Option<Box<metaCheckFn>> = None;
        if metadata {
            let shared = Arc::new((ctx.clone(), bucket.clone(), r.clone()));
            checkObjMeta = Some(mkMetaCheckFn(move |obj: &ObjectInfo, action: policy::Action| {
                let shared = shared.clone();
                Box::pin(async move {
                    let (ctx, bucket, r_ref) = (&shared.0, &shared.1, &shared.2);
                    withScopedReqObject(ctx, bucket, &obj.Name, "", || async {
                        authorizeVersionedRequestWithExistingTags(ctx, r_ref, action, "", &obj.UserTags).await
                    }).await
                })
            }));
        }
        let urlValues = r.Form.clone();

        // Extract all the listObjectsV2 query params to their native values.
        let (prefix, token, startAfter, delimiter, fetchOwner, maxKeys, encodingType, errCode) = getListObjectsV2Args(&urlValues);
        if errCode != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(errCode), &r.URL);
            return;
        }

        // Validate the query params before beginning to serve the request.
        let s3Error = validateListObjectsArgs(&prefix, &token, &delimiter, &encodingType, maxKeys as i32);
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        let listObjectsV2Info: Result<ListObjectsV2Info>;

        if r.Header.Get(xMinIOExtract) == "true" && strings::Contains(&prefix, archivePattern) {
            // Initiate a list objects operation inside a zip file based in the input params
            listObjectsV2Info = listObjectsV2InArchive(&ctx, objectAPI.clone(), &bucket, &prefix, &token, &delimiter, maxKeys as i32, &startAfter, r).await;
        } else {
            // Initiate a list objects operation based on the input params.
            // On success would return back ListObjectsInfo object to be
            // marshaled into S3 compatible XML header.
            listObjectsV2Info = objectAPI.ListObjectsV2(&ctx, ListObjectsV2Args { bucket: &bucket, prefix: &prefix, continuationToken: &token, delimiter: &delimiter, maxKeys: maxKeys as i32, fetchOwner, startAfter: &startAfter }).await;
        }
        let mut listObjectsV2Info = match listObjectsV2Info {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if let Err(err) = DecryptETags(&ctx, GlobalKMS.as_ref().as_deref(), &mut listObjectsV2Info.Objects).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let response = generateListObjectsV2Response(&ctx, &bucket, &prefix, &token, &listObjectsV2Info.NextContinuationToken, &startAfter,
            &delimiter, &encodingType, fetchOwner, listObjectsV2Info.IsTruncated,
            maxKeys, &listObjectsV2Info.Objects, &listObjectsV2Info.Prefixes, checkObjMeta.as_deref()).await;

        // Write success response.
        writeSuccessResponseXML(w, encodeResponseList(&response));
    }

    // ListObjectsV1Handler - GET Bucket (List Objects) Version 1.
    // --------------------------
    // This implementation of the GET operation returns some or all (up to 1000)
    // of the objects in a bucket. You can use the request parameters as selection
    // criteria to return a subset of the objects in a bucket.
    pub async fn ListObjectsV1Handler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "ListObjectsV1");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, |r| mustGetClaimsFromToken(r), &[]);

        let vars = mux::Vars(r);
        let bucket = vars.get("bucket").cloned().unwrap_or_default();

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let s3Error = checkRequestAuthType(&ctx, r, policy::ListBucketAction, &bucket, "").await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Extract all the listObjectsV1 query params to their native values.
        let (prefix, marker, delimiter, maxKeys, encodingType, s3Error) = getListObjectsV1Args(&r.Form);
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // Validate all the query params before beginning to serve the request.
        let s3Error = validateListObjectsArgs(&prefix, &marker, &delimiter, &encodingType, maxKeys as i32);
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        // listObjects := objectAPI.ListObjects

        // Initiate a list objects operation based on the input params.
        // On success would return back ListObjectsInfo object to be
        // marshaled into S3 compatible XML header.
        let mut listObjectsInfo = match objectAPI.ListObjects(&ctx, ListObjectsArgs { bucket: &bucket, prefix: &prefix, marker: &marker, delimiter: &delimiter, maxKeys: maxKeys as i32 }).await {
            Ok(v) => v,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if let Err(err) = DecryptETags(&ctx, GlobalKMS.as_ref().as_deref(), &mut listObjectsInfo.Objects).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let response = generateListObjectsV1Response(&ctx, &bucket, &prefix, &marker, &delimiter, &encodingType, maxKeys, listObjectsInfo);

        // Write success response.
        writeSuccessResponseXML(w, encodeResponseList(&response));
    }
}

pub fn parseRequestToken(token: &str) -> (String, i32) {
    if token == "" {
        return (token.to_string(), -1);
    }
    let i = strings::Index(token, &getKeySeparator());
    if i < 0 {
        return (token.to_string(), -1);
    }
    let nodeIndex = match strconv::Atoi(&token[(i as usize + 1)..]) {
        Ok(n) => n,
        Err(_) => return (token.to_string(), -1),
    };
    let subToken = token[..(i as usize)].to_string();
    return (subToken, nodeIndex as i32);
}

pub async fn proxyRequestByToken(ctx: &context::Context, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, token: &str, returnErr: bool) -> (String, bool, bool) {
    let mut proxied = false;
    let mut success = false;
    let (subToken, nodeIndex) = parseRequestToken(token);
    if nodeIndex >= 0 {
        (proxied, success) = proxyRequestByNodeIndex(ctx, w, r, nodeIndex, returnErr).await;
    }
    return (subToken, proxied, success);
}

pub async fn proxyRequestByNodeIndex(ctx: &context::Context, w: &mut dyn xhttp::ResponseWriter, r: &mut Request, index: i32, returnErr: bool) -> (bool, bool) {
    let proxied = false;
    let success = false;
    if globalProxyEndpoints.read().len() == 0 {
        return (proxied, success);
    }
    if index < 0 || index as usize >= globalProxyEndpoints.read().len() {
        return (proxied, success);
    }
    let ep = globalProxyEndpoints.read()[index as usize].clone();
    if ep.IsLocal {
        return (proxied, success);
    }
    return (true, proxyRequest(ctx, w, r, ep, returnErr).await);
}
