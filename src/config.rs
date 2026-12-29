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
    /// Shared key the LyHost backend sends as `X-Service-Key`. Unset turns
    /// service calls off.
    pub service_key: Option<String>,
    /// The webhook the outbox dispatcher POSTs to. Unset turns the
    /// dispatcher off.
    pub webhook: Option<WebhookConfig>,
}

/// Where the outbox dispatcher delivers webhook events, and the HMAC
/// secret it signs them with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookConfig {
    pub url: String,
    pub secret: String,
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
            // Trimmed like the header it is compared with.
            service_key: get("SERVICE_KEY")
                .map(|key| key.trim().to_string())
                .filter(|key| !key.is_empty()),
            webhook: read_webhook(get)?,
        })
    }
}

fn read_webhook(
    get: impl Fn(&str) -> Option<String>,
) -> Result<Option<WebhookConfig>, ConfigError> {
    let url = get("LYHOST_WEBHOOK_URL").filter(|value| !value.trim().is_empty());
    let secret = get("LYHOST_WEBHOOK_SECRET").filter(|value| !value.trim().is_empty());
    match (url, secret) {
        (None, None) => Ok(None),
        (Some(_), None) => Err(ConfigError::Missing("LYHOST_WEBHOOK_SECRET")),
        (None, Some(_)) => Err(ConfigError::Missing("LYHOST_WEBHOOK_URL")),
        (Some(url), Some(secret)) => {
            let parsed = reqwest::Url::parse(&url).map_err(|_| ConfigError::Invalid {
                name: "LYHOST_WEBHOOK_URL",
                value: url.clone(),
            })?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err(ConfigError::Invalid {
                    name: "LYHOST_WEBHOOK_URL",
                    value: url.clone(),
                });
            }
            Ok(Some(WebhookConfig {
                url: url.trim().to_string(),
                secret: secret.trim().to_string(),
            }))
        }
    }
}

/// A browser origin exactly as browsers serialize it in the `Origin` header,
/// which CORS compares byte for byte: `scheme://host[:port]`, lowercase host,
/// and no default port (`:443` for https, `:80` for http), path, trailing slash
/// or wildcard. Anything else could never match a request.
fn is_origin(value: &str) -> bool {
    let Some((scheme, authority)) = value.split_once("://") else {
        return false;
    };
    let default_port = match scheme {
        "http" => "80",
        "https" => "443",
        _ => return false,
    };
    let (host, port) = match authority.rsplit_once(':') {
        // An IPv6 host such as `[::1]` has colons of its own.
        Some((host, port)) if !port.contains(']') => (host, Some(port)),
        _ => (authority, None),
    };
    let host_ok = if let Some(ip) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        !ip.is_empty()
            && ip
                .chars()
                .all(|c| (c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) || c == ':' || c == '.')
    } else {
        !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
    };
    let port_ok = match port {
        None => true,
        Some(port) => {
            port != default_port
                && !port.starts_with('0')
                && port.parse::<u16>().is_ok_and(|port| port > 0)
        }
    };
    host_ok && port_ok
}
