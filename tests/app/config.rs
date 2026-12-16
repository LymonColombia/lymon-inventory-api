use std::collections::HashMap;

use lymon_inventory_api::config::{Config, ConfigError};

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
    assert!(!config.legacy_permissions);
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
        ("LEGACY_PERMISSIONS", "true"),
    ]);
    let config = load(&vars).unwrap();
    assert_eq!(config.port, 9000);
    assert_eq!(
        config.cors_origins,
        ["http://localhost:4200", "https://app.lymon.co"]
    );
    assert!(config.legacy_permissions);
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
        ("LEGACY_PERMISSIONS", "yes"),
        ("CORS_ORIGINS", "http://bad\norigin"),
    ] {
        let mut vars = REQUIRED.to_vec();
        vars.push((name, value));
        assert!(
            matches!(load(&vars), Err(ConfigError::Invalid { name: n, .. }) if n == name),
            "{name}"
        );
    }
}
