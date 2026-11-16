//! PORT OF go-src/cmd/bucket-notification-handlers.go (163 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_xmlio as xml;
use crate::vendor::io;
use crate::vendor::mux;
use crate::vendor::net_http as http;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`
use crate::internal::http as xhttp;
use crate::internal::event;
use crate::internal::logger;
use crate::pkg::policy;


impl objectAPIHandlers {
    // GetBucketNotificationHandler - This HTTP handler returns event notification configuration
    // as per http://docs.aws.amazon.com/AmazonS3/latest/dev/NotificationHowTo.html.
    // It returns empty configuration if its not set.
    pub async fn GetBucketNotificationHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "GetBucketNotification");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let vars = mux::Vars(r);
        let bucketName = vars.get("bucket").cloned().unwrap_or_default();

        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::GetBucketNotificationAction, ObjRef { bucket: &bucketName, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucketName, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let config = match self.app.buckets.bucket_metadata_sys.GetNotificationConfig(&bucketName).await {
            Ok(c) => c,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };
        // TODO(port): Go holds a *event.Config and mutates it in place; here we mutate a private copy
        let mut config: event::Config = match config {
            Some(c) => (*c).clone(),
            None => event::Config::default(),
        };
        let region = self.app.cfg.site.read().Region();
        config.SetRegion(&region);
        if let Err(err) = config.Validate(&region, &self.app.notify.event_notifier.targetList) {
            let arnErr = s3lite_errkit::find::<_, event::ErrARNNotFound>(&err);
            if let Some(arnErr) = arnErr {
                let mut i = 0;
                while i < config.QueueList.len() {
                    let queue = config.QueueList[i].clone();
                    // Remove ARN not found queues, because we previously allowed
                    // adding unexpected entries into the config.
                    //
                    // With newer config disallowing changing / turning off
                    // notification targets without removing ARN in notification
                    // configuration we won't see this problem anymore.
                    if queue.ARN == arnErr.ARN && i < config.QueueList.len() {
                        config.QueueList.remove(i);
                        // TODO(port): Go's range loop keeps iterating by original index after append; emulate by not advancing
                        i += 1;
                        continue;
                    }
                    // This is a one time activity we shall do this
                    // here and allow stale ARN to be removed. We shall
                    // never reach a stage where we will have stale
                    // notification configs.
                    i += 1;
                }
            } else {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }

        let configData = match xml::marshal(&config) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        writeSuccessResponseXML(w, configData);
    }

    // PutBucketNotificationHandler - This HTTP handler stores given notification configuration as per
    // http://docs.aws.amazon.com/AmazonS3/latest/dev/NotificationHowTo.html.
    pub async fn PutBucketNotificationHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "PutBucketNotification");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        let objectAPI = self.ObjectAPI();
        if objectAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objectAPI = objectAPI.unwrap();

        let vars = mux::Vars(r);
        let bucketName = vars.get("bucket").cloned().unwrap_or_default();

        let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::PutBucketNotificationAction, ObjRef { bucket: &bucketName, object: "" }).await;
        if s3Error != ErrNone {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
            return;
        }

        if let Err(err) = objectAPI.GetBucketInfo(&ctx, &bucketName, BucketOptions::default()).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        // PutBucketNotification always needs a Content-Length.
        if r.ContentLength <= 0 {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrMissingContentLength), &r.URL);
            return;
        }

        let notifier = &self.app.notify.event_notifier;
        let config = match event::ParseConfig(std::io::Read::take(&mut r.Body, r.ContentLength.max(0) as u64), &self.app.cfg.site.read().Region(), &notifier.targetList) {
            Ok(c) => c,
            Err(err) => {
                let mut apiErr = errorCodes.ToAPIErr(ErrMalformedXML);
                if event::IsEventError(&err) {
                    apiErr = toAPIError(&ctx, err);
                }
                writeErrorResponse(&ctx, w, apiErr, &r.URL);
                return;
            }
        };

        let configData = match xml::marshal(&config) {
            Ok(d) => d,
            Err(err) => {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        };

        if let Err(err) = self.app.buckets.bucket_metadata_sys.Update(&ctx, &bucketName, bucketNotificationConfig, configData).await {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }

        let rulesMap = config.ToRulesMap();
        notifier.AddRulesMap(&bucketName, rulesMap);

        writeSuccessResponseHeadersOnly(w);
    }
}
