//! The import of bucket metadata (`PUT /api/v1/bucket-metadata`) from the zip of the export.
use super::super::rest_kit::{AdminCall, AdminResult};
use super::super::*;
use crate::internal::bucket::lifecycle;
use crate::internal::bucket::object::lock as objectlock;
use crate::internal::bucket::versioning;
use crate::internal::event;
use crate::internal::kms;
use crate::kms_go::kes;
use crate::admin_types;
use crate::pkg::policy;
use crate::prelude::*;
use crate::s3_client::pkg::tags;
use base64::Engine as _;
use s3lite_time::Timestamp;
use s3lite_xmlio as xml;
use std::io::Read;
use super::*;

/// The largest zip of bucket metadata that is imported.
const MAX_BUCKET_METADATA_IMPORT_SIZE: usize = 1 << 30;

/// Maximum size of a bucket versioning configuration document of the import.
const MAX_BUCKET_VERSIONING_CONFIG_SIZE: i64 = 1024 * 1024;

impl AdminAPIHandlers {
    // ImportBucketMetadataHandler - imports all bucket metadata from a zipped file and overwrite bucket metadata config
    // There are some caveats regarding the following:
    // 1. object lock config - object lock should have been specified at time of bucket creation. Only default retention settings are imported here.
    // 2. Replication config - is omitted from import as remote target credentials are not available from exported data for security reasons.
    // 3. lifecycle config - if transition rules are present, tier name needs to have been defined.
    pub async fn import_bucket_metadata_handler(&self, mut call: AdminCall) -> AdminResult {
        let (object_api, _) = call.auth(policy::IMPORT_BUCKET_METADATA_ACTION).await?;
        let (buckets_state, notify_state) = (&self.app.buckets, &self.app.notify);
        let data = call.body(MAX_BUCKET_METADATA_IMPORT_SIZE).await?;
        let ctx = call.ctx.clone();
        let mut zr = ZipIn::new(data.to_vec()).map_err(|_| call.fail(ERR_INVALID_REQUEST))?;
        let mut rpt = ImportMetaReport {
            bucket_meta_import_errs: admin_types::BucketMetaImportErrs {
                buckets: HashMap::with_capacity(zr.names().len()),
                ..Default::default()
            },
        };

        let mut bucket_map: HashMap<String, BucketMetadata> = HashMap::with_capacity(zr.names().len());
        let mut imported_fields: HashMap<String, ImportMetadataFields> = HashMap::with_capacity(zr.names().len());
        let mut blocked_buckets: HashMap<String, ()> = HashMap::new();
        let mark_imported = |imported_fields: &mut HashMap<String, ImportMetadataFields>, bucket: &str, config_file: &str| {
            let fields = imported_fields.entry(bucket.to_string()).or_insert_with(ImportMetadataFields::default);
            fields.add(config_file);
        };

        let updated_at = utc_now();

        for file in zr.names() {
            let slc: Vec<&str> = file.split(SLASH_PATH_SEPARATOR).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.set_status(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let bucket = slc[0];
            let (metadata, rerr) = read_bucket_metadata(&ctx, &object_api, bucket).await;
            match rerr {
                None => {
                    bucket_map.insert(bucket.to_string(), metadata);
                }
                Some(err) => {
                    if !s3lite_errkit::has(&err, &ConfigError::NotFound) {
                        rpt.set_status(bucket, "", Some(&err));
                        blocked_buckets.insert(bucket.to_string(), ());
                    }
                }
            }
        }

        // import object lock config if any - order of import matters here.
        for file in zr.names() {
            let slc: Vec<&str> = file.split(SLASH_PATH_SEPARATOR).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.set_status(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, file_name) = (slc[0], slc[1]);
            if blocked_buckets.contains_key(bucket) {
                continue;
            }
            if file_name == OBJECT_LOCK_CONFIG {
                let mut reader = match zr.open(&file) {
                    Ok(r) => r,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                };
                let config = match objectlock::parse_object_lock_config(&mut reader) {
                    Ok(call) => call,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                        continue;
                    }
                };

                let config_data = match xml::marshal(&config) {
                    Ok(d) => d,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                };
                if !bucket_map.contains_key(bucket) {
                    let options = MakeBucketOptions {
                        lock_enabled: config.enabled(),
                        force_create: true, // ignore if it already exists
                        ..Default::default()
                    };
                    if let Err(err) = object_api.make_bucket(&ctx, bucket, options).await {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                    let (v, _) = buckets_state.bucket_metadata_sys.get_value(bucket);
                    bucket_map.insert(bucket.to_string(), v);
                }

                bucket_map.get_mut(bucket).unwrap().object_lock_config_xml = config_data;
                bucket_map.get_mut(bucket).unwrap().object_lock_config_updated_at = updated_at;
                mark_imported(&mut imported_fields, bucket, file_name);
                rpt.set_status(bucket, file_name, None);
            }
        }

        // import versioning metadata
        for file in zr.names() {
            let slc: Vec<&str> = file.split(SLASH_PATH_SEPARATOR).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.set_status(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, file_name) = (slc[0], slc[1]);
            if blocked_buckets.contains_key(bucket) {
                continue;
            }
            if file_name == BUCKET_VERSIONING_CONFIG {
                let reader = match zr.open(&file) {
                    Ok(r) => r,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                };
                let v = match versioning::parse_config(&mut reader.take(MAX_BUCKET_VERSIONING_CONFIG_SIZE as u64)) {
                    Ok(v) => v,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                };
                if !bucket_map.contains_key(bucket) {
                    if let Err(err) = object_api.make_bucket(&ctx, bucket, MakeBucketOptions {
                        force_create: true, // ignore if it already exists
                        ..Default::default()
                    }).await {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }
                    let (v, _) = buckets_state.bucket_metadata_sys.get_value(bucket);
                    bucket_map.insert(bucket.to_string(), v);
                }

                if self.app.repl.site_replication_sys.is_enabled() && (v.suspended() || v.prefixes_excluded()) {
                    rpt.set_status(bucket, file_name, Some(&anyhow!("Cluster replication is enabled for this site, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }

                let rcfg = buckets_state.bucket_object_lock_sys.get_value(bucket).await.unwrap_or_default();
                if rcfg.lock_enabled && (v.suspended() || v.prefixes_excluded()) {
                    rpt.set_status(bucket, file_name, Some(&anyhow!("An Object Lock configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }
                let rcfg = get_replication_config(&self.app.buckets, &ctx, bucket).await.unwrap_or_default();
                if rcfg.is_some() && (v.suspended() || v.prefixes_excluded()) {
                    rpt.set_status(bucket, file_name, Some(&anyhow!("A replication configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }

                let config_data = match xml::marshal(&v) {
                    Ok(d) => d,
                    Err(err) => {
                        rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                        continue;
                    }
                };

                bucket_map.get_mut(bucket).unwrap().versioning_config_xml = config_data;
                bucket_map.get_mut(bucket).unwrap().versioning_config_updated_at = updated_at;
                mark_imported(&mut imported_fields, bucket, file_name);
                rpt.set_status(bucket, file_name, None);
            }
        }

        for file in zr.names() {
            let sz = zr.size(&file);
            let mut reader = match zr.open(&file) {
                Ok(r) => r,
                Err(err) => {
                    rpt.set_status(&file, "", Some(&err));
                    continue;
                }
            };
            let slc: Vec<&str> = file.split(SLASH_PATH_SEPARATOR).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.set_status(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, file_name) = (slc[0], slc[1]);
            if blocked_buckets.contains_key(bucket) {
                continue;
            }

            // create bucket if it does not exist yet.
            if !bucket_map.contains_key(bucket) {
                if let Err(err) = object_api.make_bucket(&ctx, bucket, MakeBucketOptions {
                    force_create: true, // ignore if it already exists
                    ..Default::default()
                }).await {
                    rpt.set_status(bucket, "", Some(&err));
                    continue;
                }
                let (v, _) = buckets_state.bucket_metadata_sys.get_value(bucket);
                bucket_map.insert(bucket.to_string(), v);
            }
            if !bucket_map.contains_key(bucket) {
                continue;
            }
            match file_name {
                BUCKET_NOTIFICATION_CONFIG => {
                    let config = match event::parse_config(reader.take(sz as u64), &self.app.cfg.site.read().region(), &notify_state.event_notifier.target_list) {
                        Ok(call) => call,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                            continue;
                        }
                    };

                    let config_data = match xml::marshal(&config) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    bucket_map.get_mut(bucket).unwrap().notification_config_xml = config_data;
                    bucket_map.get_mut(bucket).unwrap().notification_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_POLICY_CONFIG => {
                    // Error out if Content-Length is beyond allowed size.
                    if sz > MAX_BUCKET_POLICY_SIZE {
                        rpt.set_status(bucket, file_name, Some(&anyhow!(ERR_POLICY_TOO_LARGE.string())));
                        continue;
                    }

                    let mut bucket_policy_bytes = Vec::new();
                    if let Err(err) = reader.take(sz as u64).read_to_end(&mut bucket_policy_bytes) {
                        rpt.set_status(bucket, file_name, Some(&err.into()));
                        continue;
                    }

                    let bucket_policy = match parse_bucket_policy_strict_bytes(&bucket_policy_bytes, bucket) {
                        Ok(p) => p,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    // Version in policy must not be empty
                    if bucket_policy.version == "" {
                        rpt.set_status(bucket, file_name, Some(&anyhow!(ERR_POLICY_INVALID_VERSION.string())));
                        continue;
                    }

                    let config_data = match canonical_bucket_policy(&bucket_policy) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    bucket_map.get_mut(bucket).unwrap().policy_config_json = config_data.unwrap_or_default();
                    bucket_map.get_mut(bucket).unwrap().policy_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_LIFECYCLE_CONFIG => {
                    let bucket_lifecycle = match lifecycle::parse_lifecycle_config(reader.take(sz as u64)) {
                        Ok(l) => l,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };
                    let rcfg = match buckets_state.bucket_object_lock_sys.get_value(bucket).await {
                        Ok(rcfg) => rcfg,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };
                    // Validate the received bucket policy document
                    if let Err(err) = bucket_lifecycle.ensure_valid(&rcfg) {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }

                    // Validate the transition storage ARNs
                    if let Err(err) = validate_transition_tier(&self.app.tiers.tier_config_mgr, &bucket_lifecycle).await {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }

                    let config_data = match bucket_lifecycle.marshal_xml_bytes() {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    bucket_map.get_mut(bucket).unwrap().lifecycle_config_xml = config_data;
                    bucket_map.get_mut(bucket).unwrap().lifecycle_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_SSE_CONFIG => {
                    // Parse bucket encryption xml
                    let enc_config = match validate_bucket_sse_config(&mut reader.take(MAX_BUCKET_SSE_CONFIG_SIZE as u64)) {
                        Ok(call) => call,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                            continue;
                        }
                    };

                    // Return error if KMS is not initialized
                    if self.app.cfg.kms.is_none() {
                        rpt.set_status(bucket, file_name, Some(&anyhow!("{}", ERROR_CODES[&ERR_KMS_NOT_CONFIGURED].description)));
                        continue;
                    }
                    let kms_key = enc_config.key_id();
                    if kms_key != "" {
                        let mut actx = kms::Context::default();
                        actx.0.insert("s3.lite admin API".to_string(), "ServerInfoHandler".to_string()); // Context for a test key operation
                        if let Err(err) = self.app.cfg.kms.as_ref().unwrap().generate_key(&mut kms::GenerateKeyRequest {
                            name: kms_key.clone(),
                            associated_data: actx,
                            ..Default::default()
                        }).await {
                            if s3lite_errkit::has(&err, &kes::ERR_KEY_NOT_FOUND) {
                                rpt.set_status(bucket, file_name, Some(&anyhow::Error::new(EncryptionError::KMSKeyNotFound)));
                                continue;
                            }
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    }

                    let config_data = match xml::marshal(&enc_config) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    bucket_map.get_mut(bucket).unwrap().encryption_config_xml = config_data;
                    bucket_map.get_mut(bucket).unwrap().encryption_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_TAGGING_CONFIG => {
                    let tags = match tags::parse_bucket_xml(reader.take(sz as u64)) {
                        Ok(t) => t,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                            continue;
                        }
                    };

                    let config_data = match xml::marshal(&tags) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.set_status(bucket, file_name, Some(&err));
                            continue;
                        }
                    };

                    bucket_map.get_mut(bucket).unwrap().tagging_config_xml = config_data;
                    bucket_map.get_mut(bucket).unwrap().tagging_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_QUOTA_CONFIG_FILE => {
                    let mut data = Vec::new();
                    if let Err(err) = reader.read_to_end(&mut data) {
                        rpt.set_status(bucket, file_name, Some(&err.into()));
                        continue;
                    }

                    if let Err(err) = parse_bucket_quota(bucket, &data) {
                        rpt.set_status(bucket, file_name, Some(&err));
                        continue;
                    }

                    bucket_map.get_mut(bucket).unwrap().quota_config_json = data;
                    bucket_map.get_mut(bucket).unwrap().quota_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                BUCKET_CORS_CONFIG => {
                    if sz > MAX_BUCKET_CORS_SIZE {
                        rpt.set_status(bucket, file_name, Some(&anyhow!(ERR_ENTITY_TOO_LARGE.string())));
                        continue;
                    }

                    // Read one byte past the declared size: stopping exactly at sz
                    // leaves archive/zip short of EOF, so it never verifies the entry
                    // checksum and a corrupt entry carrying well formed XML would be
                    // stored as a valid document. The extra byte also lets the reader
                    // reject an entry longer than it declares.
                    let mut cors_data = Vec::new();
                    if let Err(err) = reader.take((sz + 1) as u64).read_to_end(&mut cors_data) {
                        rpt.set_status(bucket, file_name, Some(&err.into()));
                        continue;
                    }

                    if let Err(err) = validate_cors_replication_payload(Some(&cors_data)) {
                        rpt.set_status(bucket, file_name, Some(&anyhow!("{} ({})", ERROR_CODES[&ERR_MALFORMED_XML].description, err)));
                        continue;
                    }

                    bucket_map.get_mut(bucket).unwrap().cors_config_xml = cors_data;
                    bucket_map.get_mut(bucket).unwrap().cors_config_updated_at = updated_at;
                    mark_imported(&mut imported_fields, bucket, file_name);
                    rpt.set_status(bucket, file_name, None);
                }
                _ => {}
            }
        }

        let enc = |b: &Vec<u8>| -> Option<String> {
            if b.is_empty() { // TODO(port): Go distinguishes nil from empty slice
                return None;
            }
            let v = base64::engine::general_purpose::STANDARD.encode(b);
            Some(v)
        };

        for (bucket, metadata) in bucket_map.iter_mut() {
            let fields = imported_fields.get(bucket).cloned().unwrap_or_default();
            if fields.0.len() == 0 {
                continue;
            }
            let mut merged = BucketMetadata::default();
            let mut commit_at = Timestamp::default(); // time.Time zero
            let res: Result<()> = async {
                let (lock_ctx, unlock) = lock_bucket_metadata(self.app, &ctx, &object_api, bucket).await?;
                let _unlock = scopeguard::guard(unlock, |u| u());
                merged = load_bucket_metadata_parse(self.app, &lock_ctx, &object_api, bucket, false).await?;
                ensure_bucket_metadata_created(&lock_ctx, &*object_api, &mut merged).await?;
                commit_at = utc_now();
                for file in REPLICATED_BUCKET_CONFIGS.iter() {
                    if fields.0.contains_key(*file) {
                        commit_at = local_bucket_config_updated_at(merged.clone(), file, commit_at);
                    }
                }
                apply_imported_bucket_metadata(&mut merged, metadata, &fields);
                for file in REPLICATED_BUCKET_CONFIGS.iter() {
                    if !fields.0.contains_key(*file) {
                        continue;
                    }
                    let lock_enabled = merged.object_lock_config_xml.len() != 0;
                    let (data, at) = replicated_bucket_config(&mut merged, file);
                    let (payload, _) = bucket_config_payload(bucket, file, data.as_ref().map(|d| (**d).clone()).unwrap_or_default(), lock_enabled)?;
                    if let Some(d) = data { *d = payload; }
                    if let Some(a) = at { *a = commit_at; }
                }
                buckets_state.bucket_metadata_sys.save_metadata(&lock_ctx, &object_api, &mut merged).await
            }.await;
            if let Err(err) = res {
                rpt.set_status(bucket, "", Some(&err));
                continue;
            }
            *metadata = merged;
            notify_state.notification_sys.load_bucket_metadata(&bg_context(&ctx), bucket).await;
            let mut hook = admin_types::SRBucketMeta { bucket: bucket.clone(), updated_at: commit_at, ..Default::default() };
            let mut hook_needed = false;
            if fields.0.contains_key(BUCKET_QUOTA_CONFIG_FILE) {
                hook.quota = metadata.quota_config_json.clone();
                hook_needed = true;
            }
            if fields.0.contains_key(BUCKET_POLICY_CONFIG) {
                hook.policy = metadata.policy_config_json.clone();
                hook_needed = hook_needed || hook.policy.len() != 0;
            }
            if fields.0.contains_key(BUCKET_VERSIONING_CONFIG) {
                hook.versioning = enc(&metadata.versioning_config_xml);
                hook_needed = true;
            }
            if fields.0.contains_key(BUCKET_TAGGING_CONFIG) {
                hook.tags = enc(&metadata.tagging_config_xml);
                hook_needed = true;
            }
            if fields.0.contains_key(OBJECT_LOCK_CONFIG) {
                hook.object_lock_config = enc(&metadata.object_lock_config_xml);
                hook_needed = true;
            }
            if fields.0.contains_key(BUCKET_SSE_CONFIG) {
                hook.sse_config = enc(&metadata.encryption_config_xml);
                hook_needed = true;
            }
            let mut err: Option<Error> = None;
            if hook_needed {
                err = self.app.repl.site_replication_sys.bucket_meta_hook(hook).await.err();
            }
            if fields.0.contains_key(BUCKET_POLICY_CONFIG) && metadata.policy_config_json.len() == 0 {
                // An omitted bulk Policy cannot express deletion.
                err = s3lite_errkit::ErrorSet::join(vec![err, self.app.repl.site_replication_sys.bucket_meta_hook(admin_types::SRBucketMeta {
                    type_: admin_types::SR_BUCKET_META_TYPE_POLICY.into(), bucket: bucket.clone(), updated_at: commit_at, ..Default::default()
                }).await.err()]);
            }
            if fields.0.contains_key(BUCKET_CORS_CONFIG) {
                // CORS carries its own timestamp, so it replicates through the
                // dedicated event rather than the shared bucket metadata hook. It
                // is announced even when the shared hook failed: the document is
                // already committed locally, and a peer that is unreachable for
                // one config must not withhold CORS from the reachable ones.
                let (cors_event, live) = new_bucket_cors_replication_event(bucket, metadata);
                if live {
                    err = s3lite_errkit::ErrorSet::join(vec![err, self.app.repl.site_replication_sys.bucket_meta_hook(cors_event).await.err()]);
                }
            }
            if let Some(err) = err {
                rpt.set_status(bucket, "", Some(&err));
                continue;
            }
        }

        call.ok_json(&rpt.bucket_meta_import_errs)
    }
}
