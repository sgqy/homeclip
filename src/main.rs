//! Homeclip's single-process HTTP server.

mod app;
mod db;
mod error;
mod events;
mod files;
mod messages;
mod state;

#[cfg(test)]
mod tests;

use std::{env, net::SocketAddr, path::PathBuf, time::Duration};

use anyhow::Context;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let address: SocketAddr = env::var("HOMECLIP_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()
        .context("parsing HOMECLIP_BIND")?;
    if env::args().nth(1).as_deref() == Some("--healthcheck") {
        return healthcheck(address);
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "homeclip=info".into()),
        )
        .init();
    let directory = PathBuf::from(env::var("HOMECLIP_DATA").unwrap_or_else(|_| "data".into()));
    let web_root = PathBuf::from(env::var("HOMECLIP_WEB").unwrap_or_else(|_| "web/dist".into()));
    let state = state::AppState::open(&directory)?;
    let stopping = state.stopping.clone();
    let listener = tokio::net::TcpListener::bind(address).await?;
    tracing::info!(%address, "homeclip is listening");
    axum::serve(listener, app::router(state, &web_root))
        .with_graceful_shutdown(async move {
            shutdown().await;
            // Close SSE streams so graceful shutdown does not wait on them forever.
            stopping.send_replace(true);
        })
        .await?;
    Ok(())
}

/// Used by the Docker HEALTHCHECK, since the scratch image has no curl.
fn healthcheck(mut address: SocketAddr) -> anyhow::Result<()> {
    use std::io::{Read, Write};
    if address.ip().is_unspecified() {
        address.set_ip(std::net::Ipv4Addr::LOCALHOST.into());
    }
    let mut stream = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream
        .write_all(b"GET /api/health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")?;
    let mut head = [0; 12];
    stream.read_exact(&mut head)?;
    anyhow::ensure!(head.ends_with(b" 200"), "healthcheck failed");
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate()).expect("listening for SIGTERM");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = terminate.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
