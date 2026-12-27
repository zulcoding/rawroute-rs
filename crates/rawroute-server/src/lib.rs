//! Slice 3: passthrough kernel, speed-first.
//! Direct hyper client (no reqwest layer), header allowlist upstream,
//! zero-copy Bytes body, chunk streaming with idle timeout only.
//! Header isolation: client cookies never reach providers, provider
//! Set-Cookie never reaches clients. Failure contract:
//! x-rawroute-retryable 1|0, anti-spoof both ways.
use axum::{
    body::Body,
    extract::{OriginalUri, State},
    http::{header::HeaderName, HeaderMap, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use bytes::Bytes;
use futures::StreamExt;
use http_body_util::{BodyExt, Full};
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::{connect::HttpConnector, Client},
    rt::TokioExecutor,
};
use std::{sync::Arc, time::Duration};

pub type HyperClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

#[allow(deprecated)] // with_webpki_roots; provider API churn
pub fn hyper_client() -> HyperClient {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let https = hyper_rustls::HttpsConnectorBuilder::new()
        .with_webpki_roots()
        .https_or_http()
        .enable_http1()
        .enable_http2()
        .build();
    Client::builder(TokioExecutor::new())
        .pool_max_idle_per_host(64)
        .pool_idle_timeout(Duration::from_secs(90))
        .build(https)
}

#[derive(Clone)]
pub struct AppState {
    pub client: HyperClient,
    pub upstream_base: String,
    pub idle_timeout: Duration,
}

/// Client -> provider allowlist (Neon High: allowlist beats blocklist).
/// Anything else (cookie, forwarded, origin, spoofed markers) stays here.
fn forwardable(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "authorization"
            | "content-type"
            | "accept"
            | "openai-beta"
            | "openai-organization"
            | "openai-project"
            | "anthropic-version"
            | "anthropic-beta"
            | "x-api-key"
            | "api-key"
            | "x-goog-api-key"
            | "user-agent"
            | "idempotency-key"
    )
}

/// Provider -> client blocklist: hop-by-hop, Set-Cookie (P1), framing,
/// auth challenges/CORS that collide with gateway headers, our markers.
fn response_blocked(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "connection"
            | "keep-alive"
            | "proxy-connection"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "set-cookie"
            | "content-length"
            | "www-authenticate"
            | "x-rawroute-path"
            | "x-rawroute-retryable"
    ) || name.as_str().starts_with("access-control-")
}

fn retryable(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 409 | 425 | 429) || status.is_server_error()
}

async fn capabilities() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "service": "rawroute-rs",
        "slice": "3 passthrough-kernel-hyper",
        "protocols": ["openai-responses-passthrough", "openai-chat-passthrough"],
        "rules_engine": "quickjs",
        "header_isolation": ["cookie", "set-cookie"],
        "failure_contract": {"header": "x-rawroute-retryable", "values": ["1", "0"]},
        "streaming": {"idle_timeout_secs": 120, "total_timeout": null}
    }))
}

async fn passthrough(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let url = match uri.query() {
        Some(q) => format!(
            "{}{}?{q}",
            state.upstream_base.trim_end_matches('/'),
            uri.path()
        ),
        None => format!(
            "{}{}",
            state.upstream_base.trim_end_matches('/'),
            uri.path()
        ),
    };
    let upstream_uri: Uri = match url.parse() {
        Ok(u) => u,
        Err(e) => return error_response(format!("bad upstream uri: {e}")),
    };
    let mut builder = hyper::Request::builder().method(method).uri(upstream_uri);
    if let Some(h) = builder.headers_mut() {
        for (name, value) in headers.iter() {
            if forwardable(name) {
                h.append(name.clone(), value.clone());
            }
        }
    }
    let req = match builder.body(Full::new(body)) {
        Ok(r) => r,
        Err(e) => return error_response(format!("build upstream request: {e}")),
    };
    let upstream = match state.client.request(req).await {
        Ok(r) => r,
        Err(e) => return error_response(format!("upstream unreachable: {e}")),
    };
    let (parts, incoming) = upstream.into_parts();
    let status = parts.status;
    let idle = state.idle_timeout;
    let stream = futures::stream::unfold(incoming.into_data_stream(), move |mut s| async move {
        match tokio::time::timeout(idle, s.next()).await {
            Ok(Some(Ok(chunk))) => Some((Ok::<_, std::io::Error>(chunk), s)),
            Ok(Some(Err(e))) => Some((Err(std::io::Error::other(e.to_string())), s)),
            Ok(None) => None,
            Err(_) => Some((
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "upstream idle timeout",
                )),
                s,
            )),
        }
    });
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = status;
    for (name, value) in parts.headers.iter() {
        if !response_blocked(name) {
            response.headers_mut().append(name.clone(), value.clone());
        }
    }
    response
        .headers_mut()
        .insert("x-rawroute-path", HeaderValue::from_static("passthrough"));
    if !status.is_success() {
        response.headers_mut().insert(
            "x-rawroute-retryable",
            HeaderValue::from_static(if retryable(status) { "1" } else { "0" }),
        );
    }
    response
}

fn error_response(message: String) -> Response {
    let mut resp = (
        StatusCode::BAD_GATEWAY,
        Json(serde_json::json!({"error": {
            "message": message,
            "type": "rawroute_upstream_error", "retryable": true}})),
    )
        .into_response();
    resp.headers_mut()
        .insert("x-rawroute-retryable", HeaderValue::from_static("1"));
    resp.headers_mut()
        .insert("x-rawroute-path", HeaderValue::from_static("passthrough"));
    resp
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/live",
            get(|| async { Json(serde_json::json!({"status":"ok","service":"rawroute-rs"})) }),
        )
        .route("/rawroute/v1/capabilities", get(capabilities))
        .route("/v1/responses", post(passthrough))
        .route("/v1/chat/completions", post(passthrough))
        .route("/v1/models", get(passthrough))
        .route("/openai/v1/responses", post(passthrough))
        .route("/openai/v1/chat/completions", post(passthrough))
        .route("/openai/v1/models", get(passthrough))
        .with_state(Arc::new(state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_blocks_cookie_and_spoof() {
        for h in [
            "cookie",
            "x-forwarded-for",
            "origin",
            "referer",
            "x-rawroute-retryable",
            "host",
        ] {
            assert!(!forwardable(&HeaderName::from_static(h)), "{h}");
        }
        for h in ["authorization", "content-type", "openai-beta"] {
            assert!(forwardable(&HeaderName::from_static(h)), "{h}");
        }
    }

    #[test]
    fn response_blocklist() {
        for h in [
            "set-cookie",
            "www-authenticate",
            "access-control-allow-origin",
        ] {
            assert!(response_blocked(&HeaderName::from_static(h)), "{h}");
        }
        for h in ["content-type", "retry-after", "x-request-id"] {
            assert!(!response_blocked(&HeaderName::from_static(h)), "{h}");
        }
    }

    #[test]
    fn retryable_classification() {
        for s in [408, 409, 425, 429, 500, 502, 503] {
            assert!(retryable(StatusCode::from_u16(s).unwrap()), "{s}");
        }
        for s in [400, 401, 403, 404, 422] {
            assert!(!retryable(StatusCode::from_u16(s).unwrap()), "{s}");
        }
    }
}
