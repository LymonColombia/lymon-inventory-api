//! Who is calling: the [`Principal`] extractor.
//!
//! Users send LyHost's own access token (`Authorization: Bearer <jwt>`). It is
//! checked here with the secret LyHost signs it with; the API never calls
//! LyHost to log in. Known limit: a token stays valid until it expires (15
//! minutes), even if the user's password or roles change in LyHost meanwhile.
//!
//! The LyHost backend calls instead with `X-Service-Key`, naming the tenant and
//! the user it acts for in `X-Tenant-Id`, `X-Actor-Id` and `X-Actor-Email`.

use std::collections::{BTreeSet, HashMap};

use axum::{
    extract::FromRequestParts,
    http::{HeaderMap, header::AUTHORIZATION, request::Parts},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
use serde::Deserialize;
use uuid::Uuid;

use super::{actor::Actor, error::AppError, ids::TenantId, scope::Scope};
use crate::{app::AppState, config::Config};

/// LyHost access tokens live 15 minutes; refresh tokens 7 days. A token that
/// lives longer than this (plus a minute of clock skew) is a refresh token.
const MAX_ACCESS_TOKEN_SECONDS: i64 = 15 * 60 + 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Read the catalog, stock, history, counts and alerts.
    View,
    /// Set up the inventory: items, categories, suppliers, locations, target
    /// quantities and stock templates, including deletes.
    Manage,
    /// Move stock: post operations (receipts, transfers, adjustments, sales,
    /// internal use), restock rooms and run counts.
    Move,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        match self {
            Permission::View => "INVENTORY_VIEW",
            Permission::Manage => "INVENTORY_MANAGE",
            Permission::Move => "INVENTORY_MOVEMENT_CREATE",
        }
    }

    /// The permissions a LyHost permission name grants. `INVENTORY_MANAGE` and
    /// `INVENTORY_MOVEMENT_CREATE` include viewing. Every other LyHost
    /// permission (`PROPERTY_EDIT`, `RESERVATION_VIEW`...) grants nothing here.
    fn from_lyhost(name: &str) -> &'static [Permission] {
        use Permission::*;
        match name {
            "INVENTORY_VIEW" => &[View],
            "INVENTORY_MANAGE" => &[Manage, View],
            "INVENTORY_MOVEMENT_CREATE" => &[Move, View],
            _ => &[],
        }
    }
}

/// The caller of a request, taken from a verified LyHost access token.
#[derive(Debug, Clone)]
pub struct Principal {
    pub tenant_id: TenantId,
    pub actor: Actor,
    pub is_owner: bool,
    /// The LyHost backend, through `X-Service-Key`, rather than a user token.
    pub is_service: bool,
    /// Where each permission applies. A permission that isn't here isn't held.
    grants: HashMap<Permission, Scope>,
}

const SERVICE_KEY: &str = "x-service-key";

fn every_permission() -> HashMap<Permission, Scope> {
    [Permission::View, Permission::Manage, Permission::Move]
        .into_iter()
        .map(|permission| (permission, Scope::Tenant))
        .collect()
}

impl Principal {
    /// The scope the caller holds `permission` in, or 403.
    pub fn require(&self, permission: Permission) -> Result<&Scope, AppError> {
        self.grants.get(&permission).ok_or_else(|| {
            AppError::Forbidden(format!("Requires the {} permission", permission.as_str()))
        })
    }

    pub fn can(&self, permission: Permission) -> bool {
        self.grants.contains_key(&permission)
    }

    /// Verifies a LyHost access token and reads the caller from it.
    pub fn from_token(token: &str, config: &Config) -> Result<Self, AppError> {
        let key = DecodingKey::from_secret(config.jwt_secret.as_bytes());
        let mut validation = Validation::new(Algorithm::HS256);
        // An expired token is rejected at `exp`, with no grace period: LyHost
        // and this API run on synced clocks, and a removed role must stop
        // working when the token LyHost issued for it ends.
        validation.leeway = 0;
        // LyHost issues tokens for its own API and this one alike, with no
        // `aud`. The library would reject any token that has one when no
        // audience is configured, so the check is off on purpose; the shared
        // secret is what ties the token to LyHost.
        validation.validate_aud = false;
        let claims = decode::<Claims>(token, &key, &validation)
            .map_err(|_| AppError::Unauthorized("Invalid or expired token".into()))?
            .claims;

        if claims.kind.as_deref() == Some("guest") {
            return Err(AppError::Unauthorized(
                "Guest tokens can't use the inventory API".into(),
            ));
        }
        if claims.is_refresh_token() {
            return Err(AppError::Unauthorized(
                "Refresh tokens can't be used here".into(),
            ));
        }
        let (Some(user_id), Some(email), Some(tenant_id)) =
            (claims.user_id, claims.email, claims.tenant_id)
        else {
            return Err(AppError::Unauthorized("Not a LyHost staff token".into()));
        };

        let mut grants = if claims.is_owner {
            every_permission()
        } else {
            HashMap::new()
        };
        for assignment in claims.role_assignments {
            let Some(scope) = assignment.scope.into_scope() else {
                continue;
            };
            for name in &assignment.permissions {
                for &permission in Permission::from_lyhost(name) {
                    let merged = match grants.remove(&permission) {
                        Some(held) => held.union(scope.clone()),
                        None => scope.clone(),
                    };
                    grants.insert(permission, merged);
                }
            }
        }

        Ok(Self {
            tenant_id: TenantId(tenant_id),
            actor: Actor {
                id: user_id,
                email: email.trim().to_lowercase(),
            },
            is_owner: claims.is_owner,
            is_service: false,
            grants,
        })
    }
}

