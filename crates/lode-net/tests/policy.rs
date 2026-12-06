use lode_net::policy::{
    BAD_PORTS, check_request, data_navigation_allowed, file_access_allowed, has_bad_port,
    is_bad_port, is_potentially_trustworthy, mixed_content, scheme_allowed,
};
use lode_net::{BlockReason, Destination, Initiator, Url, Verdict};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

const ALL: [Destination; 3] = [
    Destination::Document,
    Destination::Style,
    Destination::Image,
];

#[test]
fn scheme_table() {
    use Destination::*;
    // (url, document, style, image)
    let table = [
        ("http://a.test/", true, true, true),
        ("https://a.test/", true, true, true),
        ("file:///tmp/x", true, true, true),
        ("data:,x", true, true, true),
        ("about:blank", true, false, false),
        ("about:blank#frag", true, false, false),
        ("about:srcdoc", false, false, false),
        ("about:config", false, false, false),
        ("javascript:alert(1)", false, false, false),
        ("ftp://a.test/", false, false, false),
        ("blob:https://a.test/uuid", false, false, false),
        ("ws://a.test/", false, false, false),
        ("view-source:https://a.test/", false, false, false),
        ("chrome://settings", false, false, false),
        ("ferrite://home", false, false, false),
    ];
    for (url, doc, style, img) in table {
        let url = u(url);
        assert_eq!(scheme_allowed(&url, Document), doc, "{url} document");
        assert_eq!(scheme_allowed(&url, Style), style, "{url} style");
        assert_eq!(scheme_allowed(&url, Image), img, "{url} image");
    }
}

#[test]
fn check_request_blocks_unsupported_schemes_everywhere() {
    for d in ALL {
        for s in [
            "javascript:alert(1)",
            "ftp://a.test/",
            "blob:https://a.test/x",
        ] {
            assert_eq!(
                check_request(&u(s), d, Initiator::Embedder),
                Verdict::Block(BlockReason::UnsupportedScheme),
                "{s} {d:?}"
            );
        }
    }
}

#[test]
fn bad_ports() {
    for p in [
        0, 1, 22, 25, 110, 143, 587, 993, 6667, 6697, 10080, 4190, 5060,
    ] {
        assert!(is_bad_port(p), "{p}");
    }
    for p in [80, 443, 8080, 8443, 3000, 5000, 6700, 65535, 10081, 4189] {
        assert!(!is_bad_port(p), "{p}");
    }
    assert!(BAD_PORTS.windows(2).all(|w| w[0] < w[1]), "sorted, unique");
    assert!(has_bad_port(&u("http://a.test:25/")));
    assert!(has_bad_port(&u("https://a.test:6667/")));
    assert!(!has_bad_port(&u("http://a.test/")));
    assert!(!has_bad_port(&u("https://a.test:443/")));
    // Other schemes have no port policy.
    assert!(!has_bad_port(&u("file:///x")));
    assert!(!has_bad_port(&u("data:,x")));
    for d in ALL {
        assert_eq!(
            check_request(&u("http://a.test:25/"), d, Initiator::Embedder),
            Verdict::Block(BlockReason::BadPort)
        );
    }
}

#[test]
fn mixed_content_table() {
    let https_doc = u("https://page.test/");
    let http_doc = u("http://page.test/");
    let file_doc = u("file:///tmp/p.html");

    // https page: http image upgraded, http style blocked, document allowed.
    assert_eq!(
        mixed_content(
            &https_doc,
            Destination::Image,
            &u("http://cdn.test/a.png?x=1#f")
        ),
        Verdict::Upgrade(u("https://cdn.test/a.png?x=1#f"))
    );
    assert_eq!(
        mixed_content(
            &https_doc,
            Destination::Image,
            &u("http://cdn.test:8080/a.png")
        ),
        Verdict::Upgrade(u("https://cdn.test:8080/a.png"))
    );
    assert_eq!(
        mixed_content(&https_doc, Destination::Style, &u("http://cdn.test/a.css")),
        Verdict::Block(BlockReason::MixedContent)
    );
    assert_eq!(
        mixed_content(&https_doc, Destination::Document, &u("http://other.test/")),
        Verdict::Allow
    );
    // https subresources and data: are not mixed content.
    for d in ALL {
        assert_eq!(
            mixed_content(&https_doc, d, &u("https://cdn.test/x")),
            Verdict::Allow
        );
        assert_eq!(mixed_content(&https_doc, d, &u("data:,x")), Verdict::Allow);
    }
    for loopback in [
        "http://localhost/a",
        "http://LOCALHOST./a",
        "http://x.localhost/a",
        "http://127.0.0.1/a",
        "http://127.9.9.9:8000/a",
        "http://[::1]/a",
    ] {
        assert_eq!(
            mixed_content(&https_doc, Destination::Style, &u(loopback)),
            Verdict::Allow,
            "{loopback}"
        );
    }
    assert!(!is_potentially_trustworthy(&u(
        "http://localhost.evil.test/"
    )));
    assert!(!is_potentially_trustworthy(&u("http://128.0.0.1/")));
    // Non-https documents never trigger it.
    for doc in [&http_doc, &file_doc] {
        for d in ALL {
            assert_eq!(
                mixed_content(doc, d, &u("http://cdn.test/x")),
                Verdict::Allow
            );
        }
    }
}

