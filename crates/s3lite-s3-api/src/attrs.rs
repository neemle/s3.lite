//! GetObjectAttributes, step by step like the old `getObjectAttributesHandler`: the options and the requested attributes
//! are validated, the caller is authorized for the attribute action and the read action with the stored tags, then the
//! requested attributes (checksum, ETag, size, storage class, parts) are reported.
use s3lite_services::cmd::HostPorts;
use crate::convert::{etag, ts};
use crate::ctx::Cx;
use crate::errors::{from_api, from_code};
use crate::precond;
use crate::read::{access_event, trust_replication_of};
use crate::reply::Sink;
use anyhow::Error;
use s3lite_http::internal::http as xhttp;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_services::cmd::{
    authorize_bucket_request_with, authorize_request_with, authorize_request_with_existing_tags_with,
    authorize_request_with_unread_tags, filter_storage_class, get_opts, is_replica_trusted, send_event_to, to_api_error,
    decrypt_object_info, ObjectInfoMetaCrypt,
};
use s3lite_services::internal::crypto::Type;
use s3lite_types::reloc::api_shapes::MAX_PARTS_LIST;
use s3lite_services::internal::{crypto, event};
use s3lite_services::pkg::policy;
use s3lite_services::sio;
use s3lite_types::cmd::{ObjectInfo, ObjectPartInfo};
use s3lite_types::reloc::api_errors::{
    ERR_ACCESS_DENIED, ERR_INVALID_ATTRIBUTE_NAME, ERR_INVALID_MAX_PARTS, ERR_INVALID_PART_NUMBER_MARKER, ERR_NONE, TamperError,
};
use s3s::dto::{
    Checksum, ChecksumType, GetObjectAttributesInput, GetObjectAttributesOutput, GetObjectAttributesParts, ObjectAttributes,
    ObjectPart, StorageClass,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};
use std::collections::{HashMap, HashSet};

const KNOWN: [&str; 5] = [
    ObjectAttributes::CHECKSUM,
    ObjectAttributes::ETAG,
    ObjectAttributes::OBJECT_PARTS,
    ObjectAttributes::OBJECT_SIZE,
    ObjectAttributes::STORAGE_CLASS,
];

pub(crate) async fn get_object_attributes(
    request: S3Request<GetObjectAttributesInput>,
) -> S3Result<S3Response<GetObjectAttributesOutput>> {
    let input = &request.input;
    let context = Cx::of(&request);
    AttributesRead { context, input }.run().await
}

/// One GetObjectAttributes call: the context of the request and the input it reads.
struct AttributesRead<'a> {
    context: Cx,
    input: &'a GetObjectAttributesInput,
}

