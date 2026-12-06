//! `lode-net`: the network *policy* layer of Lodestone (phase 6, milestone M3.1).
//!
//! This crate decides what may be requested, by whom and under which limits. It does not move
//! bytes: transport (DNS, TLS, connections, cookies, cache) belongs to an embedder-supplied
//! [`Fetcher`]. It contains no HTTP client, no TLS and no socket code.
//!
//! Contents:
//! - [`Origin`] and [`Site`] (URL Standard origins; a documented site simplification).
//! - URL policy ([`policy`]): scheme allowlist per [`Destination`], the Fetch "bad ports" list,
//!   mixed content (upgrade or block), `file:` gating and top-level `data:` gating.
//! - The request types and the [`Fetcher`] trait, [`CancelToken`] and a [`MockFetcher`].
//! - Bounded body reading ([`body`]) with a size limit, a deadline and cancellation.
//! - `data:` URL decoding ([`data_url`]) and the `file:` loader ([`file`]).
//! - The `strict-origin-when-cross-origin` referrer computation ([`referrer`]).
//! - The limits table of `docs/design/PHASE6_NETWORK_INPUT.md` as constants ([`limits`]).
//!
//! Not here yet: the redirect driver (M3.3) and the wiring into `lodestone::View` (M3.2).
//! Nothing in the engine calls the [`Fetcher`] today.

pub mod body;
pub mod data_url;
pub mod file;
pub mod limits;
mod mock;
mod origin;
pub mod policy;
pub mod referrer;
mod request;

pub use mock::MockFetcher;
pub use origin::{Origin, Site};
pub use policy::{BlockReason, Initiator, Verdict};
pub use request::{
    CancelToken, Destination, FetchError, FetchRequest, FetchResponse, Fetcher, Method,
};
pub use url::Url;
