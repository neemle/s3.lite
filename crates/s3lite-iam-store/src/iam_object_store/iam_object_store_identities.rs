use crate::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use crate::domain::kernel::pathx;
use crate::iam_object_store::iam_config::{absent_as, absent_when_stale, iam_users_prefix, list_iam_config_items};

impl IAMObjectStore {
    pub async fn load_secret_key(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> Result<String> {
        let mut identity = UserIdentity::default();
        self.load_iam_config(ctx, &mut identity, &get_user_identity_path(user, user_type)).await.map_err(|err| absent_as(err, IamError::NoSuchUser))?;
        if identity.deleted {
            return Err(anyhow::Error::new(IamError::NoSuchUser));
        }
        Ok(identity.credentials.secret_key.clone())
    }

    pub async fn load_user_identity(&self, ctx: &Ctx, user: &str, user_type: IAMUserType) -> (UserIdentity, Result<()>) {
        let path = get_user_identity_path(user, user_type);
        let mut identity = UserIdentity::default();
        if let Err(err) = self.load_iam_config(ctx, &mut identity, &path).await {
            return (identity, Err(absent_as(err, IamError::NoSuchUser)));
        }

        if identity.deleted {
            if user_type == STS_USER && !identity.expires_at.is_zero() && utc_now().is_after(&identity.expires_at) {
                best_effort_iam_expiration(&self.auth, ctx, self, &path).await;
            }
            return (UserIdentity::default(), Err(anyhow::Error::new(IamError::NoSuchUser)));
        }

        if identity.credentials.is_expired() {
            best_effort_iam_expiration(&self.auth, ctx, self, &path).await;
            return (identity, Err(anyhow::Error::new(IamError::NoSuchUser)));
        }

        match self.complete_identity(ctx, user, &mut identity).await {
            Ok(()) => (identity, Ok(())),
            Err(err) => (UserIdentity::default(), Err(err)),
        }
    }

    // Fills in what the stored record leaves out (the access key, the token's claims, the description) and checks the
    // revision of the parent.
    pub(super) async fn complete_identity(&self, ctx: &Ctx, user: &str, identity: &mut UserIdentity) -> Result<()> {
        if identity.credentials.access_key.is_empty() {
            identity.credentials.access_key = user.to_string();
        }

        if !identity.credentials.session_token.is_empty() {
            let Ok(jwt_claims) = extract_jwt_claims(&self.auth, identity) else {
                // During startup the site signing key may not be available yet.
                // Reject this load without deleting a credential that has not expired.
                return Err(anyhow::Error::new(IamError::NoSuchUser));
            };
            identity.credentials.claims = jwt_claims.map().into_iter().collect();
        }
        check_iam_parent_revision(&self.auth, ctx, self, &identity.credentials).await.map_err(absent_when_stale)?;

        if identity.credentials.description.is_empty() {
            identity.credentials.description = identity.credentials.comment.clone();
        }
        Ok(())
    }

    // NOTE(port): errgroup.WithNErrs + g.Go(closure, index) replaced with join_all over the per-index futures.
    pub async fn load_user_concurrent(&self, ctx: &Ctx, user_type: IAMUserType, users: &[String]) -> (Vec<UserIdentity>, Result<()>) {
        let mut user_identities: Vec<UserIdentity> = vec![UserIdentity::default(); users.len()];

        let results = futures::future::join_all((0..users.len()).map(|index| async move {
            let user_name = pathx::dir(&users[index]);
            let (user, err) = self.load_user_identity(ctx, &user_name, user_type).await;
            if let Err(err) = err
                && !s3lite_errkit::has(&err, &IamError::NoSuchUser) {
                    return (index, user, Some(err.context(format!("unable to load the user `{user_name}`"))));
                }
            (index, user, None)
        })).await;
        let mut errs: Vec<Option<Error>> = Vec::new();
        for (index, user, err) in results {
            if err.is_none() {
                user_identities[index] = user;
            }
            errs.push(err);
        }

        let err = s3lite_errkit::ErrorSet::join(errs);
        (user_identities, err.map_or(Ok(()), Err))
    }

    pub async fn load_user(&self, ctx: &Ctx, user: &str, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        let (identity, error) = self.load_user_identity(ctx, user, user_type).await;
        error?;
        map.insert(user.to_string(), identity);
        Ok(())
    }

    pub async fn load_users(&self, ctx: &Ctx, user_type: IAMUserType, map: &mut HashMap<String, UserIdentity>) -> Result<()> {
        let ctx = with_iam_expiration_cleanup(ctx);
        let base_prefix = iam_users_prefix(user_type);

        let ctx = ctx.child();
        let _cancel = scopeguard::guard((), |_| ctx.cancel());
        let mut items = list_iam_config_items(&ctx, self.obj_api.clone().unwrap(), base_prefix);
        while let Some(item) = items.recv().await {
            if let Some(error) = item.err {
                return Err(error);
            }

            let user_name = pathx::dir(&item.item);
            if let Err(error) = self.load_user(&ctx, &user_name, user_type, map).await
                && !s3lite_errkit::has(&error, &IamError::NoSuchUser) { // err != IamError::NoSuchUser
                    return Err(error);
                }
        }
        Ok(())
    }
}
