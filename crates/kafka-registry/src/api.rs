//! The registry's REST interface, without the network: a [`Request`] in, a [`Response`] out, so the tests answer requests
//! as the server does with no socket. The checks run in Confluent's order and the oracle's: the `Host` header first
//! (before the credentials and the route: a request through a name somebody else controls learns nothing), then the
//! credentials, then the body's type, then the route, then the body's size.

mod answer;
mod body;
mod confluent;
mod extension;
pub mod log;
mod message;
pub mod route;
pub mod text;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::error::RegistryError;
use crate::registry::{Origin, Registry};
use log::{LoggedRequest, MAX_REQUEST_URL, RequestLog};
pub use message::{Auth, Body, Options, Request, Response};
use route::{Captures, Miss, Route};

/// What Confluent's registry answers with, and what its clients send.
pub const CONTENT_TYPE: &str = "application/vnd.schemaregistry.v1+json";

/// A schema with its references may be as large as Confluent's registry takes (recorded: large-bodies, a 9 MiB schema).
pub const MAX_SCHEMA_BODY: usize = 20 << 20;
/// A level or a mode is a few bytes: a larger body is refused unread (Confluent reads 20 MiB of padding and ignores it).
pub const MAX_SETTING_BODY: usize = 64 << 10;

/// The longest User-Agent a version keeps.
const MAX_AGENT_LEN: usize = 256;

/// Failed sign-ins from one address are answered at once up to this many in a row; after that each waits
/// [`FAILURE_STEP`] longer than the last, up to [`MAX_FAILURE_WAIT`]. A success clears the count.
const FREE_FAILURES: u32 = 5;
const FAILURE_STEP: Duration = Duration::from_millis(100);
const MAX_FAILURE_WAIT: Duration = Duration::from_secs(2);
/// Addresses remembered; past this the counts start again.
const MAX_FAIL_ADDRS: usize = 4096;

/// The most a request to `path` may bring.
#[must_use]
pub fn body_limit(path: &str) -> usize {
    if path.starts_with("/config") || path.starts_with("/mode") {
        MAX_SETTING_BODY
    } else {
        MAX_SCHEMA_BODY
    }
}

/// The REST interface over a registry.
#[derive(Debug)]
pub struct Api {
    registry: Arc<Registry>,
    options: Options,
    fails: Mutex<HashMap<String, u32>>,
    log: Mutex<RequestLog>,
}

/// What a handler is given.
pub(crate) struct Call<'a> {
    pub(crate) req: &'a Request,
    pub(crate) at: Captures,
    pub(crate) user: String,
}

impl Call<'_> {
    pub(crate) fn subject(&self) -> &str {
        self.at.subject.as_deref().unwrap_or_default()
    }

    pub(crate) fn version(&self) -> &str {
        self.at.version.as_deref().unwrap_or_default()
    }

    pub(crate) fn flag(&self, name: &str) -> bool {
        text::flag(&self.req.query, name)
    }

    pub(crate) fn query(&self, name: &str) -> Option<String> {
        text::query(&self.req.query, name)
    }

    pub(crate) fn query_all(&self, name: &str) -> Vec<String> {
        text::query_all(&self.req.query, name)
    }

    pub(crate) fn origin(&self) -> Origin {
        Origin {
            user: self.user.clone(),
            from: self.req.peer.clone(),
            agent: text::cut(&self.req.user_agent, MAX_AGENT_LEN).to_owned(),
        }
    }

    /// The body, for a handler that reads it.
    pub(crate) fn body(&self) -> Result<&[u8], RegistryError> {
        match &self.req.body {
            Body::Read(b) => Ok(b),
            Body::TooLarge(limit) => Err(RegistryError::http(
                413,
                format!("The request body is larger than {limit} bytes"),
            )),
        }
    }
}

/// A POST or PUT body of this type is read, as Confluent decides (recorded: content-types): none, JSON, the registry's
/// own types and `application/octet-stream`. The three a web page may send to another site without asking first
/// (`text/plain`, forms, multipart) are refused, so a page cannot register schemas in a developer's registry.
fn accepted_body_type(ct: Option<&str>) -> bool {
    let Some(ct) = ct.filter(|c| !c.trim().is_empty()) else {
        return true;
    };
    let media = ct
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        media.as_str(),
        "application/json"
            | "application/octet-stream"
            | "application/vnd.schemaregistry+json"
            | "application/vnd.schemaregistry.v1+json"
    )
}

