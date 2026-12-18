//! HTTP API for `iprogressd`.

use crate::store::{IngestError, ServerMessage, Store};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use iprogress_core::{
    AcceptedEvent, Event, HealthResponse, LeaseRequest, LeaseResponse, ListRunsResponse,
    RunEventsResponse, RunStatus, RunSummary, UiSnapshot,
};
use serde::Deserialize;
use std::convert::Infallible;
use std::sync::Arc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;

#[derive(Clone)]
pub struct AppState {
    pub store: Arc<Store>,
    token: Arc<String>,
    shutdown: Option<watch::Receiver<bool>>,
}

impl AppState {
    pub fn new(store: Arc<Store>, token: impl Into<String>) -> Self {
        Self {
            store,
            token: Arc::new(token.into()),
            shutdown: None,
        }
    }

    /// Closes long-lived SSE streams when the daemon begins shutting down.
    pub fn with_shutdown(mut self, shutdown: watch::Receiver<bool>) -> Self {
        self.shutdown = Some(shutdown);
        self
    }
}

/// Builds the complete axum application. Every `/v1` route requires a bearer
/// token; there is no unauthenticated surface.
pub fn create_app(state: AppState) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/events", post(post_event))
        .route("/v1/stream", get(stream))
        .route("/v1/runs", get(list_runs))
        .route("/v1/runs/{id}", get(get_run))
        .route("/v1/runs/{id}/events", get(get_run_events))
        .route("/v1/ui-snapshot", get(ui_snapshot))
        .route("/v1/ui-clients/lease", post(post_lease))
        .layer(middleware::from_fn_with_state(state.clone(), require_token))
        .layer(axum::extract::DefaultBodyLimit::max(1024 * 1024))
        .with_state(state)
}

async fn require_token(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let provided = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim);
    let ok = !state.token.is_empty()
        && provided.is_some_and(|token| constant_time_eq(token.as_bytes(), state.token.as_bytes()));
    if !ok {
        let mut response = ApiError::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "missing or invalid bearer token",
        )
        .into_response();
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return Ok(response);
    }
    Ok(next.run(request).await)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        service: "iprogressd",
        version: env!("CARGO_PKG_VERSION"),
        pid: std::process::id(),
    })
}

async fn post_event(
    State(state): State<AppState>,
    payload: Result<Json<Event>, JsonRejection>,
) -> Result<(StatusCode, Json<AcceptedEvent>), ApiError> {
    let Json(event) = payload.map_err(|rejection| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_json",
            format!("invalid event body: {rejection}"),
        )
    })?;
    let accepted = state.store.ingest(event).map_err(map_ingest_error)?;
    let status = if accepted.duplicate {
        StatusCode::OK
    } else {
        StatusCode::ACCEPTED
    };
    Ok((status, Json(accepted)))
}

fn map_ingest_error(error: IngestError) -> ApiError {
    match error {
        IngestError::Invalid(err) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_event",
            err.to_string(),
        ),
        IngestError::InvalidLease(message) => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_lease",
            message,
        ),
        IngestError::NotFound(run_id) => ApiError::new(
            StatusCode::NOT_FOUND,
            "run_not_found",
            format!("run {run_id} not found; send run.started first"),
        ),
        IngestError::Conflict(message) => {
            ApiError::new(StatusCode::CONFLICT, "run_conflict", message)
        }
        IngestError::RunLimit => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "run_limit",
            error.to_string(),
        ),
    }
}

async fn list_runs(
    State(state): State<AppState>,
    Query(query): Query<RunsQuery>,
) -> Result<Json<ListRunsResponse>, ApiError> {
    let mut runs = state.store.list_runs();
    if let Some(status) = query.status.as_deref() {
        let want = match status {
            "running" => RunStatus::Running,
            "completed" => RunStatus::Completed,
            "failed" => RunStatus::Failed,
            other => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "invalid_status",
                    format!("unknown status filter: {other}"),
                ));
            }
        };
        runs.retain(|run| run.status == want);
    }
    if let Some(limit) = query.limit {
        runs.truncate(limit.min(500));
    }
    Ok(Json(ListRunsResponse { runs }))
}

