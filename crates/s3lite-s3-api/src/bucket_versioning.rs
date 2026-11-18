//! GetBucketVersioning / PutBucketVersioning: the versioning state of a bucket, kept in its metadata and replicated to the
//! other sites. Suspending versioning is refused where object locking, replication or site replication depend on it.
use crate::convert::non_empty;
use crate::ctx::Cx;
use crate::errors::{from_api, from_code};
use crate::reply::XmlDocument;
use base64::Engine as _;
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{BucketConfigChange, BucketMetadataUpdate, BUCKET_VERSIONING_CONFIG, get_replication_config, repl_log_if};
use s3lite_services::internal::bucket::versioning::{ExcludedPrefix, Versioning};
use s3lite_services::admin_types::{SRBucketMeta, SR_BUCKET_META_TYPE_VERSION_CONFIG};
use s3lite_types::reloc::api_errors::{APIError, ERR_MALFORMED_XML};
use s3s::dto::{
    BucketVersioningStatus, ExcludedPrefix as ExcludedPrefixDto, GetBucketVersioningInput, GetBucketVersioningOutput, PutBucketVersioningInput,
    PutBucketVersioningOutput, VersioningConfiguration,
};
use s3s::{S3Error, S3Request, S3Response, S3Result};

pub(crate) async fn get_bucket_versioning(
    request: S3Request<GetBucketVersioningInput>,
) -> S3Result<S3Response<GetBucketVersioningOutput>> {
    let bucket = &request.input.bucket;
    let context = Cx::of("GetBucketVersioning", &request, bucket, "")?;
    context.objects.get_bucket_info(&context.ctx, bucket, BucketOptions::default()).await.map_err(|error| context.fail(&error))?;
    let config = context.state.buckets.bucket_versioning_sys.get_value(bucket).await.map_err(|error| context.fail(&error))?;
    let status = non_empty(&config.status).map(BucketVersioningStatus::from);
    let mut response = S3Response::new(GetBucketVersioningOutput { status, ..Default::default() });
    if config.prefixes_excluded() {
        // The output type of s3s has no field for the prefixes the server keeps out of versioning; its input type has.
        let document = VersioningConfiguration {
            status: non_empty(&config.status).map(BucketVersioningStatus::from),
            exclude_folders: config.exclude_folders.then_some(true),
            excluded_prefixes: excluded_prefixes_dto(&config.excluded_prefixes),
            ..Default::default()
        };
        response.extensions.insert(XmlDocument(versioning_document(&document).map_err(|error| context.fail(&error))?));
    }
    Ok(response)
}

pub(crate) async fn put_bucket_versioning(
    request: S3Request<PutBucketVersioningInput>,
) -> S3Result<S3Response<PutBucketVersioningOutput>> {
    let bucket = &request.input.bucket;
    let context = Cx::of("PutBucketVersioning", &request, bucket, "")?;
    let wanted = parse(&request.input.versioning_configuration)?;
    guard(&context, bucket, &wanted).await?;
    store(&context, bucket, &wanted).await?;
    Ok(S3Response::new(PutBucketVersioningOutput::default()))
}

/// The configuration of the request: `Enabled` or `Suspended` with the prefixes and folders it excludes from versioning (the
/// MFA delete switch is not supported).
fn parse(dto: &VersioningConfiguration) -> S3Result<Versioning> {
    let status = dto.status.as_ref().map(|status| status.as_str().to_string()).unwrap_or_default();
    let excluded_prefixes = dto
        .excluded_prefixes
        .iter()
        .flatten()
        .map(|excluded| ExcludedPrefix { prefix: excluded.prefix.clone().unwrap_or_default() })
        .collect();
    let wanted = Versioning {
        status: status,
        excluded_prefixes: excluded_prefixes,
        exclude_folders: dto.exclude_folders.unwrap_or_default(),
        ..Default::default()
    };
    wanted.ensure_valid().map_err(|_| from_code(ERR_MALFORMED_XML))?;
    Ok(wanted)
}

/// The excluded prefixes of a stored configuration as the DTO list (absent when there are none).
fn excluded_prefixes_dto(prefixes: &[ExcludedPrefix]) -> Option<Vec<ExcludedPrefixDto>> {
    (!prefixes.is_empty()).then(|| prefixes.iter().map(|excluded| ExcludedPrefixDto { prefix: Some(excluded.prefix.clone()) }).collect())
}

/// The document of the configuration as s3s writes the output of GetBucketVersioning (declaration, namespace).
fn versioning_document(configuration: &VersioningConfiguration) -> anyhow::Result<Vec<u8>> {
    let mut document = Vec::new();
    let mut serializer = s3s::xml::Serializer::new(&mut document);
    serializer.decl()?;
    serializer.content_with_ns("VersioningConfiguration", "http://s3.amazonaws.com/doc/2006-03-01/", configuration)?;
    Ok(document)
}

fn invalid_state(description: &str) -> S3Error {
    from_api(APIError {
        code: "InvalidBucketState".to_string(),
        description: description.to_string(),
        http_status_code: 400,
        ..Default::default()
    })
}

