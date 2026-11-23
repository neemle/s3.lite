use s3lite_urlkit as url;
use crate::prelude::Result;
use crate::cmd::endpoint_ellipses::EllipsesNode;
use crate::cmd::endpoint_ellipses::EndpointsListExt;

pub(crate) type EndpointsList = Vec<EllipsesNode>;

impl EndpointsListExt for EndpointsList {
    fn add(&mut self, arg: &str) -> Result<()> {
        let url = url::parse_text(arg)?;
        let mut found = false;
        let list = self;
        for i in 0..list.len() {
            if list[i].node_name == url.host {
                list[i].disks.push(url.string());
                found = true;
                break;
            }
        }
        if !found {
            list.push(EllipsesNode { node_name: url.host.clone(), disks: vec![url.string()] });
        }
        Ok(())
    }
}
