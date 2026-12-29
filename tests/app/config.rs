use std::collections::HashMap;

use lymon_inventory_api::config::{Config, ConfigError, WebhookConfig};

fn load(vars: &[(&str, &str)]) -> Result<Config, ConfigError> {
    let vars: HashMap<String, String> = vars
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    Config::from_lookup(|name| vars.get(name).cloned())
}

const REQUIRED: [(&str, &str); 2] = [
    ("DATABASE_URL", "postgres://localhost/inventory"),
    ("LYHOST_JWT_SECRET", "secret"),
];

#[test]
fn defaults_fill_the_optional_values() {
    let config = load(&REQUIRED).unwrap();
    assert_eq!(config.port, 8080);
    assert!(config.cors_origins.is_empty());
}

#[test]
fn reads_every_value() {
    let mut vars = REQUIRED.to_vec();
    vars.extend([
        ("PORT", "9000"),
        (
            "CORS_ORIGINS",
            "http://localhost:4200, https://app.lymon.co ,",
        ),
    ]);
    let config = load(&vars).unwrap();
    assert_eq!(config.port, 9000);
    assert_eq!(
        config.cors_origins,
        ["http://localhost:4200", "https://app.lymon.co"]
    );
}

#[test]
fn a_missing_or_blank_required_value_stops_startup() {
    assert_eq!(
        load(&[("DATABASE_URL", "postgres://x")]).unwrap_err(),
        ConfigError::Missing("LYHOST_JWT_SECRET")
    );
    assert_eq!(
        load(&[("DATABASE_URL", " "), ("LYHOST_JWT_SECRET", "s")]).unwrap_err(),
        ConfigError::Missing("DATABASE_URL")
    );
}

#[test]
fn a_malformed_value_stops_startup() {
    for (name, value) in [
        ("PORT", "eighty"),
        ("CORS_ORIGINS", "http://bad\norigin"),
        // The browser sends no trailing slash, so this would never match.
        ("CORS_ORIGINS", "https://app.lymon.co/"),
        // A wildcard can't be part of an origin list.
        ("CORS_ORIGINS", "*"),
        ("CORS_ORIGINS", "app.lymon.co"),
        ("CORS_ORIGINS", "ftp://app.lymon.co"),
        // Browsers drop the default port and lowercase the host.
        ("CORS_ORIGINS", "https://app.lymon.co:443"),
        ("CORS_ORIGINS", "http://app.lymon.co:80"),
        ("CORS_ORIGINS", "https://App.Lymon.co"),
        ("CORS_ORIGINS", "http://localhost:abc"),
        ("CORS_ORIGINS", "http://localhost:0"),
        ("CORS_ORIGINS", "http://localhost:070"),
        ("CORS_ORIGINS", "http://localhost:"),
    ] {
        let mut vars = REQUIRED.to_vec();
        vars.push((name, value));
        assert!(
            matches!(load(&vars), Err(ConfigError::Invalid { name: n, .. }) if n == name),
            "{name}"
        );
    }
}

#[test]
fn accepts_origins_as_browsers_send_them() {
    for origin in [
        "http://localhost:4200",
        "https://app.lymon.co",
        "https://app.lymon.co:8443",
        "http://127.0.0.1:8080",
        "http://[::1]:4200",
    ] {
        let mut vars = REQUIRED.to_vec();
        vars.push(("CORS_ORIGINS", origin));
        assert_eq!(load(&vars).unwrap().cors_origins, [origin], "{origin}");
    }
}

#[test]
fn trims_the_service_key_like_its_header() {
    let mut vars = REQUIRED.to_vec();
    vars.push(("SERVICE_KEY", " dev-key \n"));
    assert_eq!(load(&vars).unwrap().service_key.as_deref(), Some("dev-key"));

    let mut vars = REQUIRED.to_vec();
    vars.push(("SERVICE_KEY", "   "));
    assert_eq!(load(&vars).unwrap().service_key, None);
}

#[test]
fn webhook_absent_by_default() {
    let config = load(&REQUIRED).unwrap();
    assert!(config.webhook.is_none());
}

#[test]
fn reads_the_webhook_pair() {
    let mut vars = REQUIRED.to_vec();
    vars.push(("LYHOST_WEBHOOK_URL", "https://lyhost.co/hooks"));
    vars.push(("LYHOST_WEBHOOK_SECRET", "s3cret"));
    let config = load(&vars).unwrap();
    assert_eq!(
        config.webhook,
        Some(WebhookConfig {
            url: "https://lyhost.co/hooks".into(),
            secret: "s3cret".into(),
        })
    );
}

#[test]
fn a_webhook_half_is_missing() {
    let mut vars = REQUIRED.to_vec();
    vars.push(("LYHOST_WEBHOOK_URL", "https://lyhost.co/hooks"));
    assert_eq!(
        load(&vars).unwrap_err(),
        ConfigError::Missing("LYHOST_WEBHOOK_SECRET")
    );
    let mut vars = REQUIRED.to_vec();
    vars.push(("LYHOST_WEBHOOK_SECRET", "s"));
    assert_eq!(
        load(&vars).unwrap_err(),
        ConfigError::Missing("LYHOST_WEBHOOK_URL")
    );
}

#[test]
fn a_blank_webhook_half_is_missing() {
    let mut vars = REQUIRED.to_vec();
    vars.push(("LYHOST_WEBHOOK_URL", " "));
    assert_eq!(load(&vars).unwrap().webhook, None);
    let mut vars = REQUIRED.to_vec();
    vars.push(("LYHOST_WEBHOOK_URL", "https://lyhost.co/hooks"));
    vars.push(("LYHOST_WEBHOOK_SECRET", " "));
    assert_eq!(
        load(&vars).unwrap_err(),
        ConfigError::Missing("LYHOST_WEBHOOK_SECRET")
    );
}

#[test]
fn an_invalid_webhook_url_stops_startup() {
    for url in ["ftp://lyhost.co", "not a url", "https://"] {
        let mut vars = REQUIRED.to_vec();
        vars.push(("LYHOST_WEBHOOK_URL", url));
        vars.push(("LYHOST_WEBHOOK_SECRET", "s"));
        assert!(
            matches!(load(&vars), Err(ConfigError::Invalid { name: n, .. }) if n == "LYHOST_WEBHOOK_URL"),
            "{url}"
        );
    }
}
