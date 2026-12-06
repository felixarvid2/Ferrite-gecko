use std::collections::HashSet;

use lode_net::{Origin, Site, Url};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

#[test]
fn tuple_origins() {
    let a = Origin::of(&u("https://example.com/a?x#y"));
    assert!(!a.is_opaque());
    assert_eq!(a, Origin::of(&u("https://example.com/b")));
    assert_eq!(a, Origin::of(&u("https://EXAMPLE.com:443/")));
    assert!(a.same_origin(&Origin::of(&u("https://user:pw@example.com/"))));
    assert_ne!(a, Origin::of(&u("http://example.com/")));
    assert_ne!(a, Origin::of(&u("https://example.com:8443/")));
    assert_ne!(a, Origin::of(&u("https://www.example.com/")));
    assert_eq!(a.ascii_serialization(), "https://example.com");
    assert_eq!(
        Origin::of(&u("http://a.test:8080/")).to_string(),
        "http://a.test:8080"
    );
}

#[test]
fn opaque_origins() {
    for s in ["data:text/html,x", "file:///tmp/x.html", "about:blank"] {
        let o = Origin::of(&u(s));
        assert!(o.is_opaque(), "{s}");
        assert_eq!(o.ascii_serialization(), "null");
        // Equal to its own clone only.
        assert_eq!(o, o.clone());
        assert_ne!(o, Origin::of(&u(s)), "{s}: a fresh opaque origin each time");
        assert_ne!(o, Origin::opaque());
        assert!(!o.same_origin(&Origin::of(&u("https://a.test/"))));
    }
    assert_ne!(Origin::opaque(), Origin::opaque());
}

#[test]
fn origins_hash_by_value() {
    let mut set = HashSet::new();
    set.insert(Origin::of(&u("https://a.test/x")));
    assert!(set.contains(&Origin::of(&u("https://a.test/y"))));
    let o = Origin::opaque();
    set.insert(o.clone());
    assert!(set.contains(&o));
    assert!(!set.contains(&Origin::opaque()));
}

#[test]
fn site_is_scheme_and_full_host() {
    let s = Site::of(&u("https://a.example.com:8443/x"));
    assert_eq!(s, Site::of(&u("https://a.example.com/y")), "port ignored");
    assert_ne!(
        s,
        Site::of(&u("https://b.example.com/")),
        "no registrable domain: host differs"
    );
    assert_ne!(s, Site::of(&u("http://a.example.com/")), "schemeful");
    assert_ne!(
        Site::of(&u("https://a.github.io/")),
        Site::of(&u("https://b.github.io/"))
    );
    assert_eq!(
        Site::of(&u("http://[::1]:81/")),
        Site::of(&u("http://[::1]/"))
    );
    assert!(!s.is_opaque());
}

#[test]
fn opaque_sites() {
    let o = Origin::of(&u("file:///x"));
    assert!(o.site().is_opaque());
    assert_eq!(o.site(), o.clone().site());
    assert_ne!(Origin::opaque().site(), Origin::opaque().site());
}