#[test]
fn mixed_content_through_check_request() {
    let doc = u("https://page.test/");
    let init = Initiator::Document(&doc);
    assert!(matches!(
        check_request(&u("http://c.test/a.png"), Destination::Image, init),
        Verdict::Upgrade(_)
    ));
    assert_eq!(
        check_request(&u("http://c.test/a.css"), Destination::Style, init),
        Verdict::Block(BlockReason::MixedContent)
    );
    assert_eq!(
        check_request(&u("https://c.test/a.css"), Destination::Style, init),
        Verdict::Allow
    );
    // The embedder is not a document: no mixed content check.
    assert_eq!(
        check_request(
            &u("http://c.test/a.css"),
            Destination::Style,
            Initiator::Embedder
        ),
        Verdict::Allow
    );
}

#[test]
fn file_gating() {
    let file = u("file:///etc/passwd");
    let https_doc = u("https://a.test/");
    let http_doc = u("http://a.test/");
    let data_doc = u("data:text/html,x");
    let file_doc = u("file:///tmp/p.html");
    assert!(file_access_allowed(&file, Initiator::Embedder));
    assert!(file_access_allowed(&file, Initiator::Document(&file_doc)));
    for doc in [&https_doc, &http_doc, &data_doc] {
        assert!(!file_access_allowed(&file, Initiator::Document(doc)));
        for d in ALL {
            assert_eq!(
                check_request(&file, d, Initiator::Document(doc)),
                Verdict::Block(BlockReason::FileAccess),
                "{doc} {d:?}"
            );
        }
    }
    // Non-file targets are unaffected.
    assert!(file_access_allowed(
        &u("https://a.test/"),
        Initiator::Document(&https_doc)
    ));
    for d in ALL {
        assert_eq!(check_request(&file, d, Initiator::Embedder), Verdict::Allow);
        assert_eq!(
            check_request(&file, d, Initiator::Document(&file_doc)),
            Verdict::Allow
        );
    }
}

#[test]
fn top_level_data_navigation() {
    let data = u("data:text/html,<p>hi");
    let doc = u("https://a.test/");
    let file_doc = u("file:///x.html");
    assert!(data_navigation_allowed(
        &data,
        Destination::Document,
        Initiator::Embedder
    ));
    assert!(!data_navigation_allowed(
        &data,
        Destination::Document,
        Initiator::Document(&doc)
    ));
    assert!(!data_navigation_allowed(
        &data,
        Destination::Document,
        Initiator::Document(&file_doc)
    ));
    assert_eq!(
        check_request(&data, Destination::Document, Initiator::Document(&doc)),
        Verdict::Block(BlockReason::DataNavigation)
    );
    assert_eq!(
        check_request(&data, Destination::Document, Initiator::Embedder),
        Verdict::Allow
    );
    // Subresources may use data: from any document.
    for d in [Destination::Style, Destination::Image] {
        assert_eq!(
            check_request(&data, d, Initiator::Document(&doc)),
            Verdict::Allow
        );
        assert_eq!(
            check_request(&data, d, Initiator::Document(&file_doc)),
            Verdict::Allow
        );
    }
}

#[test]
fn about_blank_navigation() {
    let doc = u("https://a.test/");
    assert_eq!(
        check_request(
            &u("about:blank"),
            Destination::Document,
            Initiator::Document(&doc)
        ),
        Verdict::Allow
    );
    assert_eq!(
        check_request(&u("about:blank"), Destination::Image, Initiator::Embedder),
        Verdict::Block(BlockReason::UnsupportedScheme)
    );
}

#[test]
fn block_reasons_display() {
    assert_eq!(BlockReason::MixedContent.to_string(), "mixed content");
    assert!(!BlockReason::BadPort.to_string().is_empty());
}
