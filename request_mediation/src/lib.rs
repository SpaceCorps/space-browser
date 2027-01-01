//! Fixed synthetic request authority model. No general URL parser, actual
//! networking, browser worker integration or permission to run visited-site JS.
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_URL_BYTES: usize = 96;
pub const MAX_RESPONSE_BYTES: usize = 512;
pub const MAX_NAV_RESERVED_BYTES: usize = 1024;
pub const MAX_REQUESTS: u8 = 4;
pub const MAX_REDIRECTS: u8 = 2;
static NEXT_BROKER: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Origin {
    Alpha,
    Beta,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Endpoint {
    AlphaFirst,
    AlphaSecond,
    AlphaThird,
    BetaFirst,
    BetaSecond,
    BetaThird,
}
impl Endpoint {
    fn parse(input: &str) -> Result<Self, Error> {
        if input.len() > MAX_URL_BYTES {
            return Err(Error::Url);
        }
        // Exact fixture spellings only. No canonicalization, generic parser,
        // query/fragment/userinfo, wildcard host or real public network URL.
        match input {
            "https://alpha.example.test/first" => Ok(Self::AlphaFirst),
            "https://alpha.example.test/second" => Ok(Self::AlphaSecond),
            "https://alpha.example.test/third" => Ok(Self::AlphaThird),
            "https://beta.example.test/first" => Ok(Self::BetaFirst),
            "https://beta.example.test/second" => Ok(Self::BetaSecond),
            "https://beta.example.test/third" => Ok(Self::BetaThird),
            _ => Err(Error::Url),
        }
    }
    fn origin(self) -> Origin {
        match self {
            Self::AlphaFirst | Self::AlphaSecond | Self::AlphaThird => Origin::Alpha,
            _ => Origin::Beta,
        }
    }
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// Private fields model an opaque host-issued identity, not a cryptographic
/// bearer secret or a serialized worker protocol. Never mint from worker fields.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DocumentLease {
    broker: u64,
    generation: u64,
    origin: Origin,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ticket {
    document: DocumentLease,
    sequence: u8,
    hop: u8,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Credentials {
    Omit,
    SameOrigin,
    Include,
}
#[derive(Debug)]
pub struct Request<'a> {
    pub document: DocumentLease,
    pub method: &'a str,
    pub url: &'a str,
    pub credentials: Credentials,
    /// No worker-supplied headers whatsoever in this fixture lane.
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
    pub response_limit: usize,
}
#[derive(Debug)]
pub struct Redirect<'a> {
    pub status: u16,
    /// One exact typed synthetic location, no extra caller-controlled headers.
    pub location: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}
#[derive(Debug)]
pub struct Response<'a> {
    pub status: u16,
    pub content_type: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Receipt {
    pub bytes: usize,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Exhausted,
    StaleDocument,
    StaleTicket,
    Busy,
    Method,
    Url,
    Origin,
    Credentials,
    Headers,
    Body,
    Budget,
    Redirect,
    Response,
}
#[derive(Clone, Copy)]
struct Pending {
    ticket: Ticket,
    endpoint: Endpoint,
    visited: u8,
    response_limit: usize,
}

/// Host-only toy model for a future mediated request, not the current real
/// network::Scope or static subresources::GenerationGate.
pub struct Broker {
    id: u64,
    generation: u64,
    document: Option<DocumentLease>,
    requests: u8,
    reserved: usize,
    pending: Option<Pending>,
}
impl Broker {
    pub fn new() -> Result<Self, Error> {
        let id = NEXT_BROKER
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map_err(|_| Error::Exhausted)?;
        Ok(Self {
            id,
            generation: 0,
            document: None,
            requests: 0,
            reserved: 0,
            pending: None,
        })
    }
    pub fn navigate(&mut self, origin: Origin) -> Result<DocumentLease, Error> {
        self.close();
        self.generation = self.generation.checked_add(1).ok_or(Error::Exhausted)?;
        let document = DocumentLease {
            broker: self.id,
            generation: self.generation,
            origin,
        };
        self.document = Some(document);
        self.requests = 0;
        self.reserved = 0;
        Ok(document)
    }
    pub fn close(&mut self) {
        self.document = None;
        self.pending = None;
    }
    pub fn begin(&mut self, request: Request<'_>) -> Result<Ticket, Error> {
        if self.document != Some(request.document) {
            return Err(Error::StaleDocument);
        }
        if self.pending.is_some() {
            return Err(Error::Busy);
        }
        if request.method != "GET" {
            return Err(Error::Method);
        }
        if request.credentials != Credentials::Omit {
            return Err(Error::Credentials);
        }
        if !request.headers.is_empty() {
            return Err(Error::Headers);
        }
        if !request.body.is_empty() {
            return Err(Error::Body);
        }
        let endpoint = Endpoint::parse(request.url)?;
        if endpoint.origin() != request.document.origin {
            return Err(Error::Origin);
        }
        if request.response_limit == 0
            || request.response_limit > MAX_RESPONSE_BYTES
            || self.requests >= MAX_REQUESTS
        {
            return Err(Error::Budget);
        }
        let reserved = self
            .reserved
            .checked_add(request.response_limit)
            .filter(|n| *n <= MAX_NAV_RESERVED_BYTES)
            .ok_or(Error::Budget)?;
        self.requests += 1;
        self.reserved = reserved;
        let ticket = Ticket {
            document: request.document,
            sequence: self.requests,
            hop: 0,
        };
        self.pending = Some(Pending {
            ticket,
            endpoint,
            visited: endpoint.bit(),
            response_limit: request.response_limit,
        });
        Ok(ticket)
    }
    /// A valid current transport ticket is consumed before any redirect/final
    /// validation. Invalid current responses kill only that request; stale events
    /// cannot touch a new document or the new hop. Reservations are never refunded.
    fn consume(&mut self, ticket: Ticket) -> Result<Pending, Error> {
        if self.document != Some(ticket.document)
            || self.pending.as_ref().map(|p| p.ticket) != Some(ticket)
        {
            return Err(Error::StaleTicket);
        }
        self.pending.take().ok_or(Error::StaleTicket)
    }
    pub fn redirect(&mut self, ticket: Ticket, redirect: Redirect<'_>) -> Result<Ticket, Error> {
        let mut pending = self.consume(ticket)?;
        if !matches!(redirect.status, 301 | 302 | 303 | 307 | 308) || ticket.hop >= MAX_REDIRECTS {
            return Err(Error::Redirect);
        }
        if !redirect.headers.is_empty() {
            return Err(Error::Headers);
        }
        if !redirect.body.is_empty() {
            return Err(Error::Body);
        }
        let endpoint = Endpoint::parse(redirect.location)?;
        if endpoint.origin() != ticket.document.origin {
            return Err(Error::Origin);
        }
        if endpoint == pending.endpoint || pending.visited & endpoint.bit() != 0 {
            return Err(Error::Redirect);
        }
        pending.visited |= endpoint.bit();
        pending.endpoint = endpoint;
        pending.ticket.hop += 1;
        let next = pending.ticket;
        self.pending = Some(pending);
        Ok(next)
    }
    pub fn complete(&mut self, ticket: Ticket, response: Response<'_>) -> Result<Receipt, Error> {
        let pending = self.consume(ticket)?;
        if response.status != 200 || response.content_type != "text/plain" {
            return Err(Error::Response);
        }
        if !response.headers.is_empty() {
            return Err(Error::Headers);
        }
        if response.body.len() > pending.response_limit {
            return Err(Error::Budget);
        }
        // Evidence only: no payload storage, parsing or authority is returned.
        Ok(Receipt {
            bytes: response.body.len(),
        })
    }
    pub fn cancel(&mut self, ticket: Ticket) -> Result<(), Error> {
        self.consume(ticket).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const A: &str = "https://alpha.example.test/first";
    const B: &str = "https://alpha.example.test/second";
    const C: &str = "https://alpha.example.test/third";
    const D: &str = "https://beta.example.test/first";
    fn request(document: DocumentLease, url: &str, limit: usize) -> Request<'_> {
        Request {
            document,
            method: "GET",
            url,
            credentials: Credentials::Omit,
            headers: &[],
            body: &[],
            response_limit: limit,
        }
    }
    fn redirect(location: &str) -> Redirect<'_> {
        Redirect {
            status: 302,
            location,
            headers: &[],
            body: &[],
        }
    }
    fn response(body: &[u8]) -> Response<'_> {
        Response {
            status: 200,
            content_type: "text/plain",
            headers: &[],
            body,
        }
    }
    #[test]
    fn exact_same_origin_hops_rotate_one_time_ticket_and_commit_only_current() {
        let mut broker = Broker::new().unwrap();
        let doc = broker.navigate(Origin::Alpha).unwrap();
        let first = broker.begin(request(doc, A, 32)).unwrap();
        assert_eq!(broker.begin(request(doc, B, 32)), Err(Error::Busy));
        let second = broker.redirect(first, redirect(B)).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            broker.complete(first, response(b"old")),
            Err(Error::StaleTicket)
        );
        let third = broker
            .redirect(
                second,
                Redirect {
                    status: 307,
                    ..redirect(C)
                },
            )
            .unwrap();
        assert_eq!(
            broker.redirect(second, redirect(A)),
            Err(Error::StaleTicket)
        );
        assert_eq!(
            broker.complete(third, response(b"fixture")),
            Ok(Receipt { bytes: 7 })
        );
        assert_eq!(
            broker.complete(third, response(b"replay")),
            Err(Error::StaleTicket)
        );
    }
    #[test]
    fn deny_credentials_headers_methods_bodies_and_nonfixture_urls() {
        let mut broker = Broker::new().unwrap();
        let doc = broker.navigate(Origin::Alpha).unwrap();
        for method in ["POST", "DELETE", "HEAD", "get", "GET\n"] {
            assert_eq!(
                broker.begin(Request {
                    method,
                    ..request(doc, A, 16)
                }),
                Err(Error::Method)
            );
        }
        for credentials in [Credentials::Include, Credentials::SameOrigin] {
            assert_eq!(
                broker.begin(Request {
                    credentials,
                    ..request(doc, A, 16)
                }),
                Err(Error::Credentials)
            );
        }
        for headers in [
            &[("Cookie", "fixture")][..],
            &[("Authorization", "fixture")],
            &[("X-Test", "fixture")],
        ] {
            assert_eq!(
                broker.begin(Request {
                    headers,
                    ..request(doc, A, 16)
                }),
                Err(Error::Headers)
            );
        }
        assert_eq!(
            broker.begin(Request {
                body: b"x",
                ..request(doc, A, 16)
            }),
            Err(Error::Body)
        );
        for url in [
            "http://alpha.example.test/first",
            "https://alpha.example.test:443/first",
            "https://u:p@alpha.example.test/first",
            "https://ALPHA.example.test/first",
            "https://alpha.example.test/first?q=1",
            "https://alpha.example.test/first#x",
            "https://alpha.example.test/%66irst",
            "https://alpha.example.test.evil.test/first",
            "file:///fixture",
            "/first",
            "https://alpha.example.test/not-allowed",
        ] {
            assert_eq!(broker.begin(request(doc, url, 16)), Err(Error::Url));
        }
        assert_eq!(
            broker.begin(request(doc, &"x".repeat(MAX_URL_BYTES + 1), 16)),
            Err(Error::Url)
        );
        assert_eq!(broker.begin(request(doc, D, 16)), Err(Error::Origin));
        assert_eq!(
            broker.begin(request(doc, A, MAX_RESPONSE_BYTES + 1)),
            Err(Error::Budget)
        );
        assert_eq!(broker.begin(request(doc, A, 0)), Err(Error::Budget));
        let ok = broker.begin(request(doc, A, 16)).unwrap();
        assert_eq!(
            broker.complete(ok, response(b"ok")),
            Ok(Receipt { bytes: 2 })
        );
    }
    #[test]
    fn each_bad_current_redirect_consumes_ticket_cross_origin_cookie_loop_or_hop_cap() {
        for (next, expected) in [
            (redirect(D), Error::Origin),
            (
                redirect("https://user@alpha.example.test/second"),
                Error::Url,
            ),
            (
                Redirect {
                    headers: &[("Set-Cookie", "fixture")],
                    ..redirect(B)
                },
                Error::Headers,
            ),
            (
                Redirect {
                    body: b"x",
                    ..redirect(B)
                },
                Error::Body,
            ),
            (
                Redirect {
                    status: 200,
                    ..redirect(B)
                },
                Error::Redirect,
            ),
            (redirect(A), Error::Redirect),
        ] {
            let mut broker = Broker::new().unwrap();
            let doc = broker.navigate(Origin::Alpha).unwrap();
            let first = broker.begin(request(doc, A, 16)).unwrap();
            assert_eq!(broker.redirect(first, next), Err(expected));
            assert_eq!(
                broker.complete(first, response(b"x")),
                Err(Error::StaleTicket)
            );
            assert!(broker.begin(request(doc, A, 16)).is_ok());
        }
        let mut broker = Broker::new().unwrap();
        let doc = broker.navigate(Origin::Alpha).unwrap();
        let first = broker.begin(request(doc, A, 16)).unwrap();
        let second = broker.redirect(first, redirect(B)).unwrap();
        let third = broker.redirect(second, redirect(C)).unwrap();
        assert_eq!(broker.redirect(third, redirect(A)), Err(Error::Redirect));
        assert_eq!(
            broker.complete(third, response(b"x")),
            Err(Error::StaleTicket)
        );
    }
    #[test]
    fn final_status_mime_headers_and_actual_body_size_fail_closed() {
        for (value, expected) in [
            (
                Response {
                    status: 500,
                    ..response(b"x")
                },
                Error::Response,
            ),
            (
                Response {
                    content_type: "text/html",
                    ..response(b"x")
                },
                Error::Response,
            ),
            (
                Response {
                    headers: &[("Set-Cookie", "fixture")],
                    ..response(b"x")
                },
                Error::Headers,
            ),
            (response(b"12345"), Error::Budget),
        ] {
            let mut broker = Broker::new().unwrap();
            let doc = broker.navigate(Origin::Alpha).unwrap();
            let ticket = broker.begin(request(doc, A, 4)).unwrap();
            assert_eq!(broker.complete(ticket, value), Err(expected));
            assert_eq!(
                broker.complete(ticket, response(b"x")),
                Err(Error::StaleTicket)
            );
        }
    }
    #[test]
    fn stale_navigation_close_and_other_broker_cannot_touch_current_request() {
        let mut broker = Broker::new().unwrap();
        let old = broker.navigate(Origin::Alpha).unwrap();
        let old_ticket = broker.begin(request(old, A, 16)).unwrap();
        let current = broker.navigate(Origin::Alpha).unwrap();
        let mut other = Broker::new().unwrap();
        let foreign = other.navigate(Origin::Alpha).unwrap();
        let foreign_ticket = other.begin(request(foreign, A, 16)).unwrap();
        assert_eq!(broker.begin(request(old, A, 16)), Err(Error::StaleDocument));
        assert_eq!(
            broker.begin(request(foreign, A, 16)),
            Err(Error::StaleDocument)
        );
        let live = broker.begin(request(current, A, 16)).unwrap();
        assert_eq!(
            broker.redirect(old_ticket, redirect(B)),
            Err(Error::StaleTicket)
        );
        assert_eq!(broker.cancel(foreign_ticket), Err(Error::StaleTicket));
        assert_eq!(
            broker.complete(live, response(b"current")),
            Ok(Receipt { bytes: 7 })
        );
        let pending = broker.begin(request(current, A, 16)).unwrap();
        broker.close();
        assert_eq!(
            broker.complete(pending, response(b"x")),
            Err(Error::StaleTicket)
        );
        assert_eq!(
            broker.begin(request(current, A, 16)),
            Err(Error::StaleDocument)
        );
        let beta = broker.navigate(Origin::Beta).unwrap();
        assert_eq!(broker.begin(request(beta, A, 16)), Err(Error::Origin));
        assert!(broker.begin(request(beta, D, 16)).is_ok());
    }
    #[test]
    fn reservations_and_attempts_never_refund_until_new_navigation() {
        let mut broker = Broker::new().unwrap();
        let doc = broker.navigate(Origin::Alpha).unwrap();
        for _ in 0..2 {
            let ticket = broker.begin(request(doc, A, MAX_RESPONSE_BYTES)).unwrap();
            broker.cancel(ticket).unwrap();
        }
        assert_eq!(broker.begin(request(doc, A, 1)), Err(Error::Budget));
        let next = broker.navigate(Origin::Alpha).unwrap();
        for _ in 0..MAX_REQUESTS {
            let ticket = broker.begin(request(next, A, 1)).unwrap();
            broker.cancel(ticket).unwrap();
        }
        assert_eq!(broker.begin(request(next, A, 1)), Err(Error::Budget));
    }
    #[test]
    fn navigation_generation_exhaustion_revokes_pending_and_never_wraps() {
        let mut broker = Broker::new().unwrap();
        let doc = broker.navigate(Origin::Alpha).unwrap();
        let pending = broker.begin(request(doc, A, 16)).unwrap();
        broker.generation = u64::MAX;
        assert_eq!(broker.navigate(Origin::Alpha), Err(Error::Exhausted));
        assert_eq!(
            broker.complete(pending, response(b"old")),
            Err(Error::StaleTicket)
        );
        assert_eq!(broker.begin(request(doc, A, 16)), Err(Error::StaleDocument));
        assert_eq!(broker.navigate(Origin::Beta), Err(Error::Exhausted));
    }
}