impl FromRequestParts<AppState> for Principal {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        if parts.headers.contains_key(SERVICE_KEY) {
            return Principal::from_service_headers(&parts.headers, &state.config);
        }
        let token = bearer_token(&parts.headers)?;
        Principal::from_token(token, &state.config)
    }
}

impl Principal {
    /// The LyHost backend: a matching `X-Service-Key`, and the tenant and user
    /// it acts for. It holds every permission, tenant-wide.
    pub fn from_service_headers(headers: &HeaderMap, config: &Config) -> Result<Self, AppError> {
        let Some(expected) = config.service_key.as_deref() else {
            return Err(AppError::Unauthorized(
                "Service calls are turned off".into(),
            ));
        };
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty())
        };
        if !header(SERVICE_KEY).is_some_and(|key| same_secret(key, expected)) {
            return Err(AppError::Unauthorized("Invalid service key".into()));
        }
        let tenant_id = header("x-tenant-id").and_then(|id| id.parse::<Uuid>().ok());
        let actor_id = header("x-actor-id").and_then(|id| id.parse::<Uuid>().ok());
        let email = header("x-actor-email");
        let (Some(tenant_id), Some(actor_id), Some(email)) = (tenant_id, actor_id, email) else {
            return Err(AppError::Unauthorized(
                "Service calls need X-Tenant-Id, X-Actor-Id and X-Actor-Email".into(),
            ));
        };
        Ok(Self {
            tenant_id: TenantId(tenant_id),
            actor: Actor {
                id: actor_id,
                email: email.to_lowercase(),
            },
            is_owner: false,
            is_service: true,
            grants: every_permission(),
        })
    }
}

/// Compares two secrets in time that doesn't depend on where they differ.
fn same_secret(given: &str, expected: &str) -> bool {
    given.len() == expected.len()
        && given
            .bytes()
            .zip(expected.bytes())
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// The token of `Authorization: Bearer <token>`. The scheme name is
/// case-insensitive (RFC 9110); the token is kept as sent.
fn bearer_token(headers: &HeaderMap) -> Result<&str, AppError> {
    headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().split_once(' '))
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("bearer"))
        .map(|(_, token)| token.trim())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| AppError::Unauthorized("Missing bearer token".into()))
}

/// The claims of a LyHost access token (`JwtPayload` in lymon-backend). User
/// fields are optional so a guest token fails with a clear message.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    #[serde(rename = "type")]
    kind: Option<String>,
    user_id: Option<Uuid>,
    email: Option<String>,
    tenant_id: Option<Uuid>,
    #[serde(default)]
    is_owner: bool,
    #[serde(default)]
    role_assignments: Vec<AssignmentClaim>,
    /// `access` or `refresh`, once LyHost sends it.
    typ: Option<String>,
    iat: i64,
    exp: i64,
}

impl Claims {
    /// By `typ` when LyHost sends it. Until then, by lifetime: access tokens
    /// live 15 minutes and refresh tokens 7 days. An overflowing lifetime, from
    /// extreme timestamps, counts as a refresh token rather than a panic.
    fn is_refresh_token(&self) -> bool {
        match self.typ.as_deref() {
            Some("access") => false,
            Some(_) => true,
            None => self
                .exp
                .checked_sub(self.iat)
                .is_none_or(|lifetime| lifetime > MAX_ACCESS_TOKEN_SECONDS),
        }
    }
}

#[derive(Debug, Deserialize)]
struct AssignmentClaim {
    #[serde(default)]
    permissions: Vec<String>,
    scope: ScopeClaim,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "UPPERCASE")]
enum ScopeClaim {
    Tenant,
    Property {
        #[serde(rename = "resourceIds", default)]
        resource_ids: Vec<String>,
    },
    Unit {
        #[serde(rename = "resourceIds", default)]
        resource_ids: Vec<String>,
    },
    /// A scope type this API doesn't know yet grants nothing.
    #[serde(other)]
    Unknown,
}

impl ScopeClaim {
    fn into_scope(self) -> Option<Scope> {
        match self {
            ScopeClaim::Tenant => Some(Scope::Tenant),
            ScopeClaim::Property { resource_ids } | ScopeClaim::Unit { resource_ids } => Some(
                Scope::Resources(resource_ids.into_iter().collect::<BTreeSet<_>>()),
            ),
            ScopeClaim::Unknown => None,
        }
    }
}
