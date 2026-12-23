//! Discovers reachable servers for each `Place` and tests each place sequentially.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Result, bail};

use crate::directory::{Place, find_servers};
use crate::measurement::{Direction, measure_speed};
use crate::results::{Results, ServerResult, Speed};
use crate::selection::{ReachableServer, rank_by_latency};

pub struct TestPlan {
    pub places: Vec<Place>,
    pub servers_per_place: usize,
    /// Drops later places whose lowest-latency server has the same `Server::location` as an
    /// earlier place's lowest-latency server. Places that failed discovery are kept.
    pub skip_repeated_cities: bool,
}

/// `Ok` servers are sorted by ascending latency.
struct PlaceServers {
    place_name: String,
    servers: Result<Vec<ReachableServer>>,
}

/// Connection counts from the peak sample of the previous finished measurement in each direction.
struct StartingConnections {
    download: usize,
    upload: usize,
}

/// Discovers servers for `plan`, replaces `results`, and tests each server sequentially.
pub async fn run_tests(plan: TestPlan, results: Arc<Results>) {
    let mut places = find_all_servers(plan.places, plan.servers_per_place).await;
    if plan.skip_repeated_cities {
        remove_repeated_cities(&mut places);
    }

    let rows = places
        .iter()
        .flat_map(|place| initial_rows(place, plan.servers_per_place));
    results.replace_all(rows.collect());

    // Run tests sequentially so concurrent transfers do not share link bandwidth.
    let mut connections = StartingConnections {
        download: 1,
        upload: 1,
    };
    let mut next_row = 0;
    for place in places {
        let Ok(mut servers) = place.servers else {
            next_row += 1; // Skip the single error row for this place.
            continue;
        };
        let replacements = servers.split_off(plan.servers_per_place.min(servers.len()));
        let row_count = servers.len();
        test_place(servers, replacements, &mut connections, &results, next_row).await;
        next_row += row_count;
    }
}

/// Runs server search and latency checks for all places concurrently before testing begins.
async fn find_all_servers(places: Vec<Place>, servers_per_place: usize) -> Vec<PlaceServers> {
    let searches: Vec<_> = places
        .into_iter()
        .map(|place| {
            let place_name = place.to_string();
            (
                place_name,
                tokio::spawn(find_reachable_servers(place, servers_per_place)),
            )
        })
        .collect();

    let mut found = Vec::with_capacity(searches.len());
    for (place_name, search) in searches {
        let servers = search.await.unwrap_or_else(|error| Err(error.into()));
        found.push(PlaceServers {
            place_name,
            servers,
        });
    }
    found
}

async fn find_reachable_servers(
    place: Place,
    servers_per_place: usize,
) -> Result<Vec<ReachableServer>> {
    let candidates = tokio::task::spawn_blocking(move || find_servers(place)).await??;
    let is_only_candidate = candidates.len() == 1;
    let servers = rank_by_latency(candidates, servers_per_place).await;
    if servers.is_empty() {
        if is_only_candidate {
            bail!("the server did not answer");
        }
        bail!("none of the servers answered");
    }
    Ok(servers)
}

fn remove_repeated_cities(places: &mut Vec<PlaceServers>) {
    let mut seen_cities = HashSet::new();
    places.retain(|place| match &place.servers {
        Ok(servers) => seen_cities.insert(servers[0].server.location.clone()),
        Err(_) => true,
    });
}

fn initial_rows(place: &PlaceServers, servers_per_place: usize) -> Vec<ServerResult> {
    match &place.servers {
        Ok(servers) => servers
            .iter()
            .take(servers_per_place)
            .map(waiting_row)
            .collect(),
        Err(error) => vec![ServerResult {
            location: place.place_name.clone(),
            error: Some(error.to_string()),
            ..ServerResult::default()
        }],
    }
}

fn waiting_row(server: &ReachableServer) -> ServerResult {
    ServerResult {
        location: server.server.location.clone(),
        server: server.server.sponsor.clone(),
        latency: Some(server.latency),
        ..ServerResult::default()
    }
}

/// Tests `servers` starting at `first_row`, substituting from `replacements` on errors.
async fn test_place(
    servers: Vec<ReachableServer>,
    replacements: Vec<ReachableServer>,
    connections: &mut StartingConnections,
    results: &Results,
    first_row: usize,
) {
    let mut replacements = replacements.into_iter();
    for (row, mut server) in (first_row..).zip(servers) {
        while let Err(error) = test_server(&server, connections, results, row).await {
            let Some(replacement) = replacements.next() else {
                results.update(row, |result| result.error = Some(error.to_string()));
                break;
            };
            results.update(row, |result| *result = waiting_row(&replacement));
            server = replacement;
        }
    }
}

async fn test_server(
    server: &ReachableServer,
    connections: &mut StartingConnections,
    results: &Results,
    row: usize,
) -> Result<()> {
    let host = &server.server.host;
    let latency = server.latency;

    let show_sample = |speed| {
        results.update(row, |result| result.download = Speed::Measuring(speed));
    };
    let download = measure_speed(
        host,
        latency,
        Direction::Download,
        connections.download,
        show_sample,
    )
    .await?;
    connections.download = download.connections_at_peak;
    results.update(row, |result| result.download = Speed::Measured(download));

    let show_sample = |speed| {
        results.update(row, |result| result.upload = Speed::Measuring(speed));
    };
    let upload = measure_speed(
        host,
        latency,
        Direction::Upload,
        connections.upload,
        show_sample,
    )
    .await?;
    connections.upload = upload.connections_at_peak;
    results.update(row, |result| result.upload = Speed::Measured(upload));

    Ok(())
}
