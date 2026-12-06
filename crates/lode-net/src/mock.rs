//! A canned-response [`Fetcher`] for tests.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Mutex;

use url::Url;

use crate::request::{CancelToken, FetchError, FetchRequest, FetchResponse, Fetcher};

#[derive(Clone)]
enum Canned {
    Response {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Error(FetchError),
}

/// Maps URLs (exact serialization, fragment excluded) to canned responses and logs every call.
/// A URL without an entry fails with [`FetchError::Network`]. A cancelled token fails with
/// [`FetchError::Cancelled`] before the lookup.
#[derive(Default)]
pub struct MockFetcher {
    canned: Mutex<HashMap<String, Canned>>,
    calls: Mutex<Vec<FetchRequest>>,
}

impl std::fmt::Debug for MockFetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockFetcher").finish_non_exhaustive()
    }
}

fn key(url: &Url) -> String {
    let mut u = url.clone();
    u.set_fragment(None);
    u.into()
}

impl MockFetcher {
    pub fn new() -> MockFetcher {
        MockFetcher::default()
    }

    /// Answers `url` with `status`, `headers` and `body` (any number of times).
    pub fn respond(
        &self,
        url: &str,
        status: u16,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> &MockFetcher {
        self.insert(
            url,
            Canned::Response {
                status,
                headers: headers
                    .iter()
                    .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
                    .collect(),
                body: body.to_vec(),
            },
        )
    }

    /// Fails `url` with `error`.
    pub fn fail(&self, url: &str, error: FetchError) -> &MockFetcher {
        self.insert(url, Canned::Error(error))
    }

    fn insert(&self, url: &str, canned: Canned) -> &MockFetcher {
        if let Ok(u) = Url::parse(url)
            && let Ok(mut m) = self.canned.lock()
        {
            m.insert(key(&u), canned);
        }
        self
    }

    /// Every request seen so far, in order (including failed and cancelled ones).
    pub fn calls(&self) -> Vec<FetchRequest> {
        self.calls.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

impl Fetcher for MockFetcher {
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError> {
        if let Ok(mut c) = self.calls.lock() {
            c.push(req.clone());
        }
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        let canned = self
            .canned
            .lock()
            .ok()
            .and_then(|m| m.get(&key(&req.url)).cloned());
        match canned {
            Some(Canned::Response {
                status,
                headers,
                body,
            }) => Ok(FetchResponse::new(
                status,
                headers,
                Box::new(Cursor::new(body)),
            )),
            Some(Canned::Error(e)) => Err(e),
            None => Err(FetchError::Network(format!("no mock for {}", req.url))),
        }
    }
}
