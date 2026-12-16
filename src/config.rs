//! Settings read once at startup from the environment (and `.env` in development).

/// Everything the API needs to run. Built by [`Config::from_env`]; a missing or
/// malformed value stops the server before it accepts requests.
#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub port: u16,
    /// HS256 secret LyHost signs its access tokens with.
    pub jwt_secret: String,
    /// Origins allowed by CORS. Empty allows none.
    pub cors_origins: Vec<String>,
    /// Accept LyHost's `PROPERTY_VIEW` / `PROPERTY_EDIT` as the `INVENTORY_*`
    /// permissions until LyHost seeds the new ones.
    pub legacy_permissions: bool,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("{name} is not valid: {value}")]
    Invalid { name: &'static str, value: String },
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// Builds the config from any source of variables, so tests don't touch
    /// the process environment.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let required = |name: &'static str| {
            get(name)
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::Missing(name))
        };
        let port = match get("PORT") {
            None => 8080,
            Some(value) => value.trim().parse().map_err(|_| ConfigError::Invalid {
                name: "PORT",
                value,
            })?,
        };
        let legacy_permissions = match get("LEGACY_PERMISSIONS").as_deref().map(str::trim) {
            None | Some("") | Some("false") => false,
            Some("true") => true,
            Some(other) => {
                return Err(ConfigError::Invalid {
                    name: "LEGACY_PERMISSIONS",
                    value: other.to_string(),
                });
            }
        };
        let cors_origins = get("CORS_ORIGINS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                if is_origin(origin) {
                    Ok(origin.to_string())
                } else {
                    Err(ConfigError::Invalid {
                        name: "CORS_ORIGINS",
                        value: origin.to_string(),
                    })
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            port,
            jwt_secret: required("LYHOST_JWT_SECRET")?,
            cors_origins,
            legacy_permissions,
        })
    }
}

/// A browser origin as it arrives in the `Origin` header, which CORS compares
/// exactly: `scheme://host[:port]`, with no path, trailing slash or wildcard.
fn is_origin(value: &str) -> bool {
    let Some((scheme, host)) = value.split_once("://") else {
        return false;
    };
    matches!(scheme, "http" | "https")
        && !host.is_empty()
        && !host.contains(['/', '*', '?', '#', '@'])
        && value.parse::<axum::http::HeaderValue>().is_ok()
}
