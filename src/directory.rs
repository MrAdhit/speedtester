//! Queries the `speedtest.net` server search API and filters results by place.

use std::fmt;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const SEARCH_URL: &str = "https://www.speedtest.net/api/js/servers";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

const SEARCH_LIMIT: &str = "100";

const USER_AGENT: &str = concat!("speedtest-client/", env!("CARGO_PKG_VERSION"));

#[derive(Clone, Debug, Deserialize)]
pub struct Server {
    /// City name, optionally followed by a comma and region code such as `"New York, NY"`.
    #[serde(rename = "name")]
    pub city: String,
    pub country: String,
    #[serde(rename = "cc")]
    pub country_code: String,
    pub sponsor: String,
    /// Host name and port in `host:port` format.
    pub host: String,
}

impl Server {
    pub fn location(&self) -> String {
        format!("{}, {}", self.city, self.country_code)
    }

    fn is_in(&self, place: &str) -> bool {
        let city = self.city.to_lowercase();
        let country = self.country.to_lowercase();
        let country_code = self.country_code.to_lowercase();

        place.to_lowercase().split(',').map(str::trim).all(|part| {
            part == country
                || part == country_code
                || city
                    .split(", ")
                    .any(|city_part| city_part.starts_with(part))
        })
    }
}

pub enum Place {
    Closest,
    Named(String),
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Place::Closest => formatter.write_str("Closest server"),
            Place::Named(name) => formatter.write_str(name),
        }
    }
}

/// Returns servers matching `place` in the order returned by `SEARCH_URL`.
pub fn find_servers(place: &Place) -> Result<Vec<Server>> {
    match place {
        Place::Closest => search(""),
        Place::Named(name) => find_servers_in(name),
    }
}

fn find_servers_in(place: &str) -> Result<Vec<Server>> {
    let (search_text, has_more_parts) = match place.split_once(',') {
        Some((first_part, _)) => (first_part.trim(), true),
        None => (place.trim(), false),
    };
    if search_text.is_empty() {
        bail!("no place given");
    }

    let found = search(search_text)?;
    let in_place: Vec<Server> = found
        .iter()
        .filter(|server| server.is_in(place))
        .cloned()
        .collect();

    // Keep the unfiltered API results when a single-part query has no `is_in` match, so alternate
    // spellings or non-location matches returned by the API still produce candidates.
    let servers = if in_place.is_empty() && !has_more_parts {
        found
    } else {
        in_place
    };
    if servers.is_empty() {
        bail!("no servers found");
    }
    Ok(servers)
}

fn search(text: &str) -> Result<Vec<Server>> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .user_agent(USER_AGENT)
        .build()
        .new_agent();

    agent
        .get(SEARCH_URL)
        .query("engine", "js")
        .query("limit", SEARCH_LIMIT)
        .query("search", text)
        .call()
        .and_then(|mut response| response.body_mut().read_json())
        .context("the server search on speedtest.net failed")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(city: &str, country: &str, country_code: &str) -> Server {
        Server {
            city: city.to_owned(),
            country: country.to_owned(),
            country_code: country_code.to_owned(),
            sponsor: String::new(),
            host: String::new(),
        }
    }

    #[test]
    fn a_place_matches_by_city_state_and_country() {
        let new_york = server("New York, NY", "United States", "US");
        for place in [
            "New York",
            "new york, us",
            "New York, NY",
            "United States",
            "US",
        ] {
            assert!(new_york.is_in(place), "{place} should match");
        }
        assert!(!new_york.is_in("New York, GB"));
        assert!(!new_york.is_in("York"));
    }

    #[test]
    fn a_country_tells_cities_with_the_same_name_apart() {
        assert!(server("Sydney", "Australia", "AU").is_in("Sydney, AU"));
        assert!(!server("Sydney, NS", "Canada", "CA").is_in("Sydney, AU"));
    }
}
