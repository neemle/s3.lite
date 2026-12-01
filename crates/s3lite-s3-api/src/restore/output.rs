use crate::access::Caller;
use crate::ctx::{Cx, Prepared};
use crate::frames::FrameDecoder;
use crate::write::Write;
use anyhow::{Result, ensure};
use http::{HeaderMap, HeaderName, HeaderValue, Method, Uri};
use parking_lot::Mutex;
use s3lite_kernel::domain::kernel::objnames::is_valid_object_prefix;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_services::cmd::{ReqHead, is_max_object_size};
use s3lite_services::internal::{logger, s3select};
use s3lite_services::pkg::policy;
use s3lite_types::reloc::api_errors::{ERR_INVALID_ARGUMENT, ERR_INVALID_OBJECT_NAME};
use s3lite_types::reloc::ilm::S3Location;
use s3lite_types::reloc::misc::must_get_uuid;
use s3s::dto::{PutObjectInput, SelectObjectContentEvent, StreamingBlob};
use s3s::{S3Request, S3Result};
use std::fs::{File, OpenOptions};
use std::io::{self, Seek};
use std::path::Path;
#[cfg(not(unix))]
use std::path::PathBuf;
use std::sync::Arc;
use tokio_util::io::ReaderStream;

pub(super) struct Destination(S3Request<PutObjectInput>);

impl Destination {
    pub(super) async fn prepare(context: &Cx, location: &S3Location) -> S3Result<Self> {
        if !is_valid_object_prefix(&location.prefix) {
            return Err(context.deny(ERR_INVALID_OBJECT_NAME));
        }
        let bucket = &location.bucket_name;
        let key = path_join(&[location.prefix.trim_start_matches('/'), &must_get_uuid()]);
        let source = &context.head;
        let mut auth_query = s3lite_urlkit::Values::new();
        for name in ["AWSAccessKeyId", "X-Amz-Credential", "X-Amz-Date"] {
            if let Some(values) = source.form().get(name) {
                auth_query.insert(name.into(), values.clone());
            }
        }
        let url = s3lite_urlkit::URL {
            path: format!("/{bucket}/{key}"),
            raw_query: auth_query.encode_value(),
            ..Default::default()
        };
        let uri: Uri = url.string().parse().map_err(|_| context.deny(ERR_INVALID_ARGUMENT))?;
        let headers = destination_headers(context, location)?;
        let mut head = ReqHead::new(&Method::PUT, &uri, &headers, &source.remote_addr, source.secure)
            .with_source_trust(Arc::new(source.source().trust.clone()));
        head.host.clone_from(&source.host);
        let mut info = (*context.info()).clone();
        let caller = Caller {
            cred: info.cred.get(),
            owner: info.owner.get(),
        };
        info.api = "PutObject".into();
        info.set_bucket_name(bucket.clone());
        info.set_object_name(key.clone());
        info.set_version_id(String::new());
        let ctx = logger::set_req_info(&context.ctx, info);
        let mut extensions = http::Extensions::new();
        extensions.insert(caller);
        extensions.insert(Prepared {
            ctx,
            head: Arc::new(head),
            state: context.state,
            host: context.host,
        });
        let request = S3Request {
            input: PutObjectInput {
                bucket: bucket.clone(),
                key,
                ..Default::default()
            },
            method: Method::PUT,
            uri,
            headers,
            extensions,
            credentials: None,
            region: None,
            service: None,
            trailing_headers: None,
        };
        let writer = Write::open(&request, &request.input.bucket, &request.input.key);
        let tags = location.tagging.as_ref().map(|tags| tags.string());
        writer.allowed(policy::PUT_OBJECT_ACTION, tags.as_deref()).await?;
        Ok(Destination(request))
    }

    pub(super) fn path(&self) -> String {
        format!("{}/{}", self.0.input.bucket, self.0.input.key)
    }

    pub(super) async fn store(mut self, records: SelectRecords) -> Result<()> {
        let (file, size) = s3lite_rt::blocking(|| records.upload())?;
        self.0.input.content_length = Some(size);
        self.0.input.body = Some(StreamingBlob::wrap(ReaderStream::new(tokio::fs::File::from_std(file))));
        crate::put::put_object(self.0).await?;
        Ok(())
    }
}

