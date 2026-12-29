//! Doubles for services outside this API.
//!
//! Nothing inside the API is mocked: repos are plain functions over a
//! connection, and services and routes are tested on a throwaway Postgres
//! from `#[sqlx::test]` (see `docs/architecture/testing.md`). What goes here
//! are stand-ins for the systems this API calls, such as a fake LyHost
//! webhook receiver for the outbox dispatcher.

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    routing::post,
};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::watch;

#[derive(Clone)]
pub struct WebhookRequest {
    pub headers: HeaderMap,
    pub body: Value,
}

#[derive(Clone)]
struct Shared {
    requests: Arc<Mutex<Vec<WebhookRequest>>>,
    status: Arc<Mutex<StatusCode>>,
}

impl Shared {
    fn record(&self, headers: HeaderMap, body: Value) {
        self.requests
            .lock()
            .unwrap()
            .push(WebhookRequest { headers, body });
    }

    fn status(&self) -> StatusCode {
        *self.status.lock().unwrap()
    }
}

pub struct WebhookMock {
    url: String,
    shutdown: watch::Sender<bool>,
    shared: Shared,
}

impl WebhookMock {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("address");
        let url = format!("http://{address}/webhook");
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let shared = Shared {
            requests: Arc::new(Mutex::new(Vec::new())),
            status: Arc::new(Mutex::new(StatusCode::OK)),
        };
        let app = Router::new()
            .route("/webhook", post(webhook))
            .with_state(shared.clone());
        tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = shutdown_rx.changed().await;
                })
                .await
                .ok();
        });
        Self {
            url,
            shutdown: shutdown_tx,
            shared,
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn set_status(&self, status: StatusCode) {
        *self.shared.status.lock().unwrap() = status;
    }

    pub fn requests(&self) -> Vec<WebhookRequest> {
        self.shared.requests.lock().unwrap().clone()
    }

    pub fn shutdown(&self) {
        let _ = self.shutdown.send(true);
    }
}

async fn webhook(
    State(shared): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> impl axum::response::IntoResponse {
    shared.record(headers, body);
    (
        shared.status(),
        [(
            header::CONTENT_TYPE,
            axum::http::HeaderValue::from_static("text/plain"),
        )],
        "ok",
    )
}
