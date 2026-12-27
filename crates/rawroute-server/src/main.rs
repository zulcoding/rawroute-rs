use axum::serve::ListenerExt;
use rawroute_server::{app, hyper_client, AppState};
use std::time::Duration;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tokio::main(flavor = "multi_thread")]
async fn main() -> anyhow::Result<()> {
    let upstream_base = std::env::var("RAWROUTE_UPSTREAM_BASE")
        .unwrap_or_else(|_| "https://api.openai.com".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let state = AppState {
        client: hyper_client(),
        upstream_base,
        idle_timeout: Duration::from_secs(120),
    };
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await?;
    println!("rawroute-rs listening on :{port}");
    axum::serve(
        listener.tap_io(|s| {
            let _ = s.set_nodelay(true);
        }),
        app(state),
    )
    .await?;
    Ok(())
}
