//! Origins and sites.

use std::fmt;

use url::Url;

/// A web origin: a newtype over [`url::Origin`].
///
/// `http` and `https` URLs have a tuple origin (scheme, host, port). `data:`, `file:` and
/// `about:blank` URLs have an **opaque** origin, which is only equal to itself.
///
/// Every call of [`Origin::of`] on an opaque URL yields a *new* opaque origin, so two
/// separately computed origins of the same `file:` URL differ. Compute the origin once per
/// document and clone it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Origin(url::Origin);

impl Origin {
    /// The origin of `url` (URL Standard, "origin").
    pub fn of(url: &Url) -> Origin {
        Origin(url.origin())
    }

    /// A fresh opaque origin, equal to no other origin.
    pub fn opaque() -> Origin {
        Origin(url::Origin::new_opaque())
    }

    pub fn is_opaque(&self) -> bool {
        !self.0.is_tuple()
    }

    /// Same-origin comparison. Opaque origins are same-origin only with their own clones.
    pub fn same_origin(&self, other: &Origin) -> bool {
        self == other
    }

    /// Serialization (`https://example.com:8443`); `"null"` for opaque origins.
    pub fn ascii_serialization(&self) -> String {
        self.0.ascii_serialization()
    }

    /// The site of this origin; see [`Site`].
    pub fn site(&self) -> Site {
        match &self.0 {
            url::Origin::Tuple(scheme, host, _) => Site::Tuple {
                scheme: scheme.clone(),
                host: host.to_string(),
            },
            opaque => Site::Opaque(Origin(opaque.clone())),
        }
    }

    pub fn as_url_origin(&self) -> &url::Origin {
        &self.0
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.ascii_serialization())
    }
}

impl From<url::Origin> for Origin {
    fn from(o: url::Origin) -> Origin {
        Origin(o)
    }
}

/// A (schemeful) site.
///
/// **Documented simplification:** there is no public suffix list in the tree yet, so the
/// registrable domain cannot be computed. A site is `scheme` plus the **full host** (ports are
/// ignored, as for sites). This is the safe direction: it can only split sites that browsers
/// would merge (`a.example.com` and `b.example.com` are different sites here), never merge sites
/// that are separate (`a.github.io` and `b.github.io`). Anything that uses sites for isolation
/// stays correct; anything that uses them to *relax* a rule (cookies, same-site checks) must
/// treat the result as "same-host" until a public suffix list lands.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Site {
    Tuple { scheme: String, host: String },
    Opaque(Origin),
}

impl Site {
    /// The site of `url`.
    pub fn of(url: &Url) -> Site {
        Origin::of(url).site()
    }

    pub fn is_opaque(&self) -> bool {
        matches!(self, Site::Opaque(_))
    }
}
