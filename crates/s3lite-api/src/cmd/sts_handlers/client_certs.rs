
/// The certificates a client sent: its leaf certificates (DER and summary) and its intermediate CA certificates (DER).
pub(super) struct ClientCerts {
    pub(super) leaves: Vec<(Vec<u8>, s3lite_tlskit::CertSummary)>,
    pub(super) intermediates: Vec<Vec<u8>>,
}
