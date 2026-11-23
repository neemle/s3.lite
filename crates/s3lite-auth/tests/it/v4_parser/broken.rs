use s3lite_auth::jwt_v4::Claims;

pub(super) struct Broken(pub(super) Vec<u8>);

impl Claims for Broken {
    fn valid(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn to_json(&self) -> anyhow::Result<Vec<u8>> {
        if self.0.is_empty() {
            anyhow::bail!("cannot encode")
        }
        Ok(self.0.clone())
    }
    fn from_json(&mut self, _: &[u8]) -> anyhow::Result<()> {
        Ok(())
    }
}
