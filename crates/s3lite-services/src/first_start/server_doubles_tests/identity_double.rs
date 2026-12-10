use super::*;

/// An identity store with the access keys it was given; the service accounts made through it are recorded.
#[derive(Default)]
pub(in super::super) struct StubIdentities {
    pub(in super::super) keys: Mutex<HashMap<String, UserIdentity>>,
    /// The lookup fails (the refresh from storage failed and the key is not cached).
    pub(in super::super) lookup_error: bool,
    /// The creation of a service account fails.
    pub(in super::super) create_error: bool,
    /// The access keys looked up and the service accounts created: (parent, options).
    pub(in super::super) lookups: Mutex<Vec<String>>,
    pub(in super::super) created: Mutex<Vec<(String, NewServiceAccountOpts)>>,
}

#[async_trait]
impl CredentialLookup for StubIdentities {
    async fn check_key(&self, ctx: &Ctx, access_key: &str) -> Result<(UserIdentity, bool)> {
        self.lookups.lock().unwrap().push(access_key.to_string());
        if self.lookup_error {
            return Err(anyhow!("iam is not initialized"));
        }
        Ok(match self.keys.lock().unwrap().get(access_key) {
            Some(user) => (user.clone(), user.credentials.is_valid()),
            None => (UserIdentity::default(), false),
        })
    }
    async fn get_user(&self, ctx: &Ctx, access_key: &str) -> (UserIdentity, bool) {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn identity_record(&self, access_key: &str) -> Result<(UserIdentity, bool)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn is_temp_user(&self, name: &str) -> Result<(bool, String)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
    fn is_service_account(&self, name: &str) -> Result<(bool, String)> {
        unreachable!("the bootstrap looks a key up with check_key")
    }
}

#[async_trait]
impl ServiceAccountAdministration for StubIdentities {
    async fn new_service_account(&self, ctx: &Ctx, parent_user: &str, groups: Vec<String>, options: NewServiceAccountOpts) -> Result<(auth::Credentials, Timestamp)> {
        if self.create_error {
            return Err(anyhow!("the identity store is read only"));
        }
        self.created.lock().unwrap().push((parent_user.to_string(), options));
        Ok((auth::Credentials::default(), Timestamp::now()))
    }
    async fn update_service_account(&self, ctx: &Ctx, access_key: &str, options: UpdateServiceAccountOpts) -> Result<Timestamp> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn delete_service_account(&self, ctx: &Ctx, access_key: &str, notify_peers: bool) -> Result<()> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn get_service_account(&self, ctx: &Ctx, access_key: &str) -> Result<(auth::Credentials, Option<policy::Policy>)> {
        unreachable!("the bootstrap only creates service accounts")
    }
    async fn list_service_accounts(&self, ctx: &Ctx, access_key: &str) -> Result<Vec<auth::Credentials>> {
        unreachable!("the bootstrap only creates service accounts")
    }
}
