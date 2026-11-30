use super::*;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_ports::ports::object::{ObjectRef, ReadRequest};
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound};
use s3lite_types::reloc::readers::{GetObjectReader, PutObjReader};
use std::collections::HashMap;
use std::io::Cursor;

enum UsageFile {
    Bytes(Vec<u8>),
    Unreadable(&'static str),
}

struct UsageStore {
    sys_dirs: SysDirs,
    files: HashMap<String, UsageFile>,
}

#[async_trait::async_trait]
impl ObjectIO for UsageStore {
    fn store_sys_dirs(&self) -> &SysDirs {
        &self.sys_dirs
    }

    async fn get_object_n_info(
        &self, _: &CancellationToken, object: ObjectRef<'_>, _: ReadRequest, _: ObjectOptions,
    ) -> Result<GetObjectReader> {
        assert_eq!(object.bucket, self.sys_dirs.meta());
        match self.files.get(object.object) {
            Some(UsageFile::Bytes(bytes)) => Ok(GetObjectReader {
                reader: Box::new(Cursor::new(bytes.clone())),
                obj_info: ObjectInfo { size: bytes.len() as i64, ..Default::default() },
                clean_up_fns: Vec::new(),
                once: std::sync::Once::new(),
            }),
            Some(UsageFile::Unreadable(reason)) => Err(std::io::Error::other(*reason).into()),
            None => Err(ObjectNotFound { bucket: object.bucket.into(), object: object.object.into(), ..Default::default() }.into()),
        }
    }

    async fn put_object(
        &self, _: &CancellationToken, _: ObjectRef<'_>, _: &mut PutObjReader, _: ObjectOptions,
    ) -> Result<ObjectInfo> {
        unreachable!("reading a usage snapshot does not write a file")
    }
}

#[tokio::test]
async fn an_unreadable_primary_usage_file_is_an_error_when_there_is_no_backup() {
    let store = UsageStore {
        sys_dirs: SysDirs::standard(),
        files: HashMap::from([(DATA_USAGE_OBJ_NAME_PATH.into(), UsageFile::Unreadable("primary usage read failed"))]),
    };
    let error = read_data_usage_buffer(&Ctx::background(), &store).await.unwrap_err();
    assert_eq!(error.to_string(), "primary usage read failed");
}

#[tokio::test]
async fn a_saved_backup_recovers_usage_when_the_primary_read_fails() {
    let snapshot = br#"{"bucketsCount":1,"objectsCount":4}"#;
    let mut store = UsageStore { sys_dirs: SysDirs::standard(), files: HashMap::new() };
    assert_eq!(read_data_usage_buffer(&Ctx::background(), &store).await.unwrap(), None);

    store.files.insert(DATA_USAGE_OBJ_NAME_PATH.into(), UsageFile::Unreadable("primary usage read failed"));
    store.files.insert(format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp"), UsageFile::Bytes(snapshot.to_vec()));
    assert_eq!(read_data_usage_buffer(&Ctx::background(), &store).await.unwrap().as_deref(), Some(snapshot.as_slice()));
}

#[tokio::test]
async fn an_unreadable_usage_backup_is_reported_when_recovery_cannot_read_it() {
    let store = UsageStore {
        sys_dirs: SysDirs::standard(),
        files: HashMap::from([
            (DATA_USAGE_OBJ_NAME_PATH.into(), UsageFile::Unreadable("primary usage read failed")),
            (format!("{DATA_USAGE_OBJ_NAME_PATH}.bkp"), UsageFile::Unreadable("backup usage read failed")),
        ]),
    };
    let error = read_data_usage_buffer(&Ctx::background(), &store).await.unwrap_err();
    assert_eq!(error.to_string(), "backup usage read failed");
}
