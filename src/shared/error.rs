//! Errors raised by business rules. `AppError` (HTTP mapping) will wrap this later.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DomainError {
    #[error("{0}")]
    Rule(String),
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
}