impl AttributesRead<'_> {
    async fn run(mut self) -> S3Result<S3Response<GetObjectAttributesOutput>> {
        let (mut options, wanted) = self.options().await?;
        let actions = actions_for(&options.version_id);
        self.authenticate(actions[0].clone()).await?;
        options.replication_request = trust_replication_of(&mut self.context, &self.input.bucket, &self.input.key).await;
        let (mut object_info, error) = self.stat(&options).await;
        self.authorize_all(&actions, (&object_info, error.as_ref())).await?;
        if let Some(failure) = error {
            return Err(self.refuse(&failure).await);
        }
        self.check_object(&mut object_info, &options).await?;
        self.describe((object_info, options, wanted)).await
    }

    /// The options of the object layer plus the validated paging and attribute list of the request.
    async fn options(&self) -> S3Result<(ObjectOptions, HashSet<String>)> {
        let (context, input) = (&self.context, self.input);
        let mut options = get_opts(&context.state.buckets, &context.ctx, &context.head, &input.bucket, &input.key).await.map_err(|error| context.fail(&error))?;
        options.max_parts = input.max_parts.unwrap_or(0);
        if options.max_parts < 0 {
            return Err(context.deny(ERR_INVALID_MAX_PARTS));
        }
        if options.max_parts == 0 {
            options.max_parts = MAX_PARTS_LIST as i32;
        }
        options.part_number_marker = input.part_number_marker.unwrap_or(0);
        if options.part_number_marker < 0 {
            return Err(context.deny(ERR_INVALID_PART_NUMBER_MARKER));
        }
        // SDKs send the list as one comma-joined header; s3s keeps one element per header line.
        let wanted: HashSet<String> =
            input.object_attributes.iter().flat_map(|attribute| attribute.as_str().split(',')).map(|attribute| attribute.trim().to_string()).filter(|attribute| !attribute.is_empty()).collect();
        if wanted.is_empty() || wanted.iter().any(|attribute| !KNOWN.contains(&attribute.as_str())) {
            return Err(context.deny(ERR_INVALID_ATTRIBUTE_NAME));
        }
        options.object_attributes = wanted.clone();
        Ok((options, wanted))
    }

    async fn authenticate(&self, action: policy::Action) -> S3Result<()> {
        match authorize_request_with(&self.context.auth(), &self.context.ctx, &self.context.head, action).await {
            ERR_NONE => Ok(()),
            code => Err(self.context.deny(code)),
        }
    }

    async fn stat(&self, options: &ObjectOptions) -> (ObjectInfo, Option<Error>) {
        let (context, input) = (&self.context, self.input);
        match context.objects.get_object_info(&context.ctx, &input.bucket, &input.key, options.clone()).await {
            Ok(object_info) => (object_info, None),
            Err(error) => (s3lite_types::cmd::object_info_of_err(&error).unwrap_or_default(), Some(error)),
        }
    }

    /// Both actions are authorized with the stored tags: authorizing first with empty tags would reject conditional Allows
    /// and miss conditional Denies.
    async fn authorize_all(&self, actions: &[policy::Action; 2], read: (&ObjectInfo, Option<&Error>)) -> S3Result<()> {
        let (context, auth) = (&self.context, self.context.auth());
        for action in actions {
            let code = match read.1 {
                Some(err) => authorize_request_with_unread_tags(&auth, &context.ctx, &context.head, action.clone(), err).await,
                None => authorize_request_with_existing_tags_with(&auth, &context.ctx, &context.head, action.clone(), &read.0.user_tags).await,
            };
            if code != ERR_NONE {
                return Err(context.deny(code));
            }
        }
        Ok(())
    }

    /// A caller without s3:ListBucket gets AccessDenied in place of NoSuchKey; a server error tells nothing about the object
    /// and reaches the caller, who may read the object, as it is.
    async fn refuse(&self, err: &Error) -> S3Error {
        let context = &self.context;
        let api = to_api_error(&context.ctx, err);
        let listing = authorize_bucket_request_with(&context.auth(), &context.ctx, &context.head, policy::LIST_BUCKET_ACTION).await;
        if api.http_status_code < 500 && listing != ERR_NONE {
            return from_code(ERR_ACCESS_DENIED);
        }
        from_api(api)
    }

    /// Decryption of the info, the conditional headers, and the SSE-C key check (only a caller authorized to replicate the
    /// object may read SSE-C attributes without presenting the customer key).
    async fn check_object(&self, object_info: &mut ObjectInfo, options: &ObjectOptions) -> S3Result<()> {
        let (context, input) = (&self.context, self.input);
        if let (_, Some(error)) = decrypt_object_info((HostPorts::of(context.state), &context.ctx), object_info, Some(&context.head)).await {
            return Err(context.fail(&error));
        }
        if let Some(verdict) = precond::verdict(context, object_info, options) {
            return Err(verdict);
        }
        if crypto::SSEC.is_encrypted(&object_info.user_defined) && !is_replica_trusted(&context.ctx) {
            crypto::SSEC.unseal_object_key(&context.head.headers, &object_info.user_defined, &input.bucket, &input.key).map_err(|error| context.fail(&error))?;
        }
        Ok(())
    }

    /// The requested attributes of the object.
    async fn describe(&self, read: (ObjectInfo, ObjectOptions, HashSet<String>)) -> S3Result<S3Response<GetObjectAttributesOutput>> {
        let context = &self.context;
        let (mut object_info, options, wanted) = read;
        let has = |attribute: &str| wanted.contains(attribute);
        let mut out = GetObjectAttributesOutput { last_modified: Some(ts(&object_info.mod_time)), ..Default::default() };
        out.version_id = (options.versioned && !object_info.version_id.is_empty()).then(|| object_info.version_id.clone());
        out.checksum = if has(ObjectAttributes::CHECKSUM) { self.checksum_attr(&object_info).await } else { None };
        out.e_tag = if has(ObjectAttributes::ETAG) { etag(&object_info.e_tag) } else { None };
        out.object_size = has(ObjectAttributes::OBJECT_SIZE).then(|| object_info.get_actual_size().unwrap_or_default());
        out.storage_class = has(ObjectAttributes::STORAGE_CLASS).then(|| StorageClass::from(filter_storage_class(&context.state.life, &context.ctx, &object_info.storage_class)));
        object_info.decrypt_parts_checksums(HostPorts::of(context.state), &context.head.headers).await;
        if has(ObjectAttributes::OBJECT_PARTS) {
            out.object_parts = Some(self.parts_attr(&object_info, &options)?);
        }
        self.notify(&object_info).await;
        Ok(S3Response::new(out))
    }

    /// AWS reports the checksum without the "-<parts>" suffix of multipart objects.
    async fn checksum_attr(&self, object_info: &ObjectInfo) -> Option<Checksum> {
        let context = &self.context;
        let sums = object_info.decrypt_checksums(HostPorts::of(context.state), 0, &context.head.headers).await.0.unwrap_or_default();
        if sums.is_empty() {
            return None;
        }
        let value = |name: &str| sums.get(name).and_then(|value| value.split('-').next()).filter(|value| !value.is_empty()).map(str::to_string);
        Some(Checksum {
            checksum_crc32: value("CRC32"),
            checksum_crc32c: value("CRC32C"),
            checksum_sha1: value("SHA1"),
            checksum_sha256: value("SHA256"),
            checksum_crc64nvme: value("CRC64NVME"),
            checksum_type: sums.get(xhttp::AMZ_CHECKSUM_TYPE).filter(|text| !text.is_empty()).map(|text| ChecksumType::from(text.clone())),
            ..Default::default()
        })
    }

    /// The page of parts after the marker; part numbers may be sparse, so the continuation marker only exists for a
    /// truncated listing.
    fn parts_attr(&self, object_info: &ObjectInfo, options: &ObjectOptions) -> S3Result<GetObjectAttributesParts> {
        let sizes = PartSizes::of(object_info);
        let mut listed = Vec::new();
        let mut truncated = false;
        for part in object_info.parts.iter().filter(|part| part.number as i32 > options.part_number_marker) {
            if listed.len() as i32 == options.max_parts {
                truncated = true;
                break;
            }
            listed.push(part_entry(part, sizes.size_of(&self.context, part)?));
        }
        Ok(GetObjectAttributesParts {
            is_truncated: Some(truncated),
            max_parts: Some(options.max_parts),
            next_part_number_marker: truncated.then(|| listed.last().and_then(|part| part.part_number)).flatten(),
            part_number_marker: Some(options.part_number_marker),
            total_parts_count: Some(object_info.parts.len() as i32),
            parts: (!listed.is_empty()).then_some(listed),
        })
    }

    /// The ObjectAccessed:Attributes event.
    async fn notify(&self, object_info: &ObjectInfo) {
        let mut sink = Sink::default();
        send_event_to(self.context.state, access_event(&self.context, &self.input.bucket, event::OBJECT_ACCESSED_ATTRIBUTES, (object_info, &mut sink.headers)).await);
    }
}

