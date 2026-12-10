//! The JSON bodies of the mock servers. axum's `json` feature turns serde_json's `raw_value` feature on
//! (RUSTSEC-2026-0650), which no build of this workspace may have, so axum's own `Json` is not used.
use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

pub struct Json(pub Value);

impl IntoResponse for Json {
    fn into_response(self) -> Response {
        ([(header::CONTENT_TYPE, "application/json")], self.0.to_string()).into_response()
    }
}

impl<S: Send + Sync> FromRequest<S> for Json {
    type Rejection = StatusCode;

    async fn from_request(request: Request, state: &S) -> Result<Self, StatusCode> {
        let body = Bytes::from_request(request, state)
            .await
            .map_err(|_| StatusCode::BAD_REQUEST)?;
        serde_json::from_slice(&body)
            .map(Json)
            .map_err(|_| StatusCode::BAD_REQUEST)
    }
}