/// The types Confluent's registry answers in, with the preference it gives each (its `qs`).
const PRODUCED: [(&str, f32); 3] = [
    (CONTENT_TYPE, 1.0),
    ("application/vnd.schemaregistry+json", 0.9),
    ("application/json", 0.5),
];

/// The type an answer is sent as, chosen from `Accept` as Confluent's framework chooses it (the client's `q` times the
/// registry's preference, the most specific range deciding each type's `q`); `None` when the client accepts none (406).
fn negotiate(accept: Option<&str>) -> Option<&'static str> {
    let Some(accept) = accept.filter(|a| !a.trim().is_empty()) else {
        return Some(CONTENT_TYPE);
    };
    let ranges: Vec<(String, f32)> = accept
        .split(',')
        .filter_map(|r| {
            let mut parts = r.split(';');
            let media = parts.next()?.trim().to_ascii_lowercase();
            let q = parts
                .filter_map(|p| p.trim().strip_prefix("q="))
                .find_map(|q| q.trim().parse::<f32>().ok())
                .unwrap_or(1.0);
            (!media.is_empty()).then_some((media, q))
        })
        .collect();
    let q_of = |ty: &str| {
        let (main, _) = ty.split_once('/').unwrap_or((ty, ""));
        // The most specific range that matches decides: the type itself, then main/*, then */*.
        [ty.to_owned(), format!("{main}/*"), "*/*".to_owned()]
            .iter()
            .find_map(|want| ranges.iter().find(|(m, _)| m == want).map(|&(_, q)| q))
            .unwrap_or(0.0)
    };
    let mut best: Option<(&'static str, f32)> = None;
    for (ty, qs) in PRODUCED {
        let score = q_of(ty) * qs;
        if score > 0.0 && best.is_none_or(|(_, b)| score > b) {
            best = Some((ty, score));
        }
    }
    best.map(|(ty, _)| ty)
}

impl Api {
    #[must_use]
    pub fn new(registry: Arc<Registry>, options: Options) -> Self {
        Self {
            registry,
            options,
            fails: Mutex::default(),
            log: Mutex::default(),
        }
    }

    /// Whether a request for `host` gets past the host guard: the server reads no body for one that does not (it is refused
    /// before anything else is looked at).
    #[must_use]
    pub fn admits_host(&self, host: &str) -> bool {
        kafka_auth::hostguard::allowed(host, &self.options.allowed_hosts)
    }

    /// The registry behind the API.
    #[must_use]
    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    /// Answers one request, logs it and keeps it in the request log.
    // fuzz:parser registry_api
    #[must_use]
    pub fn serve(&self, req: &Request) -> Response {
        let start = Instant::now();
        let (resp, at, user) = self.answer(req);
        let took = start.elapsed();
        log_request(req, resp.status, &user, took);
        self.record(req, &resp, &at, user, took);
        resp
    }

    fn answer(&self, req: &Request) -> (Response, Captures, String) {
        let none = Captures::default();
        if !self.admits_host(&req.host) {
            let msg = format!(
                "This schema registry does not answer to the host name {}. If that is a name you chose, start doze-kafka with --console-allow-host={} (the registry answers to the same names as the console, and to --advertised-host).",
                text::quoted(&req.host),
                text::cut(text::host_name(&req.host), 200)
            );
            return (
                Response::error(&RegistryError::http(403, msg)),
                none,
                String::new(),
            );
        }
        let user = match self.sign_in(req) {
            Ok(user) => user,
            Err(resp) => return (resp, none, String::new()),
        };
        if matches!(req.method.as_str(), "POST" | "PUT")
            && !accepted_body_type(req.content_type.as_deref())
        {
            let e = RegistryError::http(415, "HTTP 415 Unsupported Media Type");
            return (Response::error(&e), none, user);
        }
        let Some(segs) = text::segments(&req.path) else {
            return (Response::bad_message(), none, user);
        };
        if req.method == "OPTIONS" {
            let resp = match route::methods(&segs) {
                Some(ms) => {
                    let mut r = Response::text(ms.join(", "));
                    r.content_type = Some("text/plain");
                    r.allow = Some(ms.join(","));
                    r
                }
                None => Response::framework(404, "Not Found"),
            };
            return (resp, none, user);
        }
        let (route, at) = match route::find(&req.method, &segs) {
            Ok(found) => found,
            Err(Miss::NotFound) => return (Response::framework(404, "Not Found"), none, user),
            Err(Miss::MethodNotAllowed) => {
                return (Response::framework(405, "Method Not Allowed"), none, user);
            }
        };
        let Some(produced) = negotiate(req.accept.as_deref()) else {
            return (Response::framework(406, "Not Acceptable"), at, user);
        };
        let call = Call { req, at, user };
        let mut resp = match self.dispatch(route, &call) {
            Ok(r) => r,
            Err(e) => Response::error(&e),
        };
        if resp.content_type == Some(CONTENT_TYPE) {
            resp.content_type = Some(produced);
        }
        (resp, call.at, call.user)
    }

