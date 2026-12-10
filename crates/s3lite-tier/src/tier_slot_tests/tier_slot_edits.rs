use super::*;

#[async_trait]
impl crate::cmd::ObjectIO for TierConfigStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.dirs
    }

    async fn get_object_n_info(&self, _: &CancellationToken, object: ObjectRef<'_>, request: ReadRequest, _: ObjectOptions) -> anyhow::Result<GetObjectReader> {
        assert_eq!(object.bucket, self.dirs.meta());
        assert_eq!(object.object, "config/tier-config.bin");
        assert!(request.rs.is_none() && request.headers.is_empty());
        let Some(body) = self.body.lock().unwrap().clone() else {
            return Err(ObjectNotFound { bucket: object.bucket.to_string(), object: object.object.to_string(), ..Default::default() }.into());
        };
        Ok(GetObjectReader {
            reader: Box::new(Cursor::new(body)),
            obj_info: ObjectInfo::default(),
            clean_up_fns: Vec::new(),
            once: std::sync::Once::new(),
        })
    }

    async fn put_object(
        &self, _: &CancellationToken, object: ObjectRef<'_>, data: &mut PutObjReader, options: ObjectOptions,
    ) -> anyhow::Result<ObjectInfo> {
        let refuse_next = self.refuse_next_write.as_ref().expect("a read-only fixture must not write the config");
        assert_eq!(object.bucket, self.dirs.meta());
        assert_eq!(object.object, "config/tier-config.bin");
        assert!(options.max_parity);
        assert!(options.user_defined.is_empty());
        if refuse_next.swap(false, Ordering::SeqCst) {
            return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "config write refused").into());
        }

        let size = data.size();
        let mut reader = s3lite_hash::internal::hash::ArcReaderIo(data.reader.as_ref().unwrap().clone());
        let mut body = Vec::new();
        reader.read_to_end(&mut body).await?;
        assert_eq!(body.len() as i64, size);
        *self.body.lock().unwrap() = Some(body);
        Ok(ObjectInfo { size, ..Default::default() })
    }
}

#[tokio::test]
async fn loading_current_and_legacy_tier_configurations_restores_the_tier_and_its_backend() {
    let original = config_manager();
    original.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let current = original.bytes().unwrap();
    let mut legacy = current.clone();
    legacy[2..4].copy_from_slice(&1u16.to_le_bytes());
    let dirs = SysDirs::new(".tier-test.sys").unwrap();

    for body in [current, legacy] {
        let store = TierConfigStore::read_only(dirs.clone(), Some(body));
        let restored = crate::lowered::load_tier_config_from(original.repl, original.host, &Ctx::background(), &store).await.unwrap();
        let tiers = restored.tiers.read();
        assert_eq!(tiers.len(), 1);
        let tier = &tiers["COLD"];
        assert_eq!(tier.name, "COLD");
        assert_eq!(tier.type_, admin::S3);
        let backend = tier.s3.as_ref().unwrap();
        assert_eq!(backend.bucket, "cold");
        assert_eq!(backend.endpoint, "http://127.0.0.1:9000");
    }
}

#[tokio::test]
async fn loading_a_missing_or_invalid_tier_configuration_preserves_its_error() {
    let manager = config_manager();
    let ctx = Ctx::background();
    for body in [None, Some(Vec::new())] {
        let store = TierConfigStore::read_only(SysDirs::standard(), body);
        let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("missing configuration");
        assert!(s3lite_errkit::has(&error, &s3lite_etcd::cmd::ConfigError::NotFound), "{error:#}");
    }

    for (body, expected) in [
        (vec![1, 0, 2, 0], "tierConfigInit: no data"),
        (vec![0, 1, 2, 0, 0x80], "tierConfigInit: unknown format: 256"),
        (vec![1, 0, 0, 1, 0x80], "tierConfigInit: unknown version: 256"),
    ] {
        let store = TierConfigStore::read_only(SysDirs::standard(), Some(body));
        let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("invalid header");
        assert_eq!(error.to_string(), expected);
    }

    let store = TierConfigStore::read_only(SysDirs::standard(), Some(vec![1, 0, 2, 0, 0xc1]));
    let decode_error = manager.unmarshal_msg(&[0xc1]).unwrap_err();
    let error = crate::lowered::load_tier_config_from(manager.repl, manager.host, &ctx, &store).await.err().expect("malformed payload");
    assert_eq!(error.to_string(), decode_error.to_string());
}

#[tokio::test]
async fn editing_and_verifying_a_missing_tier_fail_but_removing_it_is_idempotent() {
    let manager = config_manager();
    let error = manager.edit(&Ctx::background(), "MISSING", admin::TierCreds::default()).await.err().expect("edit requires a configured tier");
    assert!(error.to_string().to_lowercase().contains("not found"), "{error:#}");
    let error = manager.verify(&Ctx::background(), "MISSING").await.err().expect("verify requires a configured tier");
    assert!(error.to_string().to_lowercase().contains("not found"), "{error:#}");
    manager.remove_entries(&Ctx::background(), "MISSING", false).await.unwrap();
    assert!(manager.empty());
}

#[tokio::test]
async fn adding_an_existing_name_keeps_the_stored_tier_and_does_not_build_a_driver() {
    let manager = config_manager();
    manager.tiers.write().insert("COLD".to_string(), s3_tier("COLD"));
    let mut replacement = s3_tier("COLD");
    replacement.s3.as_mut().unwrap().bucket = "replacement".to_string();

    let error = manager.add_entry(&Ctx::background(), replacement, true).await.unwrap_err();
    let error = s3lite_errkit::find::<_, s3lite_types::reloc::usage::AdminError>(&error).expect("duplicate tier name");
    assert_eq!(error.code, crate::ERR_TIER_ALREADY_EXISTS.code);
    assert_eq!(manager.tiers.read()["COLD"].s3.as_ref().unwrap().bucket, "cold");
    assert!(manager.drivercache.read().is_empty());
}
