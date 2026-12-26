//! Parity: upstream tests/unit/gateway/stream-usage.test.ts +
//! prompt-cache.test.ts behaviors — body (incl. prompt_cache_key) reaches
//! upstream byte-identical, SSE response (incl. final usage) returns
//! byte-identical.
use axum::{body::Bytes, routing::post, Router};
use rawroute_server::{app, AppState};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SSE: &str = "data: {\"type\":\"response.created\"}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"usage\":{\"input_tokens\":100,\"output_tokens\":10,\"input_tokens_details\":{\"cached_tokens\":90}}}}\n\ndata: [DONE]\n\n";

#[tokio::test]
async fn responses_passthrough_is_byte_faithful() {
    let seen: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let upstream = Router::new().route(
        "/v1/responses",
        post(move |body: Bytes| {
            let seen = seen2.clone();
            async move {
                *seen.lock().unwrap() = body.to_vec();
                ([("content-type", "text/event-stream")], SSE)
            }
        }),
    );
    let up_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let up_addr = up_listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(up_listener, upstream).await.unwrap() });

    let state = AppState {
        client: reqwest::Client::new(),
        upstream_base: format!("http://{up_addr}"),
        idle_timeout: Duration::from_secs(5),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app(state)).await.unwrap() });

    let request_body = r#"{"model":"gpt-6.2-sol","prompt_cache_key":"sess-1","reasoning":{"effort":"xhigh"},"input":"hi","stream":true}"#;
    let resp = reqwest::Client::new()
        .post(format!("http://{addr}/v1/responses"))
        .header("content-type", "application/json")
        .header("authorization", "Bearer test")
        .body(request_body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()["x-rawroute-path"], "passthrough");
    let text = resp.text().await.unwrap();
    assert_eq!(text, SSE, "SSE incl. usage must be byte-identical");
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        request_body.as_bytes(),
        "upstream must receive identical body incl. prompt_cache_key"
    );
}
