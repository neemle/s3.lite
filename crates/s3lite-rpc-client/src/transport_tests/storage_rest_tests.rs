use std::collections::HashMap;

use s3lite_ctx::Ctx;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{FileSource, StoragePath, VersionLoc};
use s3lite_types::cmd::{
    DeleteOptions, DeleteVersionsErrsResp, FileInfo, FileInfoVersions, ObjectPartInfo, ReadPartsReq, ReadPartsResp,
    StatInfo, StorageError, new_endpoint,
};
use s3lite_types::reloc::xl_consts::ReadOptions;
use tokio::sync::oneshot;

use super::super::rest_peer::{InMemoryRequest, in_memory_http_peer};
use super::{DisconnectedGrid, REMOTE};
use crate::cmd::{StorageRESTClient, new_storage_rest_client};

pub(super) fn drive_reply(
    grid: &DisconnectedGrid,
    status: u16,
    bytes: Vec<u8>,
) -> (StorageRESTClient, oneshot::Receiver<InMemoryRequest>) {
    let (host, request) = in_memory_http_peer(status, bytes);
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let drive = new_storage_rest_client(endpoint, false, &grid.manager, host).unwrap();
    (drive, request)
}

#[tokio::test]
async fn inline_version_reads_restore_legacy_internal_metadata_keys() {
    let grid = DisconnectedGrid::new();
    let old_key = "x-minio-internal-inline-data";
    let version = FileInfo {
        name: "report.csv".into(),
        data: Some(b"each,part".to_vec()),
        metadata: HashMap::from([(old_key.into(), "true".into())]),
        ..Default::default()
    };
    let (drive, request) = drive_reply(&grid, 200, version.marshal_msg(Vec::new()).unwrap());
    let storage: &dyn StorageAPI = &drive;
    let result = storage
        .read_version(
            &Ctx::background(),
            VersionLoc {
                path: StoragePath::new("catalog", "report.csv"),
                version_id: "a1223f10-bec0-4c67-a8d2-008c64a4ca24".into(),
                ..Default::default()
            },
            ReadOptions {
                read_data: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(result.name, version.name);
    assert_eq!(result.data, version.data);
    assert_eq!(result.metadata["x-s3lite-internal-inline-data"], "true");
    assert!(!result.metadata.contains_key(old_key));
    let line = request.await.unwrap().first_line;
    assert!(line.contains("/rver?"), "{line}");
    assert!(line.contains("vid=a1223f10-bec0-4c67-a8d2-008c64a4ca24"), "{line}");
}

#[tokio::test]
async fn create_file_carries_the_stream_and_returns_a_terminal_drive_error() {
    let grid = DisconnectedGrid::new();
    let mut response = vec![b' ', 1];
    response.extend_from_slice(StorageError::DiskFull.to_string().as_bytes());
    let (drive, request) = drive_reply(&grid, 200, response);
    let storage: &dyn StorageAPI = &drive;
    let payload = b"erasure-shard";
    let error = storage
        .create_file(
            &Ctx::background(),
            "catalog".into(),
            StoragePath::new(".s3lite.sys", "tmp/part.1"),
            FileSource {
                size: payload.len() as i64,
                reader: &mut &payload[..],
            },
        )
        .await
        .unwrap_err();

    assert_eq!(error.downcast_ref::<StorageError>(), Some(&StorageError::DiskFull));
    let request = request.await.unwrap();
    assert_eq!(request.body, payload);
    assert!(request.first_line.contains("/cfile?"), "{}", request.first_line);
    assert!(request.first_line.contains("ovol=catalog"), "{}", request.first_line);
}

#[tokio::test]
async fn multipart_read_preserves_the_positions_of_missing_parts() {
    let grid = DisconnectedGrid::new();
    let part = ObjectPartInfo {
        number: 2,
        size: 804,
        e_tag: "part-etag".into(),
        ..Default::default()
    };
    let response = ReadPartsResp {
        infos: vec![None, Some(Box::new(part))],
    };
    let (drive, request) = drive_reply(&grid, 200, response.marshal_msg(vec![b' ', 0]).unwrap());
    let storage: &dyn StorageAPI = &drive;
    let paths = vec!["upload/part.1.meta".into(), "upload/part.2.meta".into()];
    let result = storage
        .read_parts(&Ctx::background(), "catalog".into(), paths.clone())
        .await
        .unwrap();

    assert_eq!(result.len(), 2);
    assert!(result[0].is_none());
    let found = result[1].as_ref().unwrap();
    assert_eq!((found.number, found.size, found.e_tag.as_str()), (2, 804, "part-etag"));
    let request = request.await.unwrap();
    assert!(request.first_line.contains("/rps?"), "{}", request.first_line);
    let mut decoded = ReadPartsReq::default();
    assert!(decoded.unmarshal_msg(&request.body).unwrap().is_empty());
    assert_eq!(decoded.paths, paths);
}

#[tokio::test]
async fn delete_versions_keeps_each_result_with_its_requested_object() {
    let grid = DisconnectedGrid::new();
    let response = DeleteVersionsErrsResp {
        errs: vec![String::new(), StorageError::DiskFull.to_string()],
    };
    let (drive, request) = drive_reply(&grid, 200, response.marshal_msg(vec![0]).unwrap());
    let storage: &dyn StorageAPI = &drive;
    let versions: Vec<_> = ["reports/first", "reports/second"]
        .into_iter()
        .map(|name| FileInfoVersions {
            name: name.into(),
            versions: vec![FileInfo {
                version_id: "9c13047b-f74e-46d2-9ba6-d2eeba752bcc".into(),
                ..Default::default()
            }],
            ..Default::default()
        })
        .collect();
    let errors = storage
        .delete_versions(&Ctx::background(), "catalog".into(), versions, DeleteOptions::default())
        .await;

    assert_eq!(errors.len(), 2);
    assert!(errors[0].is_none());
    assert_eq!(
        errors[1].as_ref().unwrap().downcast_ref::<StorageError>(),
        Some(&StorageError::DiskFull)
    );
    let request = request.await.unwrap();
    assert!(request.first_line.contains("/dvers?"), "{}", request.first_line);
    assert!(request.first_line.contains("tvers=2"), "{}", request.first_line);
    let mut decoded = FileInfoVersions::default();
    let remaining = decoded.unmarshal_msg(&request.body).unwrap();
    assert_eq!(decoded.name, "reports/first");
    assert!(decoded.unmarshal_msg(remaining).unwrap().is_empty());
    assert_eq!(decoded.name, "reports/second");
}

#[tokio::test]
async fn stat_glob_reads_every_record_and_rejects_an_incomplete_tail() {
    let grid = DisconnectedGrid::new();
    let first = StatInfo {
        name: "reports/a/xl.meta".into(),
        size: 312,
        ..Default::default()
    };
    let second = StatInfo {
        name: "reports/b/xl.meta".into(),
        size: 544,
        ..Default::default()
    };
    let response = second.marshal_msg(first.marshal_msg(vec![b' ', 0]).unwrap()).unwrap();
    let (drive, request) = drive_reply(&grid, 200, response.clone());
    let storage: &dyn StorageAPI = &drive;
    let context = Ctx::background();
    let records = storage
        .stat_info_file(&context, "catalog".into(), "reports/*/xl.meta".into(), true)
        .await
        .unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!((&records[0].name, records[0].size), (&first.name, first.size));
    assert_eq!((&records[1].name, records[1].size), (&second.name, second.size));
    assert!(request.await.unwrap().first_line.contains("glob=true"));

    let (drive, _) = drive_reply(&grid, 200, response[..response.len() - 1].to_vec());
    let storage: &dyn StorageAPI = &drive;
    assert!(
        storage
            .stat_info_file(&context, "catalog".into(), "reports/*/xl.meta".into(), true)
            .await
            .is_err()
    );
}
