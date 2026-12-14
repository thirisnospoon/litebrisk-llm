use reqwest::Url;

/// Where requests may start and where redirects may lead.
#[derive(Debug, Clone)]
pub struct Hosts {
    start: &'static [&'static str],
    redirect_suffixes: &'static [&'static str],
    https_only: bool,
    /// The one host a token is sent to (ADR 0013), never a host it redirects to.
    token_host: Option<&'static str>,
}

impl Hosts {
    /// The services the app uses (ADR 0007).
    pub const APP: Hosts = Hosts {
        start: &["github.com", "huggingface.co"],
        redirect_suffixes: &[".githubusercontent.com", ".huggingface.co", ".hf.co"],
        https_only: true,
        token_host: Some("huggingface.co"),
    };

    /// Plain HTTP on the loopback address, for tests against a local server.
    pub const LOCAL_TEST: Hosts = Hosts {
        start: &["127.0.0.1"],
        redirect_suffixes: &[],
        https_only: false,
        token_host: Some("127.0.0.1"),
    };

    pub(crate) fn may_start_at(&self, url: &Url) -> bool {
        self.scheme_ok(url) && url.host_str().is_some_and(|h| self.start.contains(&h))
    }

    pub(crate) fn may_redirect_to(&self, url: &Url) -> bool {
        self.may_start_at(url)
            || (self.scheme_ok(url)
                && url.port().is_none()
                && url.host_str().is_some_and(|h| {
                    self.redirect_suffixes
                        .iter()
                        .any(|suffix| h.ends_with(suffix) && h.len() > suffix.len())
                }))
    }

    /// Whether a request to `url` carries the token.
    pub(crate) fn takes_token(&self, url: &Url) -> bool {
        self.may_start_at(url) && url.host_str().is_some() && url.host_str() == self.token_host
    }

    fn scheme_ok(&self, url: &Url) -> bool {
        url.scheme() == "https" || (!self.https_only && url.scheme() == "http")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn requests_start_only_at_known_hosts_over_https() {
        let h = Hosts::APP;
        assert!(h.may_start_at(&url("https://github.com/ggml-org/llama.cpp")));
        assert!(h.may_start_at(&url(
            "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/x/f.gguf"
        )));
        assert!(!h.may_start_at(&url("https://cas-bridge.xethub.hf.co/x")));
        assert!(!h.may_start_at(&url("http://github.com/x")));
        assert!(!h.may_start_at(&url("https://github.com.evil.example/x")));
        assert!(!h.may_start_at(&url("https://objects.githubusercontent.com/x")));
        assert!(!h.may_start_at(&url("https://127.0.0.1/x")));
    }

    #[test]
    fn only_hugging_face_itself_gets_the_token() {
        let h = Hosts::APP;
        assert!(h.takes_token(&url("https://huggingface.co/api/whoami-v2")));
        assert!(!h.takes_token(&url("http://huggingface.co/api/whoami-v2")));
        assert!(!h.takes_token(&url("https://cas-bridge.xethub.hf.co/x")));
        assert!(!h.takes_token(&url("https://cdn-lfs.huggingface.co/x")));
        assert!(!h.takes_token(&url("https://github.com/x")));
        assert!(!h.takes_token(&url("https://huggingface.co.evil.example/x")));
    }

    #[test]
    fn redirects_stay_on_download_hosts() {
        let h = Hosts::APP;
        assert!(h.may_redirect_to(&url(
            "https://release-assets.githubusercontent.com/github-production-release-asset/1"
        )));
        assert!(h.may_redirect_to(&url("https://cas-bridge.xethub.hf.co/x")));
        assert!(!h.may_redirect_to(&url("https://githubusercontent.com.evil.example/x")));
        assert!(!h.may_redirect_to(&url("https://evilgithubusercontent.com/x")));
        assert!(!h.may_redirect_to(&url("http://objects.githubusercontent.com/x")));
        assert!(!h.may_redirect_to(&url("https://objects.githubusercontent.com:8443/x")));
        assert!(!h.may_redirect_to(&url("https://localhost/x")));
    }
}
