use lode_net::Url;
use lode_net::referrer::referrer_for;

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn r(src: &str, dst: &str) -> Option<String> {
    referrer_for(&u(src), &u(dst)).map(|u| u.to_string())
}

#[test]
fn same_origin_sends_full_url_without_fragment_and_credentials() {
    assert_eq!(
        r("https://a.test/p/q?x=1#frag", "https://a.test/other").as_deref(),
        Some("https://a.test/p/q?x=1")
    );
    assert_eq!(
        r("https://user:pw@a.test/p", "https://a.test/o").as_deref(),
        Some("https://a.test/p")
    );
    assert_eq!(
        r("http://a.test/p", "http://a.test/o").as_deref(),
        Some("http://a.test/p")
    );
}

#[test]
fn cross_origin_sends_origin_only() {
    assert_eq!(
        r("https://a.test/p/q?x=1#f", "https://b.test/").as_deref(),
        Some("https://a.test/")
    );
    // Different port or scheme is cross-origin.
    assert_eq!(
        r("https://a.test/p", "https://a.test:8443/").as_deref(),
        Some("https://a.test/")
    );
    assert_eq!(
        r("http://a.test/p?q", "https://a.test/").as_deref(),
        Some("http://a.test/")
    );
    assert_eq!(
        r("https://u:p@a.test:8443/p?q", "https://b.test/").as_deref(),
        Some("https://a.test:8443/")
    );
}

#[test]
fn downgrade_sends_nothing() {
    assert_eq!(r("https://a.test/p", "http://a.test/p"), None);
    assert_eq!(r("https://a.test/p", "http://b.test/"), None);
    // Loopback http is potentially trustworthy.
    assert_eq!(
        r("https://a.test/p", "http://localhost/").as_deref(),
        Some("https://a.test/")
    );
    // http -> http is fine.
    assert!(r("http://a.test/p", "http://b.test/").is_some());
}

#[test]
fn local_sources_and_targets_send_nothing() {
    for src in ["file:///tmp/p.html", "data:text/html,x", "about:blank"] {
        assert_eq!(r(src, "https://a.test/"), None, "{src}");
    }
    assert_eq!(r("https://a.test/", "data:,x"), None);
    assert_eq!(r("https://a.test/", "file:///x"), None);
}

#[test]
fn long_same_origin_referrer_is_reduced_to_origin() {
    let long = format!("https://a.test/{}", "a".repeat(5000));
    assert_eq!(
        r(&long, "https://a.test/x").as_deref(),
        Some("https://a.test/")
    );
    let ok = format!("https://a.test/{}", "a".repeat(100));
    assert_eq!(r(&ok, "https://a.test/x").as_deref(), Some(ok.as_str()));
}
