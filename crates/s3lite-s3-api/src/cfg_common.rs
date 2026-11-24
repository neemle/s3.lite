//! The steps the bucket configuration operations (policy, lifecycle, encryption, object lock, replication,
//! notification, CORS) have in common: the bucket check, the bridge between the s3s DTOs and the XML our config
//! parsers and stores speak, and the site replication hook.
//!
//! s3s hands an operation the typed DTO, not the request XML. A request DTO is written back to XML with `s3s::xml` and
//! fed to the parser the old handler used (`to_xml`), so every validation rule stays where it was; a stored config is
//! marshalled by our code and read into the DTO of the answer (`from_stored_xml`).
use crate::ctx::Cx;
use crate::errors::from_api;
use base64::Engine as _;
use quick_xml::events::Event;
use quick_xml::{Reader, Writer};
use s3lite_ports::cmd::object_api_interface::BucketOptions;
use s3lite_services::cmd::{ErrorCodeMapExt, repl_log_if};
use s3lite_services::admin_types::SRBucketMeta;
use s3lite_types::reloc::api_errors::{APIError, ERR_MALFORMED_XML, ERROR_CODES};
use s3s::xml::{Deserialize, Deserializer, Serialize, Serializer};
use s3s::{S3Error, S3Result};

impl Cx {
    /// The bucket must exist: the first step after the authorization of every config operation.
    pub(crate) async fn require_bucket(&self, bucket: &str) -> S3Result<()> {
        self.objects
            .get_bucket_info(&self.ctx, bucket, BucketOptions::default())
            .await
            .map(drop)
            .map_err(|error| self.fail(&error))
    }

    /// The site replication hook of a changed bucket configuration; a failure is logged, the request still succeeds.
    pub(crate) async fn site_hook(&self, metadata: SRBucketMeta) {
        repl_log_if(&self.ctx, self.state.repl.site_replication_sys.bucket_meta_hook(metadata).await, &[]);
    }
}

/// An API error of the table with a code and a description of its own (the code travels as a string to the client).
pub(crate) fn api_error(
    base: s3lite_types::reloc::api_errors::APIErrorCode,
    code: Option<&str>,
    description: String,
) -> S3Error {
    let mut api: APIError = ERROR_CODES.to_api_err(base);
    if let Some(code) = code {
        api.code = code.to_string();
    }
    api.description = description;
    from_api(api)
}

/// `MalformedXML` (400) with the reason of the failure as its description.
pub(crate) fn malformed(reason: &str) -> S3Error {
    api_error(ERR_MALFORMED_XML, None, reason.to_string())
}

/// The request DTO as the XML document the old parser of this configuration reads.
pub(crate) fn to_xml<T: Serialize>(dto: &T) -> Vec<u8> {
    let mut out = Vec::new();
    // a document that was read from a request is written to memory: nothing in it can fail to be written
    dto.serialize(&mut Serializer::new(&mut out)).expect("a document is written to memory");
    out
}

/// The XML of a configuration that is stored or answered (the configuration types never fail to be written).
pub(crate) fn marshaled<T: serde::Serialize + ?Sized>(value: &T) -> Vec<u8> {
    s3lite_xmlio::marshal(value).expect("a configuration is written as XML")
}

/// The DTO of an answer from the XML of a stored configuration. The elements of `ours` belong to our extensions of the
/// configuration (not part of the S3 documents s3s knows): they are left out of the answer.
pub(crate) fn from_stored_xml<T>(xml: &[u8], ours: &[&str]) -> S3Result<T>
where
    T: for<'x> Deserialize<'x>,
{
    let clean = drop_elements(xml, ours).map_err(|error| internal(&error))?;
    let mut de = Deserializer::new(&clean);
    let value = T::deserialize(&mut de).map_err(|error| internal(&error.to_string()))?;
    de.expect_eof().map_err(|error| internal(&error.to_string()))?;
    Ok(value)
}

fn internal(reason: &str) -> S3Error {
    S3Error::with_message(
        s3s::S3ErrorCode::InternalError,
        format!("stored configuration is not readable: {reason}"),
    )
}

/// The document without the named elements (and everything inside them), the xml declaration and comments.
fn drop_elements(xml: &[u8], names: &[&str]) -> Result<Vec<u8>, String> {
    let mut reader = Reader::from_reader(xml);
    let mut writer = Writer::new(Vec::new());
    let mut depth = 0usize; // > 0: inside a dropped element
    loop {
        let event = reader.read_event().map_err(|error| error.to_string())?;
        match &event {
            Event::Eof => break,
            Event::Decl(_) | Event::Comment(_) => continue,
            Event::Start(element) if depth > 0 || skipped(element.local_name().as_ref(), names) => depth += 1,
            Event::Empty(element) if depth == 0 && skipped(element.local_name().as_ref(), names) => {}
            Event::End(_) if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            _ => writer.write_event(event.borrow()).expect("an event is written to memory"),
        }
    }
    Ok(writer.into_inner())
}

fn skipped(name: &str, names: &[&str]) -> bool {
    names.contains(&name)
}

pub(crate) fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[cfg(test)]
mod tests;
