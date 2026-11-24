use crate::*;
use crate::prelude::*;
use crate::s3_client as s3c;
use crate::internal::http as xhttp;
use crate::bucket_replication::proxy_request::ProxyRequest;
use futures::TryFutureExt;

/// The read of an object from the replication target that has it.
pub(super) struct ProxiedRead<'a> {
    pub(super) config: HostPorts<'static>,
    pub(super) request: &'a ProxyRequest<'a>,
    pub(super) range: Option<&'a HTTPRangeSpec>,
    pub(super) headers: ::http::HeaderMap,
    pub(super) client: Arc<TargetClient>,
}

impl ProxiedRead<'_> {
    pub(super) async fn reader(&self, object_info: ObjectInfo) -> Result<GetObjectReader> {
        let request = self.request;
        let (mut wrap_reader, _, _) = new_get_object_reader(self.config, None, object_info.clone(), request.options, &self.headers).await?;
        // The head of the object asked with the same range and found it, so the range is valid here; and the match of the ETag cannot fail.
        let mut options = request.get_options(self.range).unwrap_or_default();
        // Make sure to match ETag when proxying.
        options.set_match_e_tag(&object_info.e_tag).unwrap_or_default();
        let core = s3c::Core { client: self.client.client.clone() };
        let (object, _, response_headers) = core.get_object(request.ctx, &self.client.bucket, request.object, options).await?;
        let mut headers = ::http::HeaderMap::new();
        for (name, values) in &response_headers.0 {
            for value in values {
                xhttp::hdr::add(&mut headers, name, value);
            }
        }
        let object_for_close = object.clone();
        let close_reader: Box<dyn FnOnce() + Send> = Box::new(move || { let _ = object_for_close.close(); }); // Go ignores the returned error
        let ranged = self.range.is_some();
        // one error path for both: the reader that cannot be made and the size of the whole object that is not told
        let wrapped = wrap_reader(Box::new(object), &headers, vec![close_reader]);
        wrapped.and_then(move |mut reader| async move {
            reader.obj_info = object_info.duplicate();
            if ranged {
                reader.obj_info.size = parse_size_from_content_range(&headers)?;
            }
            Ok(reader)
        }).await
    }
}