/// The attribute action and the read action, for the version when the request names one.
fn actions_for(version_id: &str) -> [policy::Action; 2] {
    if version_id.is_empty() {
        [policy::GET_OBJECT_ATTRIBUTES_ACTION, policy::GET_OBJECT_ACTION]
    } else {
        [policy::GET_OBJECT_VERSION_ATTRIBUTES_ACTION, policy::GET_OBJECT_VERSION_ACTION]
    }
}

/// How the stored size of a part relates to the bytes the client uploaded.
struct PartSizes {
    compressed: bool,
    encrypted_parts: bool,
}

impl PartSizes {
    /// Only a part of an encrypted multipart object is a stream of its own; a legacy encrypted object without that marker
    /// is one continuous stream that the erasure writer split into fragments, so each fragment keeps its stored size.
    fn of(oi: &ObjectInfo) -> PartSizes {
        let (_, encrypted) = crypto::is_encrypted(&oi.user_defined);
        let encrypted_parts = encrypted && (crypto::is_multi_part(&oi.user_defined) || oi.parts.len() == 1);
        PartSizes { compressed: oi.is_compressed(), encrypted_parts }
    }

    /// The uploaded plaintext byte length of a part (parts are stored compressed and/or encrypted).
    fn size_of(&self, context: &Cx, part: &ObjectPartInfo) -> S3Result<i64> {
        if self.compressed {
            return Ok(if part.actual_size >= 0 { part.actual_size } else { part.size });
        }
        if self.encrypted_parts {
            let tampered = || context.fail(&anyhow::Error::new(TamperError::ObjectTampered));
            return sio::decrypted_size(part.size as u64).map(|size| size as i64).map_err(|_| tampered());
        }
        Ok(part.size)
    }
}

fn part_entry(part: &ObjectPartInfo, size: i64) -> ObjectPart {
    let sum = |name: &str| part.checksums.as_ref().and_then(|checksums: &HashMap<String, String>| checksums.get(name)).filter(|value| !value.is_empty()).cloned();
    ObjectPart {
        checksum_crc32: sum("CRC32"),
        checksum_crc32c: sum("CRC32C"),
        checksum_crc64nvme: sum("CRC64NVME"),
        checksum_sha1: sum("SHA1"),
        checksum_sha256: sum("SHA256"),
        part_number: Some(part.number as i32),
        size: Some(size),
        ..Default::default()
    }
}
