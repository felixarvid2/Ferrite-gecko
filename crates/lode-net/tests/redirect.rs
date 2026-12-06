use lode_net::redirect::{
    FetchLimits, FinalResponse, HopDecision, PolicyContext, RedirectHop, fetch_with_redirects,
};
use lode_net::{
    BlockReason, CancelToken, Destination, FetchError, FetchRequest, Initiator, Method,
    MockFetcher, Url,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn limits() -> FetchLimits {
    FetchLimits::new(1024, CancelToken::new())
}

fn get(
    m: &MockFetcher,
    url: &str,
    dest: Destination,
    ctx: PolicyContext<'_>,
) -> Result<FinalResponse, FetchError> {
    fetch_with_redirects(
        m,
        FetchRequest::new(u(url), dest),
        ctx,
        &mut |_: &RedirectHop<'_>| HopDecision::Follow,
        &limits(),
    )
}

fn emb() -> PolicyContext<'static> {
    PolicyContext::new(Initiator::Embedder)
}

#[test]
fn follows_a_chain_and_records_it() {
    let m = MockFetcher::new();
    m.respond("https://a.test/1", 301, &[("Location", "/2")], b"")
        .respond(
            "https://a.test/2",
            302,
            &[("Location", "https://b.test/3?x=1")],
            b"",
        )
        .respond(
            "https://b.test/3?x=1",
            200,
            &[("Content-Type", "text/html")],
            b"hello",
        );
    let mut fin = get(&m, "https://a.test/1", Destination::Document, emb()).unwrap();
    assert_eq!(fin.url, u("https://b.test/3?x=1"));
    assert_eq!(
        fin.chain,
        vec![u("https://a.test/1"), u("https://a.test/2")]
    );
    assert!(fin.redirected());
    assert_eq!(fin.content_type(), Some("text/html"));
    assert_eq!(fin.read_body().unwrap(), b"hello");
    assert_eq!(m.calls().len(), 3);
}

#[test]
fn no_redirect_means_empty_chain() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 404, &[], b"nope");
    let fin = get(&m, "https://a.test/", Destination::Document, emb()).unwrap();
    assert_eq!(fin.response.status, 404);
    assert!(!fin.redirected());
}

#[test]
fn relative_location_forms_resolve_against_current_url() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/d/e/start",
        307,
        &[("Location", "../x?q")],
        b"",
    )
    .respond(
        "https://a.test/d/x?q",
        308,
        &[("Location", "//c.test/y")],
        b"",
    )
    .respond("https://c.test/y", 200, &[], b"");
    let fin = get(&m, "https://a.test/d/e/start", Destination::Document, emb()).unwrap();
    assert_eq!(fin.url, u("https://c.test/y"));
}

#[test]
fn all_redirect_statuses_are_followed_and_the_method_stays_get() {
    // 303 turns other methods into GET; GET is the only method here.
    for status in [301, 302, 303, 307, 308] {
        let m = MockFetcher::new();
        m.respond("https://a.test/", status, &[("Location", "/b")], b"")
            .respond("https://a.test/b", 200, &[], b"");
        let fin = get(&m, "https://a.test/", Destination::Document, emb()).unwrap();
        assert_eq!(fin.url, u("https://a.test/b"), "status {status}");
        assert!(
            m.calls().iter().all(|c| c.method == Method::Get),
            "status {status}"
        );
    }
}

#[test]
fn status_300_304_305_are_not_redirects() {
    for status in [300, 304, 305] {
        let m = MockFetcher::new();
        m.respond("https://a.test/", status, &[("Location", "/b")], b"");
        let fin = get(&m, "https://a.test/", Destination::Document, emb()).unwrap();
        assert_eq!(fin.response.status, status);
        assert!(!fin.redirected());
    }
}

