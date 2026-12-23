//! Pings candidate servers concurrently and returns reachable servers sorted by latency.

use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::{Instant, timeout_at};

use crate::connection::ServerConnection;
use crate::directory::Server;

/// Minimum number of leading candidates pinged when `2 * wanted` is smaller, leaving spare
/// servers for latency selection and replacements.
const FEWEST_CANDIDATES: usize = 10;

const PINGS_PER_SERVER: usize = 5;
const PING_TIMEOUT: Duration = Duration::from_secs(5);

pub struct ReachableServer {
    pub server: Server,
    pub latency: Duration,
}

/// Pings up to `FEWEST_CANDIDATES.max(2 * wanted)` leading candidates concurrently and returns
/// those that respond, sorted by ascending latency.
///
/// Once `wanted` servers have responded, `deadline` is capped at twice the elapsed time from
/// `started` so close competitors can finish without waiting for unresponsive servers until
/// `PING_TIMEOUT`.
pub async fn rank_by_latency(candidates: Vec<Server>, wanted: usize) -> Vec<ReachableServer> {
    let started = Instant::now();
    let mut deadline = started + PING_TIMEOUT;

    let mut pings = JoinSet::new();
    for server in candidates
        .into_iter()
        .take(FEWEST_CANDIDATES.max(2 * wanted))
    {
        pings.spawn(ping(server));
    }

    let mut reachable: Vec<ReachableServer> = Vec::new();
    while let Ok(Some(ping)) = timeout_at(deadline, pings.join_next()).await {
        let Ok(Some(server)) = ping else { continue };
        reachable.push(server);
        if reachable.len() == wanted {
            deadline = deadline.min(started + 2 * started.elapsed());
        }
    }

    reachable.sort_by_key(|server| server.latency);
    reachable
}

async fn ping(server: Server) -> Option<ReachableServer> {
    let connection = ServerConnection::open(&server.host).await.ok()?;
    let latency = connection.measure_latency(PINGS_PER_SERVER).await.ok()?;
    Some(ReachableServer { server, latency })
}
