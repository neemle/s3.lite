//! PORT OF go-src/cmd/listen-notification-handlers.go (221 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use tokio::sync::mpsc;

use crate::internal::event;
use crate::internal::grid;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::internal::pubsub;
use crate::pkg::policy;
use crate::vendor::mux;
use crate::vendor::net_http::Request; // net/http (http.Request); w is `&mut dyn xhttp::ResponseWriter`

// struct{ Records []event.Event }
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct listenRecords {
    #[serde(rename = "Records")]
    pub Records: Vec<event::Event>,
}

impl objectAPIHandlers {
    pub async fn ListenNotificationHandler(&self, w: &mut dyn xhttp::ResponseWriter, r: &mut Request) {
        let ctx = newContext(r, w, "ListenNotification");

        let _audit = logger::auditDefer(&ctx, &mut *w, &mut *r, { let auth = self.auth(); move |r| mustGetClaimsFromTokenWith(&auth, r) }, &[]);

        // Validate if bucket exists.
        let objAPI = self.ObjectAPI();
        if objAPI.is_none() {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrServerNotInitialized), &r.URL);
            return;
        }
        let objAPI = objAPI.unwrap();

        let vars = mux::Vars(r);
        let bucketName = vars.get("bucket").cloned().unwrap_or_default();

        if bucketName == "" {
            let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::ListenNotificationAction, ObjRef { bucket: &bucketName, object: "" }).await;
            if s3Error != ErrNone {
                writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
                return;
            }
        } else {
            let s3Error = checkRequestAuthTypeWith(&self.auth(), &ctx, r, policy::ListenBucketNotificationAction, ObjRef { bucket: &bucketName, object: "" }).await;
            if s3Error != ErrNone {
                writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(s3Error), &r.URL);
                return;
            }
        }

        let mut values = r.Form.clone();

        let mut prefix = String::new();
        let prefixVals: Vec<String> = values.get(peerRESTListenPrefix).cloned().unwrap_or_default();
        if prefixVals.len() > 1 {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrFilterNamePrefix), &r.URL);
            return;
        }

        if prefixVals.len() == 1 {
            if let Err(err) = event::ValidateFilterRuleValue(&prefixVals[0]) {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }

            prefix = prefixVals[0].clone();
        }

        let mut suffix = String::new();
        let suffixVals: Vec<String> = values.get(peerRESTListenSuffix).cloned().unwrap_or_default();
        if suffixVals.len() > 1 {
            writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrFilterNameSuffix), &r.URL);
            return;
        }

        if suffixVals.len() == 1 {
            if let Err(err) = event::ValidateFilterRuleValue(&suffixVals[0]) {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }

            suffix = suffixVals[0].clone();
        }

        let pattern = event::NewPattern(&prefix, &suffix);

        let mut eventNames: Vec<event::Name> = Vec::new();
        let mut mask = pubsub::Mask::default();
        for s in values.get(peerRESTListenEvents).cloned().unwrap_or_default().iter() {
            let eventName = match event::ParseName(s) {
                Ok(eventName) => eventName,
                Err(err) => {
                    writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                    return;
                }
            };
            mask.MergeMaskable(&eventName);
            eventNames.push(eventName);
        }

        if bucketName != "" {
            if let Err(err) = objAPI.GetBucketInfo(&ctx, &bucketName, BucketOptions::default()).await {
                writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
                return;
            }
        }

        let rulesMap = event::NewRulesMap(&eventNames, &pattern, event::TargetID { ID: mustGetUUID(), ..Default::default() });

        setEventStreamHeaders(w);

        // Listen Publisher and peer-listen-client uses nonblocking send and hence does not wait for slow receivers.
        // Use buffered channel to take care of burst sends or slow w.Write()
        let (mergeChTx, mut mergeCh) = mpsc::channel::<Vec<u8>>((self.app.cfg.api_config.getRequestsPoolCapacity() as usize * self.app.rt.endpoints.read().Hostnames().len()).max(1));
        let (localChTx, mut localCh) = mpsc::channel::<event::Event>((self.app.cfg.api_config.getRequestsPoolCapacity() as usize).max(1));

        // Convert local messages to JSON and send to mergeCh
        {
            let ctx = ctx.clone();
            let mergeChTx = mergeChTx.clone();
            tokio::spawn(async move {
                let mut tmpEvt = listenRecords { Records: vec![event::Event::default()] };
                loop {
                    tokio::select! {
                        ev = localCh.recv() => {
                            let ev = match ev {
                                Some(ev) => ev,
                                None => return,
                            };
                            tmpEvt.Records[0] = ev;
                            // enc.Encode appends a newline
                            let mut buf = match serde_json::to_vec(&tmpEvt) {
                                Ok(buf) => buf,
                                Err(err) => {
                                    bugLogIf(&ctx, &anyhow::Error::from(err), &["event: Encode failed"]);
                                    continue;
                                }
                            };
                            buf.push(b'\n');
                            let _ = mergeChTx.send(buf).await;
                        }
                        _ = ctx.cancelled() => {
                            return;
                        }
                    }
                }
            });
        }
        let (peers, _) = newPeerRestClients(&self.app.rt.endpoints.read(), rpcHostOf(self.app));
        let bucketNameF = bucketName.clone();
        let err = self.app.notify.http_listen.Subscribe(mask, localChTx, ctx.to_token().clone(), Some(Arc::new(move |ev: &event::Event| -> bool {
            if ev.S3.Bucket.Name != "" && bucketNameF != "" {
                if ev.S3.Bucket.Name != bucketNameF {
                    return false;
                }
            }
            rulesMap.MatchSimple(ev.EventName, &ev.S3.Object.Key)
        })));
        if let Err(err) = err {
            writeErrorResponse(&ctx, w, toAPIError(&ctx, err), &r.URL);
            return;
        }
        if bucketName != "" {
            values.Set(peerRESTListenBucket, &bucketName);
        }
        for peer in peers.iter() {
            peer.Listen(ctx.clone(), mergeChTx.clone(), values.clone());
        }

        let mut emptyEventTicker: Option<tokio::time::Interval> = None;
        let mut keepAliveTicker: Option<tokio::time::Interval> = None;

        let p = values.Get("ping");
        if p != "" {
            let pingInterval: i64 = match p.parse::<i64>() {
                Ok(v) => v,
                Err(err) => {
                    writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrInvalidQueryParams), &r.URL);
                    return;
                }
            };
            if pingInterval < 1 {
                writeErrorResponse(&ctx, w, errorCodes.ToAPIErr(ErrInvalidQueryParams), &r.URL);
                return;
            }
            let d = Duration::from_secs(pingInterval as u64);
            emptyEventTicker = Some(tokio::time::interval_at(tokio::time::Instant::now() + d, d));
        } else {
            // Deprecated Apr 2023
            let d = Duration::from_millis(500);
            keepAliveTicker = Some(tokio::time::interval_at(tokio::time::Instant::now() + d, d));
        }

        loop {
            tokio::select! {
                ev = mergeCh.recv() => {
                    let ev = match ev {
                        Some(ev) => ev,
                        None => return,
                    };
                    if let Err(_) = w.WriteAsync(&ev).await {
                        return;
                    }
                    if mergeCh.len() == 0 {
                        // Flush if nothing is queued
                        xhttp::Flush(w);
                    }
                    grid::PutByteBuffer(ev);
                }
                _ = async { match emptyEventTicker.as_mut() { Some(t) => { t.tick().await; } None => std::future::pending::<()>().await } } => {
                    // Go encodes struct{ Records []event.Event }{} with a nil slice: `null`, not `[]`
                    let b = b"{\"Records\":null}\n".to_vec();
                    if let Err(_) = w.WriteAsync(&b).await {
                        return;
                    }
                    xhttp::Flush(w);
                }
                _ = async { match keepAliveTicker.as_mut() { Some(t) => { t.tick().await; } None => std::future::pending::<()>().await } } => {
                    if let Err(_) = w.WriteAsync(b" ").await {
                        return;
                    }
                    xhttp::Flush(w);
                }
                _ = ctx.cancelled() => {
                    return;
                }
            }
        }
    }
}