#[test]
fn fragment_is_inherited_unless_location_has_one() {
    let m = MockFetcher::new();
    m.respond("https://a.test/a", 302, &[("Location", "/b")], b"")
        .respond("https://a.test/b", 302, &[("Location", "/c#own")], b"")
        .respond("https://a.test/c", 200, &[], b"");
    let fin = get(&m, "https://a.test/a#frag", Destination::Document, emb()).unwrap();
    assert_eq!(fin.url, u("https://a.test/c#own"));
    assert_eq!(fin.chain[1], u("https://a.test/b#frag"));

    let m2 = MockFetcher::new();
    m2.respond("https://a.test/a", 302, &[("Location", "/b")], b"")
        .respond("https://a.test/b", 200, &[], b"");
    let fin = get(&m2, "https://a.test/a#frag", Destination::Document, emb()).unwrap();
    assert_eq!(fin.url, u("https://a.test/b#frag"));
}

#[test]
fn missing_empty_or_invalid_location_is_an_error() {
    let cases: [&[(&str, &str)]; 4] = [
        &[],
        &[("Location", "")],
        &[("Location", "   ")],
        &[("Location", "http://[bad")],
    ];
    for headers in cases {
        let m = MockFetcher::new();
        m.respond("https://a.test/", 302, headers, b"");
        let err = get(&m, "https://a.test/", Destination::Document, emb()).unwrap_err();
        assert!(
            matches!(err, FetchError::BadRedirect(_)),
            "{headers:?}: {err:?}"
        );
    }
}

#[test]
fn redirect_to_file_is_denied() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/",
        302,
        &[("Location", "file:///etc/passwd")],
        b"",
    )
    .respond("file:///etc/passwd", 200, &[], b"secret");
    // Even for the embedder: a redirect may only lead to http(s).
    let err = get(&m, "https://a.test/", Destination::Document, emb()).unwrap_err();
    assert_eq!(err, FetchError::Blocked(BlockReason::FileAccess));
    let doc = u("https://a.test/page");
    let err = get(
        &m,
        "https://a.test/",
        Destination::Image,
        PolicyContext::new(Initiator::Document(&doc)),
    )
    .unwrap_err();
    assert_eq!(err, FetchError::Blocked(BlockReason::FileAccess));
    // The file URL was never requested.
    assert!(m.calls().iter().all(|c| c.url.scheme() != "file"));
}

#[test]
fn redirect_to_other_schemes_and_bad_ports_is_denied() {
    for (loc, reason) in [
        ("data:text/html,hi", BlockReason::UnsupportedScheme),
        ("javascript:alert(1)", BlockReason::UnsupportedScheme),
        ("ftp://a.test/x", BlockReason::UnsupportedScheme),
        ("http://a.test:25/", BlockReason::BadPort),
    ] {
        let m = MockFetcher::new();
        m.respond("https://a.test/", 302, &[("Location", loc)], b"");
        let err = get(&m, "https://a.test/", Destination::Document, emb()).unwrap_err();
        assert_eq!(err, FetchError::Blocked(reason), "{loc}");
    }
}

#[test]
fn image_redirect_http_is_upgraded_on_https_page() {
    let m = MockFetcher::new();
    m.respond(
        "https://img.test/a.png",
        302,
        &[("Location", "http://cdn.test/b.png")],
        b"",
    )
    .respond(
        "https://cdn.test/b.png",
        200,
        &[("Content-Type", "image/png")],
        b"png",
    );
    let page = u("https://page.test/");
    let mut seen = Vec::new();
    let fin = fetch_with_redirects(
        &m,
        FetchRequest::new(u("https://img.test/a.png"), Destination::Image),
        PolicyContext::new(Initiator::Document(&page)),
        &mut |h: &RedirectHop<'_>| {
            seen.push((h.from.to_string(), h.to.to_string(), h.hop));
            HopDecision::Follow
        },
        &limits(),
    )
    .unwrap();
    assert_eq!(fin.url, u("https://cdn.test/b.png"));
    // The hook saw the upgraded target; the plain-http URL was never requested.
    assert_eq!(
        seen,
        vec![(
            "https://img.test/a.png".to_string(),
            "https://cdn.test/b.png".to_string(),
            1
        )]
    );
    assert!(m.calls().iter().all(|c| c.url.scheme() == "https"));
}

