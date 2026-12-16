use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;

use crate::common::http::{app, get, offline_pool, send};

#[tokio::test]
async fn health_answers_without_a_token_or_a_database() {
    let reply = send(app(offline_pool()), get("/health")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.body,
        json!({"message": "OK", "data": {"status": "ok"}})
    );
}

#[sqlx::test]
async fn ready_checks_the_database(pool: PgPool) {
    let reply = send(app(pool), get("/ready")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["data"]["status"], "ready");
}

#[tokio::test]
async fn ready_is_503_when_the_database_is_down() {
    let reply = send(app(offline_pool()), get("/ready")).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        reply.body,
        json!({
            "statusCode": 503,
            "code": "SERVICE_UNAVAILABLE",
            "message": "The database is not reachable",
        })
    );
}

#[tokio::test]
async fn every_response_carries_a_request_id() {
    let reply = send(app(offline_pool()), get("/health")).await;
    let id = reply.headers["x-request-id"].to_str().unwrap();
    assert!(uuid::Uuid::parse_str(id).is_ok(), "{id}");
}

#[tokio::test]
async fn an_unknown_route_is_404_in_the_api_shape() {
    let reply = send(app(offline_pool()), get("/v1/nothing")).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "ROUTE_NOT_FOUND");
}

#[tokio::test]
async fn ready_gives_up_on_a_connection_that_never_opens() {
    // Accepts connections and never replies: the handshake stalls.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket);
        }
    });
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_secs(30))
        .connect_lazy(&format!("postgres://u:p@{address}/db"))
        .unwrap();

    let started = std::time::Instant::now();
    let reply = send(app(pool), get("/ready")).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// A fake Postgres that completes the connection handshake (no TLS, no
/// password) and then never answers a query: the server stalls after the
/// connection is acquired.
async fn postgres_that_stalls_on_queries() -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                // StartupMessage: an Int32 length (itself included), then the body.
                let length = socket.read_i32().await.unwrap() as usize;
                let mut startup = vec![0; length - 4];
                socket.read_exact(&mut startup).await.unwrap();
                // AuthenticationOk, then ReadyForQuery (idle).
                let mut reply = vec![b'R', 0, 0, 0, 8, 0, 0, 0, 0];
                reply.extend([b'Z', 0, 0, 0, 5, b'I']);
                socket.write_all(&reply).await.unwrap();
                // Read the query and never answer it.
                let mut sink = [0; 1024];
                while socket.read(&mut sink).await.is_ok_and(|n| n > 0) {}
            });
        }
    });
    address
}

#[tokio::test]
async fn ready_gives_up_on_a_query_that_never_finishes() {
    let address = postgres_that_stalls_on_queries().await;
    let pool = sqlx::postgres::PgPoolOptions::new()
        .acquire_timeout(std::time::Duration::from_secs(30))
        .test_before_acquire(false)
        .connect_lazy(&format!("postgres://u@{address}/db?sslmode=disable"))
        .unwrap();
    // The connection itself works: acquiring it succeeds.
    drop(pool.acquire().await.expect("handshake completes"));

    let started = std::time::Instant::now();
    let reply = send(app(pool), get("/ready")).await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
