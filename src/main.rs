mod connection;
mod directory;
mod measurement;
mod results;
mod runner;
mod selection;
mod stability;
mod ui;

use std::io::{IsTerminal, stdin, stdout};
use std::process::{ExitCode, exit};
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;

use directory::Place;
use results::{Results, ServerResult, UNSTABLE_NOTE};
use runner::TestPlan;
use ui::Outcome;

/// Tested after `Place::Closest` when no `PLACE` arguments are given.
const DEFAULT_PLACES: [&str; 6] = [
    "Singapore",
    "Tokyo, JP",
    "Sydney, AU",
    "Frankfurt, DE",
    "New York, US",
    "São Paulo, BR",
];

/// Matches `SIGINT` (`128 + 2`) when the user quits early.
const EXIT_CODE_INTERRUPTED: i32 = 130;

/// Measure download and upload speed to Ookla servers or to a speedtester-server
#[derive(Parser)]
#[command(version)]
struct Arguments {
    /// Cities, countries, or server addresses in host:port format
    ///
    /// Example: Tokyo "New York" Germany "Sydney, AU" speed.example.com:8080
    ///
    /// When omitted, tests the closest servers, then Singapore, "Tokyo, JP", "Sydney, AU",
    /// "Frankfurt, DE", "New York, US", and "São Paulo, BR". A later default place is skipped when
    /// its lowest-latency server has the same city and country code as an earlier place's
    /// lowest-latency server.
    #[arg(value_name = "PLACE")]
    places: Vec<String>,

    /// Number of servers to test in each place
    #[arg(
        short,
        long,
        value_name = "COUNT",
        default_value_t = 3,
        value_parser = clap::value_parser!(u8).range(1..=50)
    )]
    servers: u8,
}

#[tokio::main]
async fn main() -> Result<ExitCode> {
    let arguments = Arguments::parse();
    let use_default_places = arguments.places.is_empty();
    let places: Vec<Place> = if use_default_places {
        let default_places = DEFAULT_PLACES.map(|name| Place::Named(name.to_owned()));
        [Place::Closest].into_iter().chain(default_places).collect()
    } else {
        arguments
            .places
            .into_iter()
            .map(Place::from_argument)
            .collect()
    };
    let servers_per_place = usize::from(arguments.servers);
    let most_rows = places.len() * servers_per_place;

    let results = Arc::new(Results::new(&places));
    let plan = TestPlan {
        places,
        servers_per_place,
        skip_repeated_cities: use_default_places,
    };
    let tests = tokio::spawn(runner::run_tests(plan, Arc::clone(&results)));

    if stdin().is_terminal() && stdout().is_terminal() {
        if ui::show_until_finished(&results, most_rows, &tests)? == Outcome::Quit {
            // Exit directly so the Tokio runtime does not wait for running blocking server
            // searches to finish.
            exit(EXIT_CODE_INTERRUPTED);
        }
        tests.await?;
    } else {
        tests.await?;
        print_as_plain_text(&results.lock());
    }

    let has_error = results.lock().iter().any(|result| result.error.is_some());
    Ok(if has_error {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn print_as_plain_text(results: &[ServerResult]) {
    println!("Location\tServer\tLatency\tDownload\tUpload");
    for result in results {
        match &result.error {
            Some(error) => println!("{}\t{error}", result.location),
            None => println!(
                "{}\t{}\t{}\t{}\t{}",
                result.location,
                result.server,
                result.latency_text(),
                result.download,
                result.upload
            ),
        }
    }
    if results.iter().any(ServerResult::is_unstable) {
        println!("{UNSTABLE_NOTE}");
    }
}
