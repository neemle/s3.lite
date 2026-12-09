use super::*;

pub(crate) struct FailedBody;

impl tokio::io::AsyncRead for FailedBody {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        _: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Err(std::io::Error::other("object read failed")))
    }
}

/// The bucket policy system of the double. The caller a test builds carries no credential, so every access check a
/// handler makes inside its body is answered by the bucket policy of the process state: this answers it with one
/// verdict and records the action it was asked about, so an authorized handler can be driven without the IAM system.
pub(crate) struct ScriptPolicy {
    /// The checks this system was asked about, shared so a test can read it after the handler took the double.
    pub(crate) calls: Arc<Mutex<Vec<String>>>,
    /// The verdict every access check gets.
    pub(crate) allow: bool,
    /// When set, the verdict is per action: only these actions get `allow`, every other check gets the opposite.
    pub(crate) only: Option<Vec<policy::Action>>,
    /// The document `get_value` answers; when unset the policy system holds no policy for the bucket.
    pub(crate) document: Option<policy::BucketPolicy>,
}

impl Default for ScriptPolicy {
    fn default() -> Self {
        ScriptPolicy { calls: Arc::new(Mutex::new(Vec::new())), allow: true, only: None, document: None }
    }
}

impl HubAny for ScriptPolicy {
    fn hub_as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn hub_into_any_arc(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self
    }
}

#[async_trait]
impl BucketPolicyQueries for ScriptPolicy {
    async fn get_value(&self, bucket: &str) -> Result<Arc<policy::BucketPolicy>> {
        self.calls.lock().push(format!("get_value {bucket}"));
        self.document.clone().map(Arc::new).ok_or_else(|| anyhow!("not scripted: bucket policy"))
    }
    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        self.calls.lock().push(format!("is_allowed {} {}", args.action, args.bucket_name));
        match self.only.as_ref() {
            Some(actions) => actions.contains(&args.action),
            None => self.allow,
        }
    }
}
