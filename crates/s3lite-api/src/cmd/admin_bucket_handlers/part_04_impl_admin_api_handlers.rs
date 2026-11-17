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
const maxBucketMetadataImportSize: usize = 1 << 30;

/// Maximum size of a bucket versioning configuration document of the import.
const maxBucketVersioningConfigSize: i64 = 1024 * 1024;

impl adminAPIHandlers {
    // ImportBucketMetadataHandler - imports all bucket metadata from a zipped file and overwrite bucket metadata config
    // There are some caveats regarding the following:
    // 1. object lock config - object lock should have been specified at time of bucket creation. Only default retention settings are imported here.
    // 2. Replication config - is omitted from import as remote target credentials are not available from exported data for security reasons.
    // 3. lifecycle config - if transition rules are present, tier name needs to have been defined.
    pub async fn ImportBucketMetadataHandler(&self, mut c: AdminCall) -> AdminResult {
        let (objectAPI, _) = c.auth(policy::ImportBucketMetadataAction).await?;
        let (bucketsState, notifyState) = (&self.app.buckets, &self.app.notify);
        let data = c.body(maxBucketMetadataImportSize).await?;
        let ctx = c.ctx.clone();
        let mut zr = ZipIn::new(data.to_vec()).map_err(|_| c.fail(ErrInvalidRequest))?;
        let mut rpt = importMetaReport {
            BucketMetaImportErrs: admin_types::BucketMetaImportErrs {
                Buckets: HashMap::with_capacity(zr.names().len()),
                ..Default::default()
            },
        };

        let mut bucketMap: HashMap<String, BucketMetadata> = HashMap::with_capacity(zr.names().len());
        let mut importedFields: HashMap<String, importMetadataFields> = HashMap::with_capacity(zr.names().len());
        let mut blockedBuckets: HashMap<String, ()> = HashMap::new();
        let mut markImported = |importedFields: &mut HashMap<String, importMetadataFields>, bucket: &str, configFile: &str| {
            let fields = importedFields.entry(bucket.to_string()).or_insert_with(importMetadataFields::default);
            fields.add(configFile);
        };

        let updatedAt = UTCNow();

        for file in zr.names() {
            let slc: Vec<&str> = file.split(slashSeparator).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.SetStatus(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let bucket = slc[0];
            let (meta, rerr) = readBucketMetadata(&ctx, &objectAPI, bucket).await;
            match rerr {
                None => {
                    bucketMap.insert(bucket.to_string(), meta);
                }
                Some(err) => {
                    if !s3lite_errkit::has(&err, &ConfigError::NotFound) {
                        rpt.SetStatus(bucket, "", Some(&err));
                        blockedBuckets.insert(bucket.to_string(), ());
                    }
                }
            }
        }

        // import object lock config if any - order of import matters here.
        for file in zr.names() {
            let slc: Vec<&str> = file.split(slashSeparator).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.SetStatus(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, fileName) = (slc[0], slc[1]);
            if blockedBuckets.contains_key(bucket) {
                continue;
            }
            if fileName == objectLockConfig {
                let mut reader = match zr.open(&file) {
                    Ok(r) => r,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                };
                let config = match objectlock::ParseObjectLockConfig(&mut reader) {
                    Ok(c) => c,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                        continue;
                    }
                };

                let configData = match xml::marshal(&config) {
                    Ok(d) => d,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                };
                if !bucketMap.contains_key(bucket) {
                    let opts = MakeBucketOptions {
                        LockEnabled: config.Enabled(),
                        ForceCreate: true, // ignore if it already exists
                        ..Default::default()
                    };
                    if let Err(err) = objectAPI.MakeBucket(&ctx, bucket, opts).await {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                    let (v, _) = bucketsState.bucket_metadata_sys.Get(bucket);
                    bucketMap.insert(bucket.to_string(), v);
                }

                bucketMap.get_mut(bucket).unwrap().ObjectLockConfigXML = configData;
                bucketMap.get_mut(bucket).unwrap().ObjectLockConfigUpdatedAt = updatedAt;
                markImported(&mut importedFields, bucket, fileName);
                rpt.SetStatus(bucket, fileName, None);
            }
        }

        // import versioning metadata
        for file in zr.names() {
            let slc: Vec<&str> = file.split(slashSeparator).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.SetStatus(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, fileName) = (slc[0], slc[1]);
            if blockedBuckets.contains_key(bucket) {
                continue;
            }
            if fileName == bucketVersioningConfig {
                let mut reader = match zr.open(&file) {
                    Ok(r) => r,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                };
                let v = match versioning::ParseConfig(&mut reader.take(maxBucketVersioningConfigSize as u64)) {
                    Ok(v) => v,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                };
                if !bucketMap.contains_key(bucket) {
                    if let Err(err) = objectAPI.MakeBucket(&ctx, bucket, MakeBucketOptions {
                        ForceCreate: true, // ignore if it already exists
                        ..Default::default()
                    }).await {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }
                    let (v, _) = bucketsState.bucket_metadata_sys.Get(bucket);
                    bucketMap.insert(bucket.to_string(), v);
                }

                if self.app.repl.site_replication_sys.isEnabled() && (v.Suspended() || v.PrefixesExcluded()) {
                    rpt.SetStatus(bucket, fileName, Some(&anyhow!("Cluster replication is enabled for this site, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }

                let rcfg = bucketsState.bucket_object_lock_sys.Get(bucket).await.unwrap_or_default();
                if rcfg.LockEnabled && (v.Suspended() || v.PrefixesExcluded()) {
                    rpt.SetStatus(bucket, fileName, Some(&anyhow!("An Object Lock configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }
                let rcfg = getReplicationConfig(&self.app.buckets, &ctx, bucket).await.unwrap_or_default();
                if rcfg.is_some() && (v.Suspended() || v.PrefixesExcluded()) {
                    rpt.SetStatus(bucket, fileName, Some(&anyhow!("A replication configuration is present on this bucket, so the versioning state cannot be suspended or exclude prefixes.")));
                    continue;
                }

                let configData = match xml::marshal(&v) {
                    Ok(d) => d,
                    Err(err) => {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                        continue;
                    }
                };

                bucketMap.get_mut(bucket).unwrap().VersioningConfigXML = configData;
                bucketMap.get_mut(bucket).unwrap().VersioningConfigUpdatedAt = updatedAt;
                markImported(&mut importedFields, bucket, fileName);
                rpt.SetStatus(bucket, fileName, None);
            }
        }

        for file in zr.names() {
            let sz = zr.size(&file);
            let mut reader = match zr.open(&file) {
                Ok(r) => r,
                Err(err) => {
                    rpt.SetStatus(&file, "", Some(&err));
                    continue;
                }
            };
            let slc: Vec<&str> = file.split(slashSeparator).collect();
            if slc.len() != 2 { // expecting bucket/configfile in the zipfile
                rpt.SetStatus(&file, "", Some(&anyhow!("malformed zip - expecting format bucket/<config.json>")));
                continue;
            }
            let (bucket, fileName) = (slc[0], slc[1]);
            if blockedBuckets.contains_key(bucket) {
                continue;
            }

            // create bucket if it does not exist yet.
            if !bucketMap.contains_key(bucket) {
                if let Err(err) = objectAPI.MakeBucket(&ctx, bucket, MakeBucketOptions {
                    ForceCreate: true, // ignore if it already exists
                    ..Default::default()
                }).await {
                    rpt.SetStatus(bucket, "", Some(&err));
                    continue;
                }
                let (v, _) = bucketsState.bucket_metadata_sys.Get(bucket);
                bucketMap.insert(bucket.to_string(), v);
            }
            if !bucketMap.contains_key(bucket) {
                continue;
            }
            match fileName {
                bucketNotificationConfig => {
                    let config = match event::ParseConfig(reader.take(sz as u64), &self.app.cfg.site.read().Region(), &notifyState.event_notifier.targetList) {
                        Ok(c) => c,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                            continue;
                        }
                    };

                    let configData = match xml::marshal(&config) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    bucketMap.get_mut(bucket).unwrap().NotificationConfigXML = configData;
                    bucketMap.get_mut(bucket).unwrap().NotificationConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketPolicyConfig => {
                    // Error out if Content-Length is beyond allowed size.
                    if sz > maxBucketPolicySize {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!(ErrPolicyTooLarge.String())));
                        continue;
                    }

                    let mut bucketPolicyBytes = Vec::new();
                    if let Err(err) = reader.take(sz as u64).read_to_end(&mut bucketPolicyBytes) {
                        rpt.SetStatus(bucket, fileName, Some(&err.into()));
                        continue;
                    }

                    let bucketPolicy = match parseBucketPolicyStrictBytes(&bucketPolicyBytes, bucket) {
                        Ok(p) => p,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    // Version in policy must not be empty
                    if bucketPolicy.Version == "" {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!(ErrPolicyInvalidVersion.String())));
                        continue;
                    }

                    let configData = match canonicalBucketPolicy(&bucketPolicy) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    bucketMap.get_mut(bucket).unwrap().PolicyConfigJSON = configData.unwrap_or_default();
                    bucketMap.get_mut(bucket).unwrap().PolicyConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketLifecycleConfig => {
                    let bucketLifecycle = match lifecycle::ParseLifecycleConfig(reader.take(sz as u64)) {
                        Ok(l) => l,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };
                    let rcfg = match bucketsState.bucket_object_lock_sys.Get(bucket).await {
                        Ok(rcfg) => rcfg,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };
                    // Validate the received bucket policy document
                    if let Err(err) = bucketLifecycle.Validate(&rcfg) {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }

                    // Validate the transition storage ARNs
                    if let Err(err) = validateTransitionTier(&self.app.tiers.tier_config_mgr, &bucketLifecycle).await {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }

                    let configData = match bucketLifecycle.MarshalXMLBytes() {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    bucketMap.get_mut(bucket).unwrap().LifecycleConfigXML = configData;
                    bucketMap.get_mut(bucket).unwrap().LifecycleConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketSSEConfig => {
                    // Parse bucket encryption xml
                    let encConfig = match validateBucketSSEConfig(&mut reader.take(maxBucketSSEConfigSize as u64)) {
                        Ok(c) => c,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                            continue;
                        }
                    };

                    // Return error if KMS is not initialized
                    if self.app.cfg.kms.is_none() {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!("{}", errorCodes[&ErrKMSNotConfigured].Description)));
                        continue;
                    }
                    let kmsKey = encConfig.KeyID();
                    if kmsKey != "" {
                        let mut actx = kms::Context::default();
                        actx.0.insert("s3.lite admin API".to_string(), "ServerInfoHandler".to_string()); // Context for a test key operation
                        if let Err(err) = self.app.cfg.kms.as_ref().unwrap().GenerateKey(&mut kms::GenerateKeyRequest {
                            Name: kmsKey.clone(),
                            AssociatedData: actx,
                            ..Default::default()
                        }).await {
                            if s3lite_errkit::has(&err, &kes::ErrKeyNotFound) {
                                rpt.SetStatus(bucket, fileName, Some(&anyhow::Error::new(EncryptionError::KMSKeyNotFound)));
                                continue;
                            }
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    }

                    let configData = match xml::marshal(&encConfig) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    bucketMap.get_mut(bucket).unwrap().EncryptionConfigXML = configData;
                    bucketMap.get_mut(bucket).unwrap().EncryptionConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketTaggingConfig => {
                    let tags = match tags::ParseBucketXML(reader.take(sz as u64)) {
                        Ok(t) => t,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                            continue;
                        }
                    };

                    let configData = match xml::marshal(&tags) {
                        Ok(d) => d,
                        Err(err) => {
                            rpt.SetStatus(bucket, fileName, Some(&err));
                            continue;
                        }
                    };

                    bucketMap.get_mut(bucket).unwrap().TaggingConfigXML = configData;
                    bucketMap.get_mut(bucket).unwrap().TaggingConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketQuotaConfigFile => {
                    let mut data = Vec::new();
                    if let Err(err) = reader.read_to_end(&mut data) {
                        rpt.SetStatus(bucket, fileName, Some(&err.into()));
                        continue;
                    }

                    if let Err(err) = parseBucketQuota(bucket, &data) {
                        rpt.SetStatus(bucket, fileName, Some(&err));
                        continue;
                    }

                    bucketMap.get_mut(bucket).unwrap().QuotaConfigJSON = data;
                    bucketMap.get_mut(bucket).unwrap().QuotaConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
                }
                bucketCorsConfig => {
                    if sz > maxBucketCorsSize {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!(ErrEntityTooLarge.String())));
                        continue;
                    }

                    // Read one byte past the declared size: stopping exactly at sz
                    // leaves archive/zip short of EOF, so it never verifies the entry
                    // checksum and a corrupt entry carrying well formed XML would be
                    // stored as a valid document. The extra byte also lets the reader
                    // reject an entry longer than it declares.
                    let mut corsData = Vec::new();
                    if let Err(err) = reader.take((sz + 1) as u64).read_to_end(&mut corsData) {
                        rpt.SetStatus(bucket, fileName, Some(&err.into()));
                        continue;
                    }

                    if let Err(err) = validateCORSReplicationPayload(Some(&corsData)) {
                        rpt.SetStatus(bucket, fileName, Some(&anyhow!("{} ({})", errorCodes[&ErrMalformedXML].Description, err)));
                        continue;
                    }

                    bucketMap.get_mut(bucket).unwrap().CorsConfigXML = corsData;
                    bucketMap.get_mut(bucket).unwrap().CorsConfigUpdatedAt = updatedAt;
                    markImported(&mut importedFields, bucket, fileName);
                    rpt.SetStatus(bucket, fileName, None);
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

        for (bucket, meta) in bucketMap.iter_mut() {
            let fields = importedFields.get(bucket).cloned().unwrap_or_default();
            if fields.0.len() == 0 {
                continue;
            }
            let mut merged = BucketMetadata::default();
            let mut commitAt = Timestamp::default(); // time.Time zero
            let res: Result<()> = async {
                let (lockCtx, unlock) = lockBucketMetadata(self.app, &ctx, &objectAPI, bucket).await?;
                let _unlock = scopeguard::guard(unlock, |u| u());
                merged = loadBucketMetadataParse(self.app, &lockCtx, &objectAPI, bucket, false).await?;
                ensureBucketMetadataCreated(&lockCtx, &*objectAPI, &mut merged).await?;
                commitAt = UTCNow();
                for file in replicatedBucketConfigs.iter() {
                    if fields.0.contains_key(*file) {
                        commitAt = localBucketConfigUpdatedAt(merged.clone(), file, commitAt);
                    }
                }
                applyImportedBucketMetadata(&mut merged, meta, &fields);
                for file in replicatedBucketConfigs.iter() {
                    if !fields.0.contains_key(*file) {
                        continue;
                    }
                    let lockEnabled = merged.ObjectLockConfigXML.len() != 0;
                    let (data, at) = replicatedBucketConfig(&mut merged, file);
                    let (payload, _) = bucketConfigPayload(bucket, file, data.as_ref().map(|d| (**d).clone()).unwrap_or_default(), lockEnabled)?;
                    if let Some(d) = data { *d = payload; }
                    if let Some(a) = at { *a = commitAt; }
                }
                bucketsState.bucket_metadata_sys.saveMetadata(&lockCtx, &objectAPI, &mut merged).await
            }.await;
            if let Err(err) = res {
                rpt.SetStatus(bucket, "", Some(&err));
                continue;
            }
            *meta = merged;
            notifyState.notification_sys.LoadBucketMetadata(&bgContext(&ctx), bucket).await;
            let mut hook = admin_types::SRBucketMeta { Bucket: bucket.clone(), UpdatedAt: commitAt, ..Default::default() };
            let mut hookNeeded = false;
            if fields.0.contains_key(bucketQuotaConfigFile) {
                hook.Quota = meta.QuotaConfigJSON.clone();
                hookNeeded = true;
            }
            if fields.0.contains_key(bucketPolicyConfig) {
                hook.Policy = meta.PolicyConfigJSON.clone();
                hookNeeded = hookNeeded || hook.Policy.len() != 0;
            }
            if fields.0.contains_key(bucketVersioningConfig) {
                hook.Versioning = enc(&meta.VersioningConfigXML);
                hookNeeded = true;
            }
            if fields.0.contains_key(bucketTaggingConfig) {
                hook.Tags = enc(&meta.TaggingConfigXML);
                hookNeeded = true;
            }
            if fields.0.contains_key(objectLockConfig) {
                hook.ObjectLockConfig = enc(&meta.ObjectLockConfigXML);
                hookNeeded = true;
            }
            if fields.0.contains_key(bucketSSEConfig) {
                hook.SSEConfig = enc(&meta.EncryptionConfigXML);
                hookNeeded = true;
            }
            let mut err: Option<Error> = None;
            if hookNeeded {
                err = self.app.repl.site_replication_sys.BucketMetaHook(hook).await.err();
            }
            if fields.0.contains_key(bucketPolicyConfig) && meta.PolicyConfigJSON.len() == 0 {
                // An omitted bulk Policy cannot express deletion.
                err = s3lite_errkit::ErrorSet::join(vec![err, self.app.repl.site_replication_sys.BucketMetaHook(admin_types::SRBucketMeta {
                    Type: admin_types::SRBucketMetaTypePolicy.into(), Bucket: bucket.clone(), UpdatedAt: commitAt, ..Default::default()
                }).await.err()]);
            }
            if fields.0.contains_key(bucketCorsConfig) {
                // CORS carries its own timestamp, so it replicates through the
                // dedicated event rather than the shared bucket metadata hook. It
                // is announced even when the shared hook failed: the document is
                // already committed locally, and a peer that is unreachable for
                // one config must not withhold CORS from the reachable ones.
                let (corsEvent, live) = newBucketCORSReplicationEvent(bucket, meta);
                if live {
                    err = s3lite_errkit::ErrorSet::join(vec![err, self.app.repl.site_replication_sys.BucketMetaHook(corsEvent).await.err()]);
                }
            }
            if let Some(err) = err {
                rpt.SetStatus(bucket, "", Some(&err));
                continue;
            }
        }

        c.ok_json(&rpt.BucketMetaImportErrs)
    }
}
