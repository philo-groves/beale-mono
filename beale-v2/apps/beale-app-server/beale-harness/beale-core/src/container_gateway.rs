//! Worker route for containers that reach the host through a gateway.
//!
//! Inside a container, loopback is the container itself, so workers address
//! the leader as `CONTAINER_HOST_ALIAS` on the leader's port. Docker Desktop
//! forwards that alias to the host's loopback listener. A gateway engine maps
//! it to its bridge gateway when the container is created, so the host also
//! listens there, serving only the worker route. That route accepts only
//! per-attempt worker credentials; the host control API stays on loopback.
//! This is host-local routing, not an isolation boundary.
use axum::Router;
use beale_fleet::docker::{Docker, HostAccess};
use std::{net::SocketAddr, time::Duration};

const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(300);

/// Serves `router` on the container-facing gateway at `port` for as long as
/// the engine needs that route. Detection is retried with backoff.
pub async fn serve(docker: Docker, port: u16, router: Router) {
    let mut retry = FIRST_RETRY;
    let mut reported = false;
    loop {
        match docker.host_access().await {
            Ok(HostAccess::Desktop | HostAccess::PodmanRootless) => return,
            Ok(HostAccess::Gateway(gateway)) => {
                let addr = SocketAddr::from((gateway, port));
                match tokio::net::TcpListener::bind(addr).await {
                    Ok(listener) => {
                        beale_host_log::info!("container worker route listening on {addr}");
                        retry = FIRST_RETRY;
                        if let Err(error) = axum::serve(listener, router.clone()).await {
                            beale_host_log::error!("container worker route stopped: {error}");
                        }
                    }
                    Err(error) => {
                        beale_host_log::error!(
                            "container worker route cannot listen on {addr}: {error}"
                        );
                    }
                }
            }
            Err(error) => {
                // Container engines are optional; report absence once, then retry quietly.
                if !reported {
                    beale_host_log::info!(
                        "Container engine is unavailable; worker route is not serving: {error:#}"
                    );
                    reported = true;
                }
            }
        }
        tokio::time::sleep(retry).await;
        retry = (retry * 2).min(MAX_RETRY);
    }
}
