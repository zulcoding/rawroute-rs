use rawroute_server::{app, AppState};
use std::time::Duration;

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
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    println!("rawroute-rs listening on :{port}");
    axum::serve(listener, app(state)).await?;
    Ok(())
}