#[test]
fn failed_upgrade_does_not_fall_back_to_http() {
    let m = MockFetcher::new();
    m.respond(
        "https://img.test/a.png",
        302,
        &[("Location", "http://cdn.test/b.png")],
        b"",
    )
    .respond("http://cdn.test/b.png", 200, &[], b"png");
    let page = u("https://page.test/");
    let err = get(
        &m,
        "https://img.test/a.png",
        Destination::Image,
        PolicyContext::new(Initiator::Document(&page)),
    )
    .unwrap_err();
    assert!(matches!(err, FetchError::Network(_)));
    assert!(m.calls().iter().all(|c| c.url.scheme() == "https"));
}

#[test]
fn stylesheet_redirect_to_http_is_blocked_on_https_page() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/s.css",
        302,
        &[("Location", "http://a.test/s.css")],
        b"",
    );
    let page = u("https://page.test/");
    let err = get(
        &m,
        "https://a.test/s.css",
        Destination::Style,
        PolicyContext::new(Initiator::Document(&page)),
    )
    .unwrap_err();
    assert_eq!(err, FetchError::Blocked(BlockReason::MixedContent));
}

#[test]
fn first_request_is_checked_too() {
    let m = MockFetcher::new();
    let err = get(&m, "http://a.test:6667/", Destination::Document, emb()).unwrap_err();
    assert_eq!(err, FetchError::Blocked(BlockReason::BadPort));
    assert!(m.calls().is_empty());

    m.respond("https://a.test/x.png", 200, &[], b"");
    let page = u("https://page.test/");
    let fin = get(
        &m,
        "http://a.test/x.png",
        Destination::Image,
        PolicyContext::new(Initiator::Document(&page)),
    )
    .unwrap();
    assert_eq!(fin.url, u("https://a.test/x.png"));
}

#[test]
fn hop_cap_stops_loops() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 302, &[("Location", "/")], b"");
    let err = get(&m, "https://a.test/", Destination::Document, emb()).unwrap_err();
    assert_eq!(err, FetchError::TooManyRedirects);
    // 20 hops followed: 21 requests.
    assert_eq!(m.calls().len(), 21);
}

#[test]
fn exactly_twenty_redirects_are_allowed() {
    let m = MockFetcher::new();
    for i in 0..20 {
        m.respond(
            &format!("https://a.test/{i}"),
            302,
            &[("Location", &format!("/{}", i + 1))],
            b"",
        );
    }
    m.respond("https://a.test/20", 200, &[], b"end");
    let fin = get(&m, "https://a.test/0", Destination::Document, emb()).unwrap();
    assert_eq!(fin.chain.len(), 20);
    assert_eq!(fin.url, u("https://a.test/20"));
}

#[test]
fn a_two_cycle_hits_the_configured_cap() {
    let m = MockFetcher::new();
    m.respond("https://a.test/a", 301, &[("Location", "/b")], b"")
        .respond("https://a.test/b", 301, &[("Location", "/a")], b"");
    let mut l = limits();
    l.max_redirects = 5;
    let err = fetch_with_redirects(
        &m,
        FetchRequest::new(u("https://a.test/a"), Destination::Document),
        emb(),
        &mut |_: &RedirectHop<'_>| HopDecision::Follow,
        &l,
    )
    .unwrap_err();
    assert_eq!(err, FetchError::TooManyRedirects);
    assert_eq!(m.calls().len(), 6);
}

#[test]
fn hook_can_veto_a_hop() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/",
        302,
        &[("Location", "https://tracker.test/t")],
        b"",
    )
    .respond("https://tracker.test/t", 200, &[], b"");
    let err = fetch_with_redirects(
        &m,
        FetchRequest::new(u("https://a.test/"), Destination::Document),
        emb(),
        &mut |h: &RedirectHop<'_>| {
            if h.to.host_str() == Some("tracker.test") {
                HopDecision::Deny
            } else {
                HopDecision::Follow
            }
        },
        &limits(),
    )
    .unwrap_err();
    assert_eq!(err, FetchError::Blocked(BlockReason::Embedder));
    assert_eq!(m.calls().len(), 1);
}