#[derive(Debug, Deserialize)]
struct RunsQuery {
    status: Option<String>,
    limit: Option<usize>,
}

async fn get_run(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
) -> Result<Json<RunSummary>, ApiError> {
    state
        .store
        .get_run(&run_id)
        .map(Json)
        .ok_or_else(|| run_not_found(&run_id))
}

#[derive(Debug, Deserialize)]
struct EventsQuery {
    since_seq: Option<u64>,
}

async fn get_run_events(
    State(state): State<AppState>,
    Path(run_id): Path<String>,
    Query(query): Query<EventsQuery>,
) -> Result<Json<RunEventsResponse>, ApiError> {
    state
        .store
        .get_events(&run_id, query.since_seq.unwrap_or(0))
        .map(Json)
        .ok_or_else(|| run_not_found(&run_id))
}

async fn ui_snapshot(State(state): State<AppState>) -> Json<UiSnapshot> {
    Json(state.store.snapshot())
}

async fn post_lease(
    State(state): State<AppState>,
    payload: Result<Json<LeaseRequest>, JsonRejection>,
) -> Result<Json<LeaseResponse>, ApiError> {
    let Json(request) = payload.map_err(|rejection| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            "invalid_json",
            format!("invalid lease body: {rejection}"),
        )
    })?;
    let lease = state.store.set_lease(request).map_err(map_ingest_error)?;
    Ok(Json(LeaseResponse { lease }))
}

fn run_not_found(run_id: &str) -> ApiError {
    ApiError::new(
        StatusCode::NOT_FOUND,
        "run_not_found",
        format!("run {run_id} not found"),
    )
}

