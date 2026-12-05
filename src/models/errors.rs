//! Canonical structured domain errors mapped to BiteFoundry suite error codes.

use bitefoundry_runtime::cli::JsonErrorEnvelope;
use thiserror::Error;

/// Canonical suite error codes emitted by CLI `--json`, local HTTP API, and MCP tools.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CodedError {
    #[error("{message}")]
    NotAuthenticated { message: String },

    #[error("{message}")]
    PermissionDenied { message: String },

    #[error("{message}")]
    NotFound { message: String },

    #[error("{message}")]
    InvalidArgument { message: String },

    #[error("{message}")]
    Conflict { message: String },

    #[error("{message}")]
    RateLimited {
        message: String,
        retry_after_secs: Option<u64>,
    },

    #[error("{message}")]
    ApiError {
        message: String,
        http_status: Option<u16>,
    },
}

impl CodedError {
    pub fn not_authenticated(message: impl Into<String>) -> Self {
        Self::NotAuthenticated {
            message: message.into(),
        }
    }

    pub fn permission_denied(message: impl Into<String>) -> Self {
        Self::PermissionDenied {
            message: message.into(),
        }
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound {
            message: message.into(),
        }
    }

    pub fn invalid_argument(message: impl Into<String>) -> Self {
        Self::InvalidArgument {
            message: message.into(),
        }
    }

    /// The record changed since the caller read it; nothing was written.
    pub fn conflict(message: impl Into<String>) -> Self {
        Self::Conflict {
            message: message.into(),
        }
    }

    pub fn rate_limited(message: impl Into<String>, retry_after_secs: Option<u64>) -> Self {
        Self::RateLimited {
            message: message.into(),
            retry_after_secs,
        }
    }

    pub fn api_error(message: impl Into<String>, http_status: Option<u16>) -> Self {
        Self::ApiError {
            message: message.into(),
            http_status,
        }
    }

    /// Canonical machine-readable BiteFoundry error code string.
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotAuthenticated { .. } => "not_authenticated",
            Self::PermissionDenied { .. } => "permission_denied",
            Self::NotFound { .. } => "not_found",
            Self::InvalidArgument { .. } => "invalid_argument",
            Self::Conflict { .. } => "conflict",
            Self::RateLimited { .. } => "rate_limited",
            Self::ApiError { .. } => "api_error",
        }
    }

    /// Associated HTTP status code when surfaced over the local HTTP API or JSON envelope.
    pub const fn http_status(&self) -> Option<u16> {
        match self {
            Self::NotAuthenticated { .. } => Some(401),
            Self::PermissionDenied { .. } => Some(403),
            Self::NotFound { .. } => Some(404),
            Self::InvalidArgument { .. } => Some(400),
            Self::Conflict { .. } => Some(409),
            Self::RateLimited { .. } => Some(429),
            Self::ApiError { http_status, .. } => *http_status,
        }
    }

    /// Optional `Retry-After` duration in seconds for rate-limited responses.
    pub const fn retry_after_secs(&self) -> Option<u64> {
        match self {
            Self::RateLimited {
                retry_after_secs, ..
            } => *retry_after_secs,
            _ => None,
        }
    }

    /// Serializes this error into the standard BiteFoundry `JsonErrorEnvelope`.
    pub fn to_json_envelope(&self) -> JsonErrorEnvelope {
        let mut env = JsonErrorEnvelope::new(self.code(), self.to_string())
            .with_optional_http_status(self.http_status());
        if let Some(secs) = self.retry_after_secs() {
            env = env.with_details(serde_json::json!({ "retry_after_secs": secs }));
        }
        env
    }
}

/// Converts any [`anyhow::Error`] into a canonical [`JsonErrorEnvelope`], preserving
/// downcasted [`CodedError`] codes and HTTP status metadata.
pub fn classify_anyhow(err: &anyhow::Error) -> JsonErrorEnvelope {
    if let Some(coded) = err.downcast_ref::<CodedError>() {
        return coded.to_json_envelope();
    }
    JsonErrorEnvelope::from_anyhow("api_error", err)
}

/// Returns `true` when `err` wraps a [`CodedError::NotAuthenticated`].
pub fn is_unauthenticated_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<CodedError>()
        .is_some_and(|e| matches!(e, CodedError::NotAuthenticated { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coded_errors_emit_canonical_codes_and_statuses() {
        let cases = [
            (
                CodedError::not_authenticated("missing key"),
                "not_authenticated",
                Some(401),
            ),
            (
                CodedError::permission_denied("forbidden"),
                "permission_denied",
                Some(403),
            ),
            (CodedError::not_found("ENG-999"), "not_found", Some(404)),
            (
                CodedError::invalid_argument("bad priority"),
                "invalid_argument",
                Some(400),
            ),
            (
                CodedError::rate_limited("slow down", Some(30)),
                "rate_limited",
                Some(429),
            ),
            (
                CodedError::api_error("upstream 502", Some(502)),
                "api_error",
                Some(502),
            ),
        ];

        for (err, expected_code, expected_status) in cases {
            assert_eq!(err.code(), expected_code);
            assert_eq!(err.http_status(), expected_status);
            let env = err.to_json_envelope();
            assert!(!env.ok);
            assert_eq!(env.error.code, expected_code);
            assert_eq!(env.error.http_status, expected_status);
        }
    }

    #[test]
    fn classify_anyhow_preserves_downcasted_coded_error() {
        let err: anyhow::Error = CodedError::not_authenticated("no token").into();
        assert!(is_unauthenticated_error(&err));
        let env = classify_anyhow(&err);
        assert_eq!(env.error.code, "not_authenticated");
        assert_eq!(env.error.http_status, Some(401));
    }
}
