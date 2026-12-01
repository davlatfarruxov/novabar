//! HTTPS GET on behalf of a sandboxed plugin. The widget adapter fills
//! `hosts` from the plugin's manifest (the plugin itself cannot change it);
//! the URL is checked against it again here before any request is made.

use novabar_core::DataError;
use url::Url;

use crate::Http;

pub fn check(params: &serde_json::Value) -> Result<Url, DataError> {
    let url = params.get("url").and_then(|v| v.as_str()).ok_or_else(|| DataError::NotConfigured("no URL".into()))?;
    let hosts: Vec<&str> =
        params.get("hosts").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|h| h.as_str()).collect()).unwrap_or_default();
    let u = crate::validate_endpoint(url, false).map_err(|e| DataError::NotConfigured(e.to_string()))?;
    let allowed = u.port().is_none() && u.host_str().is_some_and(|h| hosts.contains(&h));
    if !allowed {
        return Err(DataError::NotConfigured("host not permitted for this plugin".into()));
    }
    Ok(u)
}

pub async fn fetch(http: &Http, params: &serde_json::Value) -> Result<serde_json::Value, DataError> {
    let url = check(params)?;
    http.get_json(url, &[("accept", "application/json")]).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_listed_https_hosts() {
        let p = |url: &str| json!({"url": url, "hosts": ["api.example.com"]});
        assert!(check(&p("https://api.example.com/v1/x?y=1")).is_ok());
        assert!(check(&p("https://evil.com/")).is_err());
        assert!(check(&p("http://api.example.com/")).is_err());
        assert!(check(&p("https://api.example.com:444/")).is_err());
        assert!(check(&p("https://user:pw@api.example.com/")).is_err());
        assert!(check(&p("https://api.example.com.evil.com/")).is_err());
        assert!(check(&json!({"url": "https://api.example.com/"})).is_err(), "no hosts, no access");
    }
}
