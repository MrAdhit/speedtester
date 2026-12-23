//! Finds servers for a `Place` through the `speedtest.net` server search API.

use std::fmt;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const SEARCH_URL: &str = "https://www.speedtest.net/api/js/servers";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

const SEARCH_LIMIT: &str = "100";

const USER_AGENT: &str = concat!("speedtest-client/", env!("CARGO_PKG_VERSION"));

pub struct Server {
    /// `"{city}, {country_code}"`, or the address string for `Place::Address`.
    pub location: String,
    /// Empty for `Place::Address`.
    pub sponsor: String,
    /// Server address in `host:port` format.
    pub host: String,
}

#[derive(Clone, Debug, Deserialize)]
struct ListedServer {
    /// City name, optionally followed by `", "` and a region code such as `"New York, NY"`.
    #[serde(rename = "name")]
    city: String,
    country: String,
    #[serde(rename = "cc")]
    country_code: String,
    sponsor: String,
    host: String,
}

impl ListedServer {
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

impl From<ListedServer> for Server {
    fn from(listed: ListedServer) -> Self {
        Self {
            location: format!("{}, {}", listed.city, listed.country_code),
            sponsor: listed.sponsor,
            host: listed.host,
        }
    }
}

pub enum Place {
    Closest,
    Named(String),
    /// Single server in `host:port` format.
    Address(String),
}

impl Place {
    /// Text ending in `:` and a valid `u16` port is treated as `Place::Address` because place
    /// names contain no colons.
    pub fn from_argument(text: String) -> Self {
        let port = text.rsplit_once(':').map(|(_, port)| port.parse::<u16>());
        match port {
            Some(Ok(_)) => Self::Address(text),
            _ => Self::Named(text),
        }
    }
}

impl fmt::Display for Place {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Place::Closest => formatter.write_str("Closest server"),
            Place::Named(text) | Place::Address(text) => formatter.write_str(text),
        }
    }
}

/// Returns servers matching `place` in `SEARCH_URL` order, or one `Server` for `Place::Address`.
pub fn find_servers(place: Place) -> Result<Vec<Server>> {
    let listed_servers = match place {
        Place::Closest => search("")?,
        Place::Named(name) => find_servers_in(&name)?,
        Place::Address(address) => {
            return Ok(vec![Server {
                location: address.clone(),
                sponsor: String::new(),
                host: address,
            }]);
        }
    };
    Ok(listed_servers.into_iter().map(Server::from).collect())
}

fn find_servers_in(place: &str) -> Result<Vec<ListedServer>> {
    let (search_text, has_more_parts) = match place.split_once(',') {
        Some((first_part, _)) => (first_part.trim(), true),
        None => (place.trim(), false),
    };
    if search_text.is_empty() {
        bail!("no place given");
    }

    let found = search(search_text)?;
    let in_place: Vec<ListedServer> = found
        .iter()
        .filter(|server| server.is_in(place))
        .cloned()
        .collect();

    // Keep the unfiltered `found` results when a single-part query has no `is_in` match so
    // alternate spellings or non-location matches from `SEARCH_URL` still produce candidates.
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

fn search(text: &str) -> Result<Vec<ListedServer>> {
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

    fn server(city: &str, country: &str, country_code: &str) -> ListedServer {
        ListedServer {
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

    #[test]
    fn text_with_a_port_is_an_address() {
        let is_address =
            |text: &str| matches!(Place::from_argument(text.to_owned()), Place::Address(_));
        for address in [
            "speed.example.com:8080",
            "192.0.2.1:80",
            "[2001:db8::1]:8080",
        ] {
            assert!(is_address(address), "{address} should be an address");
        }
        for name in ["Tokyo", "Sydney, AU", "St. Louis", "example.com:http"] {
            assert!(!is_address(name), "{name} should be a name");
        }
    }
}