async fn stream(
    State(state): State<AppState>,
) -> Sse<impl futures_core::Stream<Item = Result<SseEvent, Infallible>>> {
    let mut receiver = state.store.subscribe();
    let store = state.store.clone();
    let shutdown_rx = state.shutdown.clone();
    let stream = async_stream::stream! {
        yield Ok(snapshot_event(store.snapshot()));
        let shutdown = async move {
            match shutdown_rx {
                Some(mut rx) => {
                    let _ = rx.wait_for(|stopped| *stopped).await;
                }
                None => std::future::pending::<()>().await,
            }
        };
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                // A graceful HTTP shutdown waits for in-flight responses, so
                // an endless SSE stream would otherwise keep the daemon alive
                // until every viewer disconnects.
                _ = &mut shutdown => break,
                message = receiver.recv() => match message {
                    Ok(ServerMessage::Snapshot(snapshot)) => {
                        yield Ok(snapshot_event(*snapshot));
                    }
                    Ok(ServerMessage::Run(run)) => {
                        if let Ok(event) = SseEvent::default().event("run").json_data(*run) {
                            yield Ok(event);
                        }
                    }
                    Ok(ServerMessage::Removed(run_id)) => {
                        if let Ok(event) = SseEvent::default()
                            .event("removed")
                            .json_data(serde_json::json!({ "run_id": run_id }))
                        {
                            yield Ok(event);
                        }
                    }
                    Err(RecvError::Lagged(_)) => {
                        yield Ok(snapshot_event(store.snapshot()));
                    }
                    Err(RecvError::Closed) => break,
                },
            }
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn snapshot_event(snapshot: UiSnapshot) -> SseEvent {
    SseEvent::default()
        .event("snapshot")
        .json_data(snapshot)
        .expect("UiSnapshot is serializable")
}

pub struct ApiError {
    status: StatusCode,
    body: iprogress_core::ErrorBody,
}

impl ApiError {
    fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            body: iprogress_core::ErrorBody::new(code, message),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use iprogress_core::{EventType, Progress};
    use tower::ServiceExt;

    const TOKEN: &str = "test-token";

    fn app() -> (Router, Arc<Store>) {
        let store = Arc::new(Store::new());
        (create_app(AppState::new(store.clone(), TOKEN)), store)
    }

    async fn send(
        app: Router,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<serde_json::Value>,
    ) -> (StatusCode, serde_json::Value) {
        let mut builder = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = if let Some(body) = body {
            builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string()))
                .unwrap()
        } else {
            builder.body(Body::empty()).unwrap()
        };
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
        (status, json)
    }

    #[tokio::test]
    async fn health_requires_token() {
        let (app, _) = app();
        let (status, _) = send(app.clone(), "GET", "/v1/health", None, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, body) = send(app, "GET", "/v1/health", Some(TOKEN), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["service"], "iprogressd");
    }

    #[tokio::test]
    async fn full_run_lifecycle_over_http() {
        let (app, _) = app();
        let started = Event::new("run-1", EventType::RunStarted, "Indexing");
        let (status, body) = send(
            app.clone(),
            "POST",
            "/v1/events",
            Some(TOKEN),
            Some(serde_json::to_value(&started).unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(body["seq"], 1);

        let progress = Event::new("run-1", EventType::ProgressUpdated, "half")
            .with_progress(Progress::new(5, Some(10), Some("files".into())));
        let (status, body) = send(
            app.clone(),
            "POST",
            "/v1/events",
            Some(TOKEN),
            Some(serde_json::to_value(&progress).unwrap()),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
        assert_eq!(body["seq"], 2);

        let (status, body) = send(app.clone(), "GET", "/v1/runs", Some(TOKEN), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["runs"][0]["run_id"], "run-1");
        assert_eq!(body["runs"][0]["progress"]["current"], 5);

        let (status, body) = send(
            app.clone(),
            "GET",
            "/v1/runs/run-1/events",
            Some(TOKEN),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["events"].as_array().unwrap().len(), 2);

        let (status, _) = send(app.clone(), "GET", "/v1/runs/missing", Some(TOKEN), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        let (status, body) = send(app, "GET", "/v1/ui-snapshot", Some(TOKEN), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["active_count"], 1);
    }

    #[tokio::test]
    async fn duplicate_events_and_late_events() {
        let (app, _) = app();
        let started = Event::new("run-1", EventType::RunStarted, "Indexing");
        let value = serde_json::to_value(&started).unwrap();
        let (s1, _) = send(
            app.clone(),
            "POST",
            "/v1/events",
            Some(TOKEN),
            Some(value.clone()),
        )
        .await;
        let (s2, body) = send(app.clone(), "POST", "/v1/events", Some(TOKEN), Some(value)).await;
        assert_eq!(s1, StatusCode::ACCEPTED);
        assert_eq!(s2, StatusCode::OK);
        assert_eq!(body["duplicate"], true);

        let (status, _) = send(
            app,
            "POST",
            "/v1/events",
            Some(TOKEN),
            Some(serde_json::json!({
                "version": 1,
                "event_id": "late",
                "run_id": "run-1",
                "type": "log",
                "timestamp": "2026-01-01T00:00:00Z",
                "message": "late"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::ACCEPTED);
    }

    #[tokio::test]
    async fn sse_stream_ends_when_shutdown_is_signalled() {
        let store = Arc::new(Store::new());
        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let router = create_app(AppState::new(store, TOKEN).with_shutdown(shutdown_rx));
        let request = Request::builder()
            .method("GET")
            .uri("/v1/stream")
            .header(header::AUTHORIZATION, format!("Bearer {TOKEN}"))
            .body(Body::empty())
            .unwrap();
        let response = router.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        shutdown_tx.send(true).unwrap();
        let collected = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            response.into_body().collect(),
        )
        .await;
        assert!(
            matches!(collected, Ok(Ok(_))),
            "SSE stream did not close after shutdown"
        );
    }

    #[tokio::test]
    async fn lease_round_trip() {
        let (app, _) = app();
        let (status, body) = send(
            app.clone(),
            "POST",
            "/v1/ui-clients/lease",
            Some(TOKEN),
            Some(serde_json::json!({
                "host": "opencode",
                "client_id": "c1",
                "ttl_seconds": 3
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["lease"]["host"], "opencode");
        assert_eq!(body["lease"]["client_id"], "c1");

        let (status, body) = send(
            app,
            "POST",
            "/v1/ui-clients/lease",
            Some(TOKEN),
            Some(serde_json::json!({ "host": "", "client_id": "c1" })),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body["code"], "invalid_lease");
    }
}
