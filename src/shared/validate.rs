//! Small checks shared by the models. They mirror the column limits in the migrations.

use rust_decimal::Decimal;

use super::error::DomainError;

/// Trims the value and requires 1 to `max` characters.
pub fn required(value: &str, field: &str, max: usize) -> Result<String, DomainError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(DomainError::invalid(format!("{field} is required")));
    }
    if value.chars().count() > max {
        return Err(DomainError::invalid(format!(
            "{field} is longer than {max} characters"
        )));
    }
    Ok(value.to_string())
}

/// Like [`required`], but a missing or blank value becomes `None`.
pub fn optional(
    value: Option<String>,
    field: &str,
    max: usize,
) -> Result<Option<String>, DomainError> {
    match value {
        Some(v) if !v.trim().is_empty() => required(&v, field, max).map(Some),
        _ => Ok(None),
    }
}

/// A stock quantity: `numeric(14,3)`, zero or more.
pub fn quantity(value: Decimal, field: &str) -> Result<Decimal, DomainError> {
    number(value, field, 3, Decimal::from(100_000_000_000_i64))
}

/// A quantity that must move something: more than zero.
pub fn positive_quantity(value: Decimal, field: &str) -> Result<Decimal, DomainError> {
    if value <= Decimal::ZERO {
        return Err(DomainError::invalid(format!(
            "{field} must be greater than 0"
        )));
    }
    quantity(value, field)
}

/// An amount of money: `numeric(14,2)`, zero or more.
pub fn money(value: Decimal, field: &str) -> Result<Decimal, DomainError> {
    number(value, field, 2, Decimal::from(1_000_000_000_000_i64))
}

// Postgres would silently round extra decimals, so reject them here.
fn number(
    value: Decimal,
    field: &str,
    decimals: u32,
    limit: Decimal,
) -> Result<Decimal, DomainError> {
    if value < Decimal::ZERO {
        return Err(DomainError::invalid(format!("{field} cannot be negative")));
    }
    if value.normalize().scale() > decimals {
        return Err(DomainError::invalid(format!(
            "{field} allows at most {decimals} decimals"
        )));
    }
    if value >= limit {
        return Err(DomainError::invalid(format!("{field} is too large")));
    }
    Ok(value)
}
