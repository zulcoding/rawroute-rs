//! Slice 2: native passthrough kernel, benchmark-ready.
//! Fast path = byte passthrough for compatible protocols; translation path
//! comes later and stays separate. Idle timeout only — long reasoning
//! streams stay alive while bytes flow. Header isolation: client cookies
//! never reach providers, provider Set-Cookie never reaches clients
//! (ChatGPT-review P1, rechecked 2026-12-27). Failure contract mirrors the
//! Bun gateway ACP slice: x-rawroute-retryable 1|0, anti-spoof both ways.
use axum::{
    body::Body,
    extract::{OriginalUri, State},
    http::{header::HeaderName, HeaderMap, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures::StreamExt;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct AppState {
    pub client: reqwest::Client,
    pub upstream_base: String,
    pub idle_timeout: Duration,
}

/// Headers that must never cross the gateway in either direction:
/// hop-by-hop (RFC 9110 §7.6.1), cookies (P1 isolation), framing headers
/// the HTTP stack owns, and our own markers (anti-spoof).
fn is_blocked(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "connection"
            | "keep-alive"
            | "proxy-connection"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "proxy-authorization"
            | "proxy-authenticate"
            | "cookie"
            | "set-cookie"
            | "host"
            | "content-length"
            | "x-rawroute-path"
            | "x-rawroute-retryable"
    )
}

/// Retryable = transient upstream condition an agent client may retry:
/// 408/409/425/429 and 5xx. Auth/validation 4xx are terminal.
fn retryable(status: StatusCode) -> bool {
    matches!(status.as_u16(), 408 | 409 | 425 | 429) || status.is_server_error()
}

async fn capabilities() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "service": "rawroute-rs",
        "slice": "2 passthrough-kernel",
        "protocols": ["openai-responses-passthrough", "openai-chat-passthrough"],
        "rules_engine": "quickjs",
        "header_isolation": ["cookie", "set-cookie"],
        "failure_contract": {"header": "x-rawroute-retryable", "values": ["1", "0"]},
        "streaming": {"idle_timeout_secs": 120, "total_timeout": null}
    }))
}

/// Byte-faithful passthrough for compatible protocols: body (incl.
/// prompt_cache_key, reasoning items, tool definitions) forwarded untouched
/// (zero-copy Bytes), safe headers forwarded, response streamed chunk by
/// chunk as it arrives — never buffered, never re-serialized.
async fn passthrough(
    State(state): State<Arc<AppState>>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let path = uri.path();
    let url = match uri.query() {
        Some(q) => format!("{}{path}?{q}", state.upstream_base.trim_end_matches('/')),
        None => format!("{}{path}", state.upstream_base.trim_end_matches('/')),
    };
    let mut req = state.client.request(method, &url);
    for (name, value) in headers.iter() {
        if !is_blocked(name) {
            req = req.header(name, value);
        }
    }
    if !body.is_empty() {
        req = req.body(body);
    }
    let upstream = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            let mut resp = (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({"error": {
                    "message": format!("upstream unreachable: {e}"),
                    "type": "rawroute_upstream_error", "retryable": true}})),
            )
                .into_response();
            resp.headers_mut()
                .insert("x-rawroute-retryable", HeaderValue::from_static("1"));
            resp.headers_mut()
                .insert("x-rawroute-path", HeaderValue::from_static("passthrough"));
            return resp;
        }
    };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let mut response_headers = HeaderMap::new();
    for (name, value) in upstream.headers().iter() {
        if !is_blocked(name) {
            response_headers.append(name.clone(), value.clone());
        }
    }
    // Preserve upstream Retry-After verbatim; never invent one.
    let idle = state.idle_timeout;
    let stream = futures::stream::unfold(upstream.bytes_stream(), move |mut s| async move {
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
    *response.headers_mut() = response_headers;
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
    fn blocked_headers_cover_p1_and_hop_by_hop() {
        for h in [
            "cookie",
            "set-cookie",
            "connection",
            "transfer-encoding",
            "host",
            "content-length",
            "x-rawroute-retryable",
            "x-rawroute-path",
        ] {
            assert!(is_blocked(&HeaderName::from_static(h)), "{h} must block");
        }
        for h in [
            "authorization",
            "content-type",
            "openai-beta",
            "retry-after",
        ] {
            assert!(!is_blocked(&HeaderName::from_static(h)), "{h} must pass");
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
