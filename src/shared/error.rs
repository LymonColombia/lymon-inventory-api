//! Errors raised by business rules ([`DomainError`]) and the HTTP errors the API
//! answers with ([`AppError`]).

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    /// A business rule, such as "an ASSET cannot be sellable".
    #[error("{0}")]
    Rule(String),
    /// A field that is missing, too long, or badly formed.
    #[error("{0}")]
    Invalid(String),
    /// A rule broken by one line of an operation. `line` starts at 0.
    #[error("line {line}: {message}")]
    Line { line: usize, message: String },
    #[error("unknown {what} value: {value}")]
    UnknownValue { what: &'static str, value: String },
}

impl DomainError {
    pub fn rule(message: impl Into<String>) -> Self {
        Self::Rule(message.into())
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

/// Every error a handler can return. It leaves the API as
/// `{statusCode, code, message, details?}`.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    Unauthorized(String),
    #[error("{0}")]
    Forbidden(String),
    /// Bad JSON, a bad id in the path, a bad query value.
    #[error("{message}")]
    Validation {
        message: String,
        details: Option<Value>,
    },
    /// The body is larger than allowed.
    #[error("{0}")]
    PayloadTooLarge(String),
    /// The body isn't sent as `application/json`.
    #[error("{0}")]
    UnsupportedMediaType(String),
    #[error(transparent)]
    Domain(#[from] DomainError),
    /// The row is missing, belongs to another tenant, or is outside the
    /// caller's scope. The three look the same on purpose.
    #[error("{message}")]
    NotFound { code: &'static str, message: String },
    #[error("{message}")]
    Conflict { code: &'static str, message: String },
    /// A line of an operation would take stock below zero.
    #[error("line {line}: not enough stock")]
    InsufficientStock { line: usize },
    #[error("{0}")]
    Unavailable(String),
    /// Logged in full; the client only sees a generic message.
    #[error("{0}")]
    Internal(String),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorBody<'a> {
    status_code: u16,
    code: &'a str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<Value>,
}

impl AppError {
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation {
            message: message.into(),
            details: None,
        }
    }

    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::NotFound {
            code,
            message: message.into(),
        }
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::Conflict {
            code,
            message: message.into(),
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::Unauthorized(_) => StatusCode::UNAUTHORIZED,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Validation { .. } | Self::Domain(_) => StatusCode::BAD_REQUEST,
            Self::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType(_) => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::NotFound { .. } => StatusCode::NOT_FOUND,
            Self::Conflict { .. } | Self::InsufficientStock { .. } => StatusCode::CONFLICT,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Unauthorized(_) => "UNAUTHORIZED",
            Self::Forbidden(_) => "FORBIDDEN",
            Self::Validation { .. }
            | Self::Domain(DomainError::Invalid(_) | DomainError::UnknownValue { .. }) => {
                "VALIDATION_ERROR"
            }
            Self::PayloadTooLarge(_) => "PAYLOAD_TOO_LARGE",
            Self::UnsupportedMediaType(_) => "UNSUPPORTED_MEDIA_TYPE",
            Self::Domain(_) => "DOMAIN_RULE_VIOLATION",
            Self::NotFound { code, .. } | Self::Conflict { code, .. } => code,
            Self::InsufficientStock { .. } => "INSUFFICIENT_STOCK",
            Self::Unavailable(_) => "SERVICE_UNAVAILABLE",
            Self::Internal(_) => "INTERNAL_ERROR",
        }
    }

    fn details(&self) -> Option<Value> {
        match self {
            Self::Validation { details, .. } => details.clone(),
            Self::Domain(DomainError::Line { line, .. }) | Self::InsufficientStock { line } => {
                Some(json!({ "line": line }))
            }
            _ => None,
        }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = match &self {
            Self::Internal(cause) => {
                tracing::error!(error = %cause, "internal error");
                "Something went wrong".to_string()
            }
            other => other.to_string(),
        };
        let body = ErrorBody {
            status_code: status.as_u16(),
            code: self.code(),
            message,
            details: self.details(),
        };
        (status, Json(body)).into_response()
    }
}

/// Postgres error codes the API answers to the client instead of with a 500.
const UNIQUE_VIOLATION: &str = "23505";
const FOREIGN_KEY_VIOLATION: &str = "23503";
const CHECK_VIOLATION: &str = "23514";

impl From<sqlx::Error> for AppError {
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::RowNotFound = error {
            return Self::not_found("NOT_FOUND", "Not found");
        }
        if let Some(db) = error.as_database_error() {
            let constraint = db.constraint().unwrap_or_default();
            match db.code().as_deref() {
                Some(UNIQUE_VIOLATION) => {
                    let (code, message) = unique_conflict(constraint);
                    return Self::conflict(code, message);
                }
                Some(FOREIGN_KEY_VIOLATION) => {
                    return Self::conflict(
                        "REFERENCE_CONFLICT",
                        "A referenced row is missing or still in use",
                    );
                }
                Some(CHECK_VIOLATION) => {
                    return Self::validation(format!("The value breaks the rule {constraint}"));
                }
                _ => {}
            }
        }
        Self::Internal(error.to_string())
    }
}

/// The 409 code and message for each unique constraint in the migrations.
fn unique_conflict(constraint: &str) -> (&'static str, &'static str) {
    match constraint {
        "categories_tenant_name_key" => ("CATEGORY_NAME_TAKEN", "A category with this name exists"),
        "suppliers_tenant_nit_key" => ("SUPPLIER_NIT_TAKEN", "A supplier with this NIT exists"),
        "items_tenant_sku_key" => ("ITEM_SKU_TAKEN", "An item with this SKU exists"),
        "items_tenant_barcode_key" => ("ITEM_BARCODE_TAKEN", "An item with this barcode exists"),
        "locations_external_ref_key" => (
            "LOCATION_REF_TAKEN",
            "A location with this external ref exists",
        ),
        "stock_templates_tenant_name_key" => (
            "STOCK_TEMPLATE_NAME_TAKEN",
            "A stock template with this name exists",
        ),
        "stock_operations_idempotency_key" => (
            "IDEMPOTENCY_KEY_TAKEN",
            "An operation with this Idempotency-Key exists",
        ),
        "stock_counts_one_open_per_location" => (
            "COUNT_ALREADY_OPEN",
            "This location already has an open count",
        ),
        "stock_counts_operation_key" => (
            "COUNT_OPERATION_TAKEN",
            "This operation already belongs to a count",
        ),
        _ => ("CONFLICT", "The row already exists"),
    }
}