/// Versioning cannot be suspended while site replication, an object lock configuration or a replication configuration
/// of the bucket depend on it.
async fn guard(context: &Cx, bucket: &str, wanted: &Versioning) -> S3Result<()> {
    if context.state.repl.site_replication_sys.is_enabled() && !wanted.enabled() {
        return Err(invalid_state("Cluster replication is enabled on this site, versioning cannot be suspended on bucket."));
    }
    let lock = context.state.buckets.bucket_object_lock_sys.get_value(bucket).await.unwrap_or_default();
    if lock.lock_enabled && wanted.suspended() {
        return Err(invalid_state("An Object Lock configuration is present on this bucket, versioning cannot be suspended."));
    }
    let replicated = matches!(get_replication_config(&context.state.buckets, &context.ctx, bucket).await, Ok(Some(_)));
    if replicated && wanted.suspended() {
        return Err(invalid_state("A replication configuration is present on this bucket, bucket wide versioning cannot be suspended."));
    }
    Ok(())
}

/// The new state goes into the bucket metadata and (as base64 XML) to the other sites.
async fn store(context: &Cx, bucket: &str, wanted: &Versioning) -> S3Result<()> {
    let updated = save_in_bucket_metadata(context, bucket, wanted).await?;
    let metadata = site_replication_meta(bucket, &updated);
    repl_log_if(&context.ctx, context.state.repl.site_replication_sys.bucket_meta_hook(metadata).await, &[]);
    Ok(())
}

/// Writes the configuration into the metadata of the bucket and returns the parsed result.
async fn save_in_bucket_metadata(context: &Cx, bucket: &str, wanted: &Versioning) -> S3Result<BucketMetadataUpdate> {
    let data = s3lite_xmlio::marshal(wanted).map_err(|error| context.fail(&error))?;
    let buckets = &context.state.buckets.bucket_metadata_sys;
    let (updated, failure) = buckets.update_and_parse_metadata(&context.ctx, BucketConfigChange::new(bucket, BUCKET_VERSIONING_CONFIG, data).unparsed()).await;
    match failure {
        Some(failure) => Err(context.fail(&failure)),
        None => Ok(updated),
    }
}

/// The site replication message that carries the stored versioning configuration of the bucket to the other sites.
fn site_replication_meta(bucket: &str, updated: &BucketMetadataUpdate) -> SRBucketMeta {
    SRBucketMeta {
        type_: SR_BUCKET_META_TYPE_VERSION_CONFIG.to_string(),
        bucket: bucket.to_string(),
        versioning: Some(base64::engine::general_purpose::STANDARD.encode(&updated.meta.versioning_config_xml)),
        updated_at: updated.updated_at,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A configuration with two excluded prefixes and the folder exclusion, as a client sends it.
    fn configuration_with_exclusions() -> VersioningConfiguration {
        VersioningConfiguration {
            status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
            excluded_prefixes: Some(vec![
                ExcludedPrefixDto { prefix: Some("tmp/".into()) },
                ExcludedPrefixDto { prefix: Some("cache/".into()) },
            ]),
            exclude_folders: Some(true),
            ..Default::default()
        }
    }

    #[test]
    fn excluded_prefixes_and_folders_are_parsed_from_the_dto() {
        let parsed = parse(&configuration_with_exclusions()).unwrap();
        assert_eq!(parsed.status, "Enabled");
        assert!(parsed.exclude_folders);
        assert_eq!(
            parsed.excluded_prefixes.iter().map(|excluded| excluded.prefix.as_str()).collect::<Vec<_>>(),
            ["tmp/", "cache/"]
        );
        assert!(!parsed.prefix_enabled("tmp/a"), "an excluded prefix is not versioned");
    }

    #[test]
    fn excluded_prefixes_go_back_into_the_dto() {
        let dto = configuration_with_exclusions();
        let parsed = parse(&dto).unwrap();
        assert_eq!(excluded_prefixes_dto(&parsed.excluded_prefixes), dto.excluded_prefixes);
        assert_eq!(excluded_prefixes_dto(&[]), None);
    }

    #[test]
    fn the_document_carries_declaration_status_folders_and_prefixes() {
        let document = String::from_utf8(versioning_document(&configuration_with_exclusions()).unwrap()).unwrap();
        assert!(document.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), "{document}");
        assert!(document.contains("<ExcludeFolders>true</ExcludeFolders>"), "{document}");
        assert!(document.contains("<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>"), "{document}");
        assert!(document.contains("<Status>Enabled</Status>"), "{document}");
    }

    #[test]
    fn more_than_ten_excluded_prefixes_are_malformed() {
        let dto = VersioningConfiguration {
            status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
            excluded_prefixes: Some((0..11).map(|n| ExcludedPrefixDto { prefix: Some(format!("p{n}/")) }).collect()),
            ..Default::default()
        };
        assert!(parse(&dto).is_err());
    }
}