fn destination_headers(context: &Cx, location: &S3Location) -> S3Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    // Preserve the authentication and connection facts that the destination object's policy can use.
    for name in [
        "authorization",
        "host",
        "user-agent",
        "referer",
        "forwarded",
        "x-forwarded-for",
        "x-real-ip",
    ] {
        for value in context.head.headers.get_all(name) {
            headers.append(name, value.clone());
        }
    }
    // The caller validates the request through s3lite-ilm's RestoreObjectRequestValidate, which accepts only AES256.
    headers.insert("x-amz-server-side-encryption", HeaderValue::from_static("AES256"));
    if let Some(tags) = &location.tagging {
        // Tag encoding is a URL query string, which is safe as a header value.
        headers.insert("x-amz-tagging", crate::sure::sure(HeaderValue::from_str(&tags.string())));
    }
    let mut insert = |name: &str, value: &str| -> S3Result<()> {
        let invalid = |_| context.deny(ERR_INVALID_ARGUMENT);
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(invalid)?;
        let value = HeaderValue::from_str(value).map_err(|_| context.deny(ERR_INVALID_ARGUMENT))?;
        headers.insert(name, value);
        Ok(())
    };
    if !location.storage_class.is_empty() {
        insert("x-amz-storage-class", &location.storage_class)?;
    }
    for entry in &location.user_metadata {
        insert(&format!("x-amz-meta-{}", entry.name), &entry.value)?;
    }
    Ok(headers)
}

/// The result may be larger than memory. Stage it before writing through PutObject, which needs the exact length.
pub(super) struct SelectRecords(Arc<Mutex<Spool>>);

struct Spool {
    file: Box<dyn SpoolFile>,
    #[cfg(not(unix))]
    _path: SpoolPath,
    frames: FrameDecoder,
    size: i64,
    complete: bool,
}

trait SpoolFile: io::Write + Seek + Send {
    fn clone_for_upload(&self) -> io::Result<File>;
}

impl SpoolFile for File {
    fn clone_for_upload(&self) -> io::Result<File> {
        self.try_clone()
    }
}

#[cfg(not(unix))]
struct SpoolPath(PathBuf);

#[cfg(not(unix))]
impl Drop for SpoolPath {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl SelectRecords {
    pub(super) fn new(directory: &Path) -> io::Result<Self> {
        let path = directory.join(format!("s3lite-select-{}", must_get_uuid()));
        let file = s3lite_rt::blocking(|| open_spool(
            &path,
            #[cfg(unix)]
            |path| std::fs::remove_file(path),
        ))?;
        Ok(Self(Arc::new(Mutex::new(Spool {
            file: Box::new(file),
            #[cfg(not(unix))]
            _path: SpoolPath(path),
            frames: FrameDecoder::default(),
            size: 0,
            complete: false,
        }))))
    }

    pub(super) fn sink(&self) -> Arc<Mutex<s3select::ResponseSink>> {
        Arc::new(Mutex::new(Box::new(Self(self.0.clone()))))
    }

    fn upload(&self) -> Result<(File, i64)> {
        let mut spool = self.0.lock();
        ensure!(spool.complete, "SELECT restore did not finish writing records");
        spool.file.rewind()?;
        Ok((spool.file.clone_for_upload()?, spool.size))
    }
}

fn open_spool(path: &Path, #[cfg(unix)] unlink: fn(&Path) -> io::Result<()>) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    // The staging data is reachable only through the open file on Unix.
    #[cfg(unix)]
    unlink(path)?;
    Ok(file)
}

impl io::Write for SelectRecords {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut spool = self.0.lock();
        for event in spool.frames.push(bytes) {
            match event.map_err(io::Error::other)? {
                SelectObjectContentEvent::Records(record) => {
                    let payload = record.payload.unwrap_or_default();
                    let size = spool.size + payload.len() as i64;
                    if is_max_object_size(size) {
                        return Err(io::Error::other("SELECT restore result exceeds the object size limit"));
                    }
                    s3lite_rt::blocking(|| spool.file.write_all(&payload))?;
                    spool.size = size;
                }
                SelectObjectContentEvent::End(_) => spool.complete = true,
                _ => {}
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
