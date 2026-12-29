//! Application state and the router. `main.rs` serves it; tests call
//! [`router`] directly, so they run through the same layers.

use std::sync::Arc;

use axum::{
    Router,
    http::{HeaderName, HeaderValue, Method, Request, header},
};
use sqlx::PgPool;
use tower_http::{
    cors::{AllowOrigin, CorsLayer},
    request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer},
    trace::{DefaultOnResponse, TraceLayer},
};

use crate::{catalog, config::Config, counts, health, locations, shared::error::AppError, stock};

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");
const IDEMPOTENCY_KEY: HeaderName = HeaderName::from_static("idempotency-key");

/// Shared by every handler.
#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: Arc<Config>,
}

/// Health checks at the root, and every module under `/v1`.
pub fn router(state: AppState) -> Router {
    let v1 = Router::new()
        .merge(catalog::routes::router())
        .merge(locations::routes::router())
        .merge(stock::routes::router())
        .merge(counts::routes::router());

    Router::new()
        .merge(health::router())
        .nest("/v1", v1)
        .fallback(not_found)
        .layer(cors(&state.config))
        .layer(PropagateRequestIdLayer::new(REQUEST_ID))
        .layer(
            TraceLayer::new_for_http()
                .make_span_with(|request: &Request<_>| {
                    let request_id = request
                        .headers()
                        .get(&REQUEST_ID)
                        .and_then(|value| value.to_str().ok())
                        .unwrap_or_default();
                    tracing::info_span!(
                        "request",
                        method = %request.method(),
                        path = %request.uri().path(),
                        request_id,
                    )
                })
                // One line per request, with status and latency, at the default level.
                .on_response(DefaultOnResponse::new().level(tracing::Level::INFO)),
        )
        // Outermost, so the trace span and the response both see the id.
        .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
        .with_state(state)
}

/// Unknown paths answer in the API's error shape, not with an empty body.
async fn not_found() -> AppError {
    AppError::not_found("ROUTE_NOT_FOUND", "No such route")
}

fn cors(config: &Config) -> CorsLayer {
    let origins: Vec<HeaderValue> = config
        .cors_origins
        .iter()
        .filter_map(|origin| origin.parse().ok())
        .collect();
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins))
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, IDEMPOTENCY_KEY])
        .expose_headers([REQUEST_ID])
}
