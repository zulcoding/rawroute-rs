//! Slice 0/1: native Responses passthrough kernel.
//! Fast path = byte passthrough for compatible protocols; translation path
//! comes later and stays separate. Idle timeout only — long reasoning
//! streams stay alive while bytes flow.
use axum::{
    body::Body,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures::StreamExt;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
struct AppState {
    client: reqwest::Client,
    upstream_base: String,
    idle_timeout: Duration,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let upstream_base = std::env::var("RAWROUTE_UPSTREAM_BASE")
        .unwrap_or_else(|_| "https://api.openai.com".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let state = AppState {
        client: reqwest::Client::builder()
            .pool_max_idle_per_host(32)
            .tcp_nodelay(true)
            .build()?,
        upstream_base,
        idle_timeout: Duration::from_secs(120),
    };
    let app = Router::new()
        .route(
            "/api/live",
            get(|| async { Json(serde_json::json!({"status":"ok","service":"rawroute-rs"})) }),
        )
        .route("/rawroute/v1/capabilities", get(capabilities))
        .route("/v1/responses", post(responses_passthrough))
        .with_state(Arc::new(state));
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    println!("rawroute-rs listening on :{port}");
    axum::serve(listener, app).await?;
    Ok(())
}

async fn capabilities() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "service": "rawroute-rs",
        "slice": "0/1 responses-passthrough",
        "protocols": ["openai-responses-passthrough"],
        "rules_engine": "quickjs",
        "streaming": {"idle_timeout_secs": 120, "total_timeout": null}
    }))
}

/// Byte-faithful passthrough: body (incl. prompt_cache_key, reasoning items,
/// tool definitions) is forwarded untouched; response bytes stream back
/// as they arrive. Only the usage tail will be parsed in a later slice.
async fn responses_passthrough(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> Response {
    let url = format!("{}/v1/responses", state.upstream_base.trim_end_matches('/'));
    let mut req = state
        .client
        .post(&url)
        .header("content-type", "application/json")
        .body(body.to_vec());
    if let Some(auth) = headers.get("authorization") {
        req = req.header("authorization", auth.clone());
    }
    let upstream =
        match req.send().await {
            Ok(r) => r,
            Err(e) => return (
                StatusCode::BAD_GATEWAY,
                Json(
                    serde_json::json!({"error": {"message": format!("upstream unreachable: {e}"),
                "type": "rawroute_upstream_error", "retryable": true}}),
                ),
            )
                .into_response(),
        };
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = upstream.headers().get("content-type").cloned();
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
    if let Some(ct) = content_type {
        response.headers_mut().insert("content-type", ct);
    }
    response
        .headers_mut()
        .insert("x-rawroute-path", "passthrough".parse().unwrap());
    response
}
