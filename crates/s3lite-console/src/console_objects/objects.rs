//! Object operations of the object-layer adapter.
use crate::console::backend::{BackendResult, DeleteReq, ListReq, ObjectData, ObjectEntry, ObjectMeta, PutReq};
use super::layer::{object_entry, prefix_entry, Layer};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::{GetObjectReader, NewPutObjReader};
use crate::ports::object::{ListObjectsArgs, ListVersionsArgs, ObjectRef, ReadRequest};
use crate::vendor::*;
use crate::internal::hash;
use ::bytes::Bytes;

const PAGE_KEYS: usize = 1000;
const READ_CHUNK: usize = 64 * 1024;
const BODY_QUEUE: usize = 4;
const INTERNAL_PREFIX: &str = "x-minio-internal-";

fn opts_for(version_id: &str) -> ObjectOptions {
    ObjectOptions { VersionID: version_id.to_string(), ..Default::default() }
}

impl Layer {
    /// list lists the current objects (with "folders") or, with `versions`, every version below the prefix.
    pub async fn list(&self, req: &ListReq) -> BackendResult<Vec<ObjectEntry>> {
        let delimiter = if req.recursive { "" } else { "/" };
        let mut out: Vec<ObjectEntry> = Vec::new();
        let (mut marker, mut version_marker) = (String::new(), String::new());
        while out.len() < req.limit {
            let want = (req.limit - out.len()).min(PAGE_KEYS) as i32;
            let truncated = if req.versions {
                let p = self.obj.ListObjectVersions(&self.ctx, ListVersionsArgs { bucket: &req.bucket, prefix: &req.prefix, marker: &marker, versionMarker: &version_marker, delimiter, maxKeys: want }).await;
                let p = p.map_err(|e| self.err(&e))?;
                push_page(&mut out, &p.Prefixes, &p.Objects);
                (marker, version_marker) = (p.NextMarker, p.NextVersionIDMarker);
                p.IsTruncated
            } else {
                let p = self.obj.ListObjects(&self.ctx, ListObjectsArgs { bucket: &req.bucket, prefix: &req.prefix, marker: &marker, delimiter, maxKeys: want }).await;
                let p = p.map_err(|e| self.err(&e))?;
                push_page(&mut out, &p.Prefixes, &p.Objects);
                marker = p.NextMarker;
                p.IsTruncated
            };
            if !truncated {
                break;
            }
        }
        Ok(out)
    }

    pub async fn object_info(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectMeta> {
        let oi = self.obj.GetObjectInfo(&self.ctx, bucket, key, opts_for(version_id)).await.map_err(|e| self.err(&e))?;
        let mut user_defined: Vec<(String, String)> =
            oi.UserDefined.iter().filter(|(k, _)| !k.to_ascii_lowercase().starts_with(INTERNAL_PREFIX)).map(|(k, v)| (k.clone(), v.clone())).collect();
        user_defined.sort();
        Ok(ObjectMeta { entry: object_entry(&oi), user_defined })
    }

    /// get opens the object and streams it through a bounded channel.
    pub async fn get(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<ObjectData> {
        let (b, k, o) = (bucket, key, opts_for(version_id));
        let reader = self.obj.GetObjectNInfo(&self.ctx, ObjectRef::new(b, k), ReadRequest { rs: None, h: net_http::Header::default() }, o).await.map_err(|e| self.err(&e))?;
        let entry = object_entry(&reader.ObjInfo);
        let (tx, rx) = tokio::sync::mpsc::channel(BODY_QUEUE);
        tokio::spawn(pump(reader, tx));
        Ok(ObjectData { entry, body: rx })
    }

    pub async fn put(&self, req: PutReq) -> BackendResult<()> {
        let size = req.data.len() as i64;
        let src = hash::PlainReader(Box::new(std::io::Cursor::new(req.data)));
        let reader = hash::NewReader(&self.ctx, Box::new(src), size, "", "", size).map_err(|e| self.err(&e))?;
        let mut opts = ObjectOptions { Versioned: self.versioned(&req.bucket).await, ..Default::default() };
        if !req.content_type.is_empty() {
            opts.UserDefined.insert("content-type".to_string(), req.content_type);
        }
        let put = NewPutObjReader(std::sync::Arc::new(reader));
        self.obj.PutObject(&self.ctx, ObjectRef::new(&req.bucket, &req.key), put, opts).await.map_err(|e| self.err(&e))?;
        Ok(())
    }

    /// delete removes a key, one version, or (recursive) every key below the prefix.
    pub async fn delete(&self, req: &DeleteReq) -> BackendResult<()> {
        if !req.recursive {
            return self.delete_key(&req.bucket, &req.key, &req.version_id).await;
        }
        let list = ListReq { bucket: req.bucket.clone(), prefix: req.key.clone(), recursive: true, versions: false, limit: usize::MAX / 2 };
        for e in self.list(&list).await? {
            self.delete_key(&req.bucket, &e.name, "").await?;
        }
        Ok(())
    }

    async fn delete_key(&self, bucket: &str, key: &str, version_id: &str) -> BackendResult<()> {
        let versioned = version_id.is_empty() && self.versioned(bucket).await;
        let opts = ObjectOptions { VersionID: version_id.to_string(), Versioned: versioned, ..Default::default() };
        self.obj.DeleteObject(&self.ctx, bucket, key, opts).await.map(|_| ()).map_err(|e| self.err(&e))
    }
}

fn push_page(out: &mut Vec<ObjectEntry>, prefixes: &[String], objects: &[ObjectInfo]) {
    out.extend(prefixes.iter().map(|p| prefix_entry(p)));
    out.extend(objects.iter().map(object_entry));
}

type Sender = tokio::sync::mpsc::Sender<std::io::Result<Bytes>>;

/// pump copies the object reader into the channel and always closes the reader.
async fn pump(mut reader: GetObjectReader, tx: Sender) {
    let mut buf = vec![0u8; READ_CHUNK];
    loop {
        match io::Reader::Read(&mut reader, &mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                if tx.send(Ok(Bytes::copy_from_slice(&buf[..n]))).await.is_err() {
                    break;
                }
            }
            Err(e) if io::IsEOF(&e) => break,
            Err(e) => {
                let _ = tx.send(Err(std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))).await;
                break;
            }
        }
    }
    let _ = reader.Close();
}
