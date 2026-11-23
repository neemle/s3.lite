use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::bucket_replication::proxy_result::ProxyResult;
use crate::bucket_replication::proxy_request::ProxyRequest;
use crate::bucket_replication::tagging_proxy_target::TaggingProxyTarget;

/// The authorization of the tagging requests that are proxied for one request.
pub(super) struct TaggingProxy<'a, 'b> {
    pub(super) auth: &'a AuthCtx<'b>,
    pub(super) request: &'a ProxyRequest<'a>,
    pub(super) request_head: &'a ReqHead,
    pub(super) action: crate::pkg::policy::Action,
}

impl TaggingProxy<'_, '_> {
    /// authorizeTaggingProxy authorizes one proxied tagging read result (the tags read from a replica, or the
    /// read error) against the requesting principal for the action.
    async fn authorize(&self, existing_tags: &str, read_error: Option<&Error>) -> APIErrorCode {
        let what = (self.action, self.request.options.version_id.as_str());
        if let Some(read_error) = read_error
            && !is_remote_tagging_not_found(Some(read_error))
        {
            return authorize_versioned_request_with_unread_tags(self.auth, self.request.ctx, self.request_head, what, read_error).await;
        }
        authorize_versioned_request_with_existing_tags(self.auth, self.request.ctx, self.request_head, what, existing_tags).await
    }

    /// readTaggingProxyTargets authorizes all present replicas before returning any
    /// tags or allowing any mutation. Missing replicas may simply lag replication;
    /// unreadable replicas must still fail closed.
    pub(super) async fn read_targets(&self) -> (Vec<TaggingProxyTarget>, ProxyResult, APIErrorCode) {
        let mut targets = self.available_targets();
        if targets.is_empty() {
            return self.unavailable().await;
        }
        let read_errors = self.read_tags(&mut targets).await;
        let (first_not_found, read_error) = match self.authorize_read_errors(&read_errors).await {
            Ok(errors) => errors,
            Err(code) => return (Vec::new(), ProxyResult::default(), code),
        };
        let present = match self.authorize_present(targets, &read_errors).await {
            Ok(present) => present,
            Err(code) => return (Vec::new(), ProxyResult::default(), code),
        };
        if read_error.is_some() {
            return (Vec::new(), ProxyResult { err: read_error, ..Default::default() }, ERR_NONE);
        }
        if present.is_empty() {
            // With no object anywhere, authorize the empty tag set once before
            // disclosing its absence. No write RPC can help a missing replica.
            let code = self.authorize("", first_not_found.as_deref()).await;
            return (Vec::new(), ProxyResult { err: first_not_found, ..Default::default() }, code);
        }
        (present, ProxyResult::default(), ERR_NONE)
    }

    fn available_targets(&self) -> Vec<TaggingProxyTarget> {
        let replication = self.auth.repl;
        let bucket = self.request.bucket;
        self.request.targets.targets.iter()
            .filter_map(|target| replication.targets().get_remote_target_client(bucket, &target.arn))
            .filter(|client| !replication.bucket_target_sys.is_offline(&client.endpoint_url()) && !client.disable_proxy)
            .map(|client| TaggingProxyTarget { client, tags: None })
            .collect()
    }

    async fn unavailable(&self) -> (Vec<TaggingProxyTarget>, ProxyResult, APIErrorCode) {
        let error = anyhow::Error::new(RemoteTargetConnectionErr { bucket: self.request.bucket.to_string(), err: Some(anyhow!("no available remote replication target").into()), ..Default::default() });
        let code = self.authorize("", Some(&error)).await;
        (Vec::new(), ProxyResult { err: Some(Arc::new(error)), ..Default::default() }, code)
    }

    /// Reads the tags of every target at once; returns the read error of each.
    async fn read_tags(&self, targets: &mut [TaggingProxyTarget]) -> Vec<Option<Arc<Error>>> {
        let request = self.request;
        // var wg sync.WaitGroup -> join_all
        let results = futures::future::join_all(targets.iter().map(|target| async move {
            let client = &target.client;
            client.get_object_tagging(request.ctx, &client.bucket, request.object, s3c::GetObjectTaggingOptions {
                version_id: request.options.version_id.clone(),
                internal: s3c::AdvancedObjectTaggingOptions { replication_proxy_request: "true".to_string(), ..Default::default() },
                ..Default::default()
            }).await
        })).await;
        results.into_iter().zip(targets.iter_mut()).map(|(result, target)| {
            target.tags = result.as_ref().ok().cloned();
            result.err().map(Arc::new)
        }).collect()
    }

    /// Authorizes the read errors: returns the first not found error and the first other error.
    async fn authorize_read_errors(&self, read_errors: &[Option<Arc<Error>>]) -> std::result::Result<(Option<Arc<Error>>, Option<Arc<Error>>), APIErrorCode> {
        let mut first_not_found: Option<Arc<Error>> = None;
        let mut first_failure: Option<Arc<Error>> = None;
        for error in read_errors.iter().flatten() {
            if is_remote_tagging_not_found(Some(error)) {
                first_not_found.get_or_insert_with(|| error.clone());
                continue;
            }
            let code = self.authorize("", Some(error)).await;
            if code != ERR_NONE {
                return Err(code);
            }
            first_failure.get_or_insert_with(|| error.clone());
        }
        Ok((first_not_found, first_failure))
    }

    /// Authorizes the tags of the targets that could be read.
    async fn authorize_present(&self, targets: Vec<TaggingProxyTarget>, read_errors: &[Option<Arc<Error>>]) -> std::result::Result<Vec<TaggingProxyTarget>, APIErrorCode> {
        let mut present: Vec<TaggingProxyTarget> = Vec::with_capacity(targets.len());
        for (target, read_error) in targets.into_iter().zip(read_errors) {
            if read_error.is_some() {
                continue;
            }
            // a target that was read has its tags (read_tags keeps them next to the error)
            let existing_tags = target.tags.as_ref().map_or_default(s3lite_s3client::tags::Tags::string);
            let code = self.authorize(&existing_tags, None).await;
            if code != ERR_NONE {
                return Err(code);
            }
            present.push(target);
        }
        Ok(present)
    }
}
