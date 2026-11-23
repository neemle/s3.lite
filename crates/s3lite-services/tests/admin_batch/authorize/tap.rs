use s3lite_services::internal::auth;

pub(super) trait Tap: Sized {
    fn tap(self, check: impl FnOnce(&Self)) -> Self {
        check(&self);
        self
    }
}

impl Tap for auth::Credentials {}