#[test]
fn hook_is_not_called_without_redirects() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 200, &[], b"");
    let mut called = false;
    fetch_with_redirects(
        &m,
        FetchRequest::new(u("https://a.test/"), Destination::Document),
        emb(),
        &mut |_: &RedirectHop<'_>| {
            called = true;
            HopDecision::Follow
        },
        &limits(),
    )
    .unwrap();
    assert!(!called);
}

#[test]
fn referrer_is_recomputed_per_hop() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/1",
        302,
        &[("Location", "https://b.test/2")],
        b"",
    )
    .respond(
        "https://b.test/2",
        302,
        &[("Location", "https://a.test/3")],
        b"",
    )
    .respond("https://a.test/3", 200, &[], b"");
    let source = u("https://a.test/secret/page?q=1#f");
    let ctx = PolicyContext {
        initiator: Initiator::Document(&source),
        referrer_source: Some(&source),
    };
    let fin = get(&m, "https://a.test/1", Destination::Image, ctx).unwrap();
    assert!(fin.redirected());
    let refs: Vec<Option<String>> = m
        .calls()
        .iter()
        .map(|c| c.referrer.as_ref().map(Url::to_string))
        .collect();
    assert_eq!(
        refs,
        vec![
            // Same origin: the full URL without fragment.
            Some("https://a.test/secret/page?q=1".to_string()),
            // Cross origin: the origin only.
            Some("https://a.test/".to_string()),
            Some("https://a.test/secret/page?q=1".to_string()),
        ]
    );
}

#[test]
fn referrer_is_dropped_on_a_downgrade_hop() {
    let m = MockFetcher::new();
    m.respond(
        "https://a.test/1",
        302,
        &[("Location", "http://b.test/2")],
        b"",
    )
    .respond("http://b.test/2", 200, &[], b"");
    let source = u("https://a.test/p");
    let ctx = PolicyContext {
        initiator: Initiator::Embedder,
        referrer_source: Some(&source),
    };
    get(&m, "https://a.test/1", Destination::Document, ctx).unwrap();
    let calls = m.calls();
    assert!(calls[0].referrer.is_some());
    assert_eq!(calls[1].referrer, None);
}

#[test]
fn request_fields_survive_hops() {
    let m = MockFetcher::new();
    m.respond("https://a.test/1", 302, &[("Location", "/2")], b"")
        .respond("https://a.test/2", 200, &[], b"");
    let mut req = FetchRequest::new(u("https://a.test/1"), Destination::Style);
    req.headers.push(("Accept".into(), "text/css".into()));
    req.top_level_url = Some(u("https://a.test/"));
    fetch_with_redirects(
        &m,
        req,
        emb(),
        &mut |_: &RedirectHop<'_>| HopDecision::Follow,
        &limits(),
    )
    .unwrap();
    let calls = m.calls();
    let c = &calls[1];
    assert_eq!(c.destination, Destination::Style);
    assert_eq!(
        c.headers,
        vec![("Accept".to_string(), "text/css".to_string())]
    );
    assert_eq!(c.top_level_url, Some(u("https://a.test/")));
}

#[test]
fn cancelled_token_stops_before_fetching() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 200, &[], b"");
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = fetch_with_redirects(
        &m,
        FetchRequest::new(u("https://a.test/"), Destination::Document),
        emb(),
        &mut |_: &RedirectHop<'_>| HopDecision::Follow,
        &FetchLimits::new(10, cancel),
    )
    .unwrap_err();
    assert_eq!(err, FetchError::Cancelled);
    assert!(m.calls().is_empty());
}

#[test]
fn transport_errors_pass_through() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 302, &[("Location", "/down")], b"")
        .fail("https://a.test/down", FetchError::Network("refused".into()));
    let err = get(&m, "https://a.test/", Destination::Document, emb()).unwrap_err();
    assert_eq!(err, FetchError::Network("refused".into()));
}

#[test]
fn body_limit_applies_to_the_final_response() {
    let m = MockFetcher::new();
    m.respond("https://a.test/", 200, &[], &[b'x'; 2000]);
    let mut fin = get(&m, "https://a.test/", Destination::Document, emb()).unwrap();
    assert_eq!(
        fin.read_body().unwrap_err(),
        FetchError::TooLarge { limit: 1024 }
    );
}
