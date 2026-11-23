use crate::tests::remote::Tier;
use crate::tests::Req;
use http::StatusCode;

pub(super) const RESTORE_ONE_DAY: &str = "<RestoreRequest><Days>1</Days></RestoreRequest>";

pub(super) const TRANSITION_NOW: &str = "<LifecycleConfiguration><Rule><ID>cold</ID><Status>Enabled</Status><Filter><Prefix>cold/</Prefix></Filter><Transition><Days>0</Days><StorageClass>COLD</StorageClass></Transition></Rule></LifecycleConfiguration>";
