//! Virtual-host style requests (`<bucket>.<domain>`): the slice decides on the path of a request, so for the decision the
//! bucket goes in front of the path (s3s resolves the host itself when it answers).
use http::{header, HeaderMap, Uri};

/// The path-style URI of a request whose `Host` is `<bucket>.<domain>` for one of the domains of the deployment.
pub(crate) fn path_style(uri: &Uri, headers: &HeaderMap, domains: &[String]) -> Option<Uri> {
    let host = headers.get(header::HOST)?.to_str().ok()?;
    let host = host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit())).map_or(host, |(name, _)| name);
    let bucket = domains.iter().find_map(|d| host.strip_suffix(d.as_str())?.strip_suffix('.'))?;
    if bucket.is_empty() {
        return None;
    }
    format!("/{bucket}{}", uri.path_and_query()?.as_str()).parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(host: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, host.parse().unwrap());
        h
    }

    #[test]
    fn the_bucket_of_the_host_goes_in_front_of_the_path() {
        let domains = vec!["smoke.s3.local".to_string()];
        let uri: Uri = "/?list-type=2".parse().unwrap();
        let got = path_style(&uri, &headers("b1.smoke.s3.local:9000"), &domains).unwrap();
        assert_eq!(got.to_string(), "/b1/?list-type=2");
        let uri: Uri = "/dir/key".parse().unwrap();
        assert_eq!(path_style(&uri, &headers("b1.smoke.s3.local"), &domains).unwrap().path(), "/b1/dir/key");
    }

    #[test]
    fn other_hosts_are_path_style() {
        let domains = vec!["smoke.s3.local".to_string()];
        let uri: Uri = "/b/k".parse().unwrap();
        assert!(path_style(&uri, &headers("localhost:9000"), &domains).is_none());
        assert!(path_style(&uri, &headers("smoke.s3.local"), &domains).is_none());
        assert!(path_style(&uri, &headers("b1.smoke.s3.local"), &[]).is_none());
    }
}
