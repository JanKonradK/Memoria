//! The HTTP edges both listeners share: Wi-Fi sync on :17820 and the loopback server.

use std::fmt;

use axum::body::Body;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

/// A failure with the HTTP status it answers with and the sentence the app shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusError {
    pub status: u16,
    pub message: String,
}

impl StatusError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl fmt::Display for StatusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StatusError {}

/// The request body as text, refusing anything that is not JSON or is too large.
pub async fn read_body(headers: &HeaderMap, body: Body, limit: usize) -> Result<String, StatusError> {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().to_ascii_lowercase());
    if content_type.as_deref() != Some("application/json") {
        return Err(StatusError::new(415, "Content-Type must be application/json."));
    }
    let too_large = || StatusError::new(413, "Request exceeds the sync size limit.");
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
    if declared.is_some_and(|length| length > limit) {
        return Err(too_large());
    }
    let bytes = axum::body::to_bytes(body, limit).await.map_err(|_| too_large())?;
    String::from_utf8(bytes.to_vec()).map_err(|_| StatusError::new(400, "Request body is not valid JSON."))
}

pub async fn read_json(headers: &HeaderMap, body: Body, limit: usize) -> Result<Value, StatusError> {
    let text = read_body(headers, body, limit).await?;
    serde_json::from_str(&text).map_err(|_| StatusError::new(400, "Request body is not valid JSON."))
}

/// A Wi-Fi sync reply: JSON, never cached, never sniffed.
pub fn json_response(status: u16, body: &Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        [
            (header::CONTENT_TYPE, "application/json"),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use serde_json::json;

    fn headers(content_type: &'static str, length: Option<usize>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        if let Some(length) = length {
            headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        }
        headers
    }

    #[tokio::test]
    async fn reads_json_bodies_and_refuses_the_rest() {
        let json = headers("application/json; charset=utf-8", None);
        assert_eq!(
            read_json(&json, Body::from(r#"{"a":1}"#), 64).await.unwrap(),
            json!({"a":1})
        );
        let error = read_body(&headers("text/plain", None), Body::from("{}"), 64)
            .await
            .unwrap_err();
        assert_eq!(
            (error.status, error.message.as_str()),
            (415, "Content-Type must be application/json.")
        );
        assert_eq!(
            read_body(&headers("application/json", Some(65)), Body::empty(), 64)
                .await
                .unwrap_err()
                .status,
            413
        );
        assert_eq!(
            read_body(&json, Body::from(vec![b' '; 65]), 64)
                .await
                .unwrap_err()
                .status,
            413
        );
        assert_eq!(
            read_json(&json, Body::from("{broken"), 64).await.unwrap_err().status,
            400
        );
        assert_eq!(
            read_body(&json, Body::from(vec![0xff]), 64).await.unwrap_err().status,
            400
        );
    }

    #[test]
    fn replies_are_uncached_json() {
        let response = json_response(418, &json!({"error":"x"}));
        assert_eq!(response.status(), 418);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(response.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert_eq!(json_response(1, &json!({})).status(), 500);
    }
}