    fn dispatch(&self, route: Route, call: &Call<'_>) -> Result<Response, RegistryError> {
        match route {
            Route::DozeOverview
            | Route::DozeRequests
            | Route::DozeVersion
            | Route::DozeResolved
            | Route::DozeCheck => self.extension(route, call),
            _ => confluent::answer(&self.registry, route, call),
        }
    }

    /// The user a request signed in as (`""` with no authentication), or the 401 that refuses it.
    fn sign_in(&self, req: &Request) -> Result<String, Response> {
        let creds = req.authorization.as_deref().and_then(text::basic);
        let Some(auth) = &self.options.auth else {
            return Ok(creds.map(|(u, _)| u).unwrap_or_default());
        };
        let mut fails = self.fails.lock().unwrap_or_else(PoisonError::into_inner);
        match creds {
            Some((user, pass)) if auth(&user, &pass) => {
                fails.remove(&req.peer);
                Ok(user)
            }
            _ => {
                if fails.len() >= MAX_FAIL_ADDRS {
                    fails.clear();
                }
                let n = fails.entry(req.peer.clone()).or_default();
                *n = n.saturating_add(1);
                let mut resp = Response::error(&RegistryError::http(401, "Unauthorized"));
                resp.challenge = true;
                resp.delay = n.checked_sub(FREE_FAILURES).map_or(Duration::ZERO, |over| {
                    (FAILURE_STEP * over).min(MAX_FAILURE_WAIT)
                });
                Err(resp)
            }
        }
    }

    /// Keeps a request in the log, unless it is the console's own or an extension route.
    fn record(&self, req: &Request, resp: &Response, at: &Captures, user: String, took: Duration) {
        if req.own || req.path.starts_with("/_doze/") {
            return;
        }
        // The query is kept with the path: it changes what was asked (?verbose=true, ?permanent=true) and carries nothing
        // secret.
        let full = if req.query.is_empty() {
            req.path.clone()
        } else {
            format!("{}?{}", req.path, req.query)
        };
        let mut r = LoggedRequest {
            seq: 0,
            at: crate::registry::rfc3339_now(),
            method: req.method.clone(),
            path: text::cut(&full, MAX_REQUEST_URL).to_owned(),
            status: resp.status,
            took_nanos: 0,
            user,
            from: req.peer.clone(),
            agent: text::cut(&req.user_agent, MAX_AGENT_LEN).to_owned(),
            subject: text::cut(at.subject.as_deref().unwrap_or_default(), MAX_REQUEST_URL)
                .to_owned(),
            id: at.id.as_deref().and_then(text::atoi),
        };
        r.took(took);
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .add(r);
    }

    /// How many requests the log holds.
    #[must_use]
    pub fn logged(&self) -> usize {
        self.log
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }
}

/// One record per request: a server failure as a warning, a refused sign-in, host or incompatible schema at info,
/// anything else at debug. The user is the one the request named; a password is never logged.
fn log_request(req: &Request, status: u16, user: &str, took: Duration) {
    let (method, path, from) = (req.method.as_str(), req.path.as_str(), req.peer.as_str());
    match status {
        500.. => tracing::warn!(
            method,
            path,
            status,
            user,
            from,
            ?took,
            "schema registry request"
        ),
        401 | 403 | 409 => tracing::info!(
            method,
            path,
            status,
            user,
            from,
            ?took,
            "schema registry request"
        ),
        _ => tracing::debug!(
            method,
            path,
            status,
            user,
            from,
            ?took,
            "schema registry request"
        ),
    }
}

#[cfg(test)]
mod tests;
