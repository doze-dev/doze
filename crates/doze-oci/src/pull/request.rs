//! Requests to a registry: a `GET` under the repository, authenticating when it asks, and its errors in the
//! registry's own words.

use std::sync::{Mutex, PoisonError};

use doze_fs::fs::Fs;
use serde::Deserialize;

use crate::error::Error;
use crate::manifest::MAX_MANIFEST_BYTES;
use crate::reference::Reference;

use super::auth::{self, Challenge};
use super::http::{self, HttpResponse, Transport};
use super::{Authorization, Puller};

const ACCEPT: &str = "application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, \
                      application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json";
const MAX_ERROR_BYTES: u64 = 64 * 1024;
const MAX_TOKEN_BYTES: u64 = 1024 * 1024;

#[derive(Deserialize)]
struct ErrorBody {
    #[serde(default)]
    errors: Vec<ErrorItem>,
}

#[derive(Deserialize)]
struct ErrorItem {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

impl<T: Transport, F: Fs> Puller<'_, T, F> {
    /// A manifest's bytes and, if the registry named one of the kinds this crate knows, its content type.
    pub(super) fn manifest_bytes(
        &mut self,
        reference: &Reference,
        id: &str,
    ) -> Result<(Vec<u8>, Option<String>), Error> {
        let mut response = self.get(reference, &format!("/manifests/{id}"), Some(ACCEPT))?;
        let content_type = response
            .header("content-type")
            .map(|c| c.split(';').next().unwrap_or(c).trim().to_owned());
        let known = content_type.filter(|c| ACCEPT.split(", ").any(|a| a.trim() == c));
        let bytes = http::read_capped(&mut response.body, "manifest", MAX_MANIFEST_BYTES)?;
        Ok((bytes, known))
    }

    /// A `GET` under the repository, authenticating if the registry asks, and an error for anything but 200.
    pub(super) fn get(
        &mut self,
        reference: &Reference,
        suffix: &str,
        accept: Option<&str>,
    ) -> Result<HttpResponse, Error> {
        let known = Mutex::new(self.authorization.take());
        let response = self.get_shared(reference, suffix, accept, &known);
        self.authorization = known.into_inner().unwrap_or_else(PoisonError::into_inner);
        response
    }

    /// [`Puller::get`] with the `Authorization` that last worked shared between threads.
    pub(super) fn get_shared(
        &self,
        reference: &Reference,
        suffix: &str,
        accept: Option<&str>,
        known: &Authorization,
    ) -> Result<HttpResponse, Error> {
        let url = format!("{}{suffix}", self.base(reference));
        let key = format!("{}/{}", reference.registry(), reference.repository());
        let value = known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .filter(|(k, _)| *k == key)
            .map(|(_, value)| value.clone());
        let mut response = http::get(self.transport, &url, accept, value.as_deref())?;
        if response.status == 401 {
            let challenge = response
                .header("www-authenticate")
                .and_then(auth::parse_challenge);
            let value = self.authorize(challenge, &url)?;
            response = http::get(self.transport, &url, accept, Some(&value))?;
            if response.status == 200 {
                *known.lock().unwrap_or_else(PoisonError::into_inner) = Some((key, value));
            }
        }
        if response.status == 200 {
            Ok(response)
        } else {
            Err(registry_error(&mut response))
        }
    }

    /// The `Authorization` value that answers a challenge.
    fn authorize(&self, challenge: Option<Challenge>, url: &str) -> Result<String, Error> {
        let basic = self
            .credentials
            .as_ref()
            .map(|c| auth::basic(&c.username, &c.password));
        match challenge {
            Some(Challenge::Basic) => {
                basic.ok_or_else(|| denied("the registry wants a user name and password"))
            }
            Some(Challenge::Bearer {
                realm,
                service,
                scope,
            }) => {
                // credentials go to the token service only over an encrypted connection, or to the registry's own host
                let safe =
                    realm.starts_with("https://") || http::origin(&realm) == http::origin(url);
                if !safe {
                    return Err(Error::Transport(format!(
                        "the registry's token service is not HTTPS: {realm:?}"
                    )));
                }
                let token_url = auth::token_url(&realm, service.as_deref(), scope.as_deref());
                let mut response = http::get(self.transport, &token_url, None, basic.as_deref())?;
                if response.status != 200 {
                    return Err(registry_error(&mut response));
                }
                let body =
                    http::read_capped(&mut response.body, "registry token", MAX_TOKEN_BYTES)?;
                Ok(format!("Bearer {}", auth::parse_token(&body)?))
            }
            None => Err(denied(
                "the registry refused and did not say how to authenticate",
            )),
        }
    }
}

fn denied(message: &str) -> Error {
    Error::Registry {
        status: 401,
        code: "UNAUTHORIZED".into(),
        message: message.into(),
    }
}

/// The registry's own words for a failed request, where it gave any.
fn registry_error(response: &mut HttpResponse) -> Error {
    let body = http::read_capped(&mut response.body, "error", MAX_ERROR_BYTES).unwrap_or_default();
    let first = serde_json::from_slice::<ErrorBody>(&body)
        .ok()
        .and_then(|b| b.errors.into_iter().next());
    let (code, message) = match first {
        Some(item) => (item.code, item.message),
        None => (
            String::new(),
            String::from_utf8_lossy(body.get(..body.len().min(200)).unwrap_or_default())
                .trim()
                .to_owned(),
        ),
    };
    Error::Registry {
        status: response.status,
        code,
        message,
    }
}
