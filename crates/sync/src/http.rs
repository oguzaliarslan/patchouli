//! The HTTP client every request goes through. It uses the system's proxy
//! settings.

use std::sync::LazyLock;
use std::time::Duration;

const USER_AGENT: &str = concat!("Patchouli/", env!("CARGO_PKG_VERSION"));
const TIMEOUT: Duration = Duration::from_secs(30);

/// A client builder with the user agent and a 30 s timeout.
pub fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(TIMEOUT)
}

/// The shared client (cheap to clone).
pub fn client() -> reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> =
        LazyLock::new(|| builder().build().unwrap_or_default());
    CLIENT.clone()
}
