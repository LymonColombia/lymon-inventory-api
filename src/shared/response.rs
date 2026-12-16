//! The success envelope: `{message, data}`. Lists put a
//! [`Page`](super::pagination::Page) in `data`.

use axum::{
    http::{StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
};
use serde::Serialize;

use super::error::AppError;

#[derive(Debug)]
pub struct ApiResponse<T> {
    status: StatusCode,
    message: String,
    data: T,
}

#[derive(Serialize)]
struct Body<'a, T> {
    message: &'a str,
    data: &'a T,
}

impl<T: Serialize> ApiResponse<T> {
    /// 200.
    pub fn ok(data: T) -> Self {
        Self {
            status: StatusCode::OK,
            message: "OK".into(),
            data,
        }
    }

    /// 201, for a row the request created.
    pub fn created(data: T) -> Self {
        Self {
            status: StatusCode::CREATED,
            message: "Created".into(),
            data,
        }
    }

    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = message.into();
        self
    }
}

impl<T: Serialize> IntoResponse for ApiResponse<T> {
    fn into_response(self) -> Response {
        let body = Body {
            message: &self.message,
            data: &self.data,
        };
        // Serialize first, so a failure becomes a 500 in the error shape
        // instead of a success status with a plain-text body.
        match serde_json::to_vec(&body) {
            Ok(bytes) => (self.status, [(CONTENT_TYPE, "application/json")], bytes).into_response(),
            Err(error) => {
                AppError::Internal(format!("response did not serialize: {error}")).into_response()
            }
        }
    }
}

/// 204 with no body, for deletes.
pub struct NoContent;

impl IntoResponse for NoContent {
    fn into_response(self) -> Response {
        StatusCode::NO_CONTENT.into_response()
    }
}
