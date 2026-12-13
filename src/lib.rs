use axum::{
    extract::{MatchedPath, Path, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use chrono::Utc;
use prometheus::{Encoder, HistogramOpts, HistogramVec, IntCounterVec, IntGauge, Opts, Registry, TextEncoder};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, RwLock},
    time::Instant,
};

pub const OWNER_NAME: &str = "Maksut Akgün";
pub const OWNER_LOG_NAME: &str = "Maksut Akgun";
pub const STUDENT_ID: &str = "20222022807";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureFlag {
    pub key: String,
    pub description: String,
    pub enabled: bool,
    pub rollout_percentage: u8,
    pub allowed_users: Vec<String>,
    pub updated_at: String,
}

#[derive(Debug, Deserialize)]
pub struct UpsertFlagRequest {
    pub key: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub rollout_percentage: u8,
    pub allowed_users: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
pub struct EvaluateRequest {
    pub flag_key: String,
    pub user_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EvaluateResponse {
    pub flag_key: String,
    pub user_id: String,
    pub enabled: bool,
    pub bucket: u8,
    pub reason: String,
    pub owner: String,
    pub student_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub service: String,
    pub version: String,
    pub owner: String,
    pub student_id: String,
    pub flags_count: usize,
    pub uptime_seconds: u64,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
    owner: String,
    student_id: String,
}

#[derive(Clone)]
pub struct Metrics {
    pub registry: Registry,
    pub http_requests_total: IntCounterVec,
    pub http_request_duration_seconds: HistogramVec,
    pub evaluations_total: IntCounterVec,
    pub active_flags: IntGauge,
    pub errors_total: IntCounterVec,
}

impl Metrics {
    pub fn new() -> Self {
        let registry = Registry::new();

        let http_requests_total = IntCounterVec::new(
            Opts::new("canaryflag_http_requests_total", "Total HTTP requests processed"),
            &["method", "path", "status"],
        )
        .expect("metric creation failed");

        let http_request_duration_seconds = HistogramVec::new(
            HistogramOpts::new(
                "canaryflag_http_request_duration_seconds",
                "HTTP request latency in seconds",
            )
            .buckets(vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0]),
            &["method", "path"],
        )
        .expect("metric creation failed");

        let evaluations_total = IntCounterVec::new(
            Opts::new("canaryflag_evaluations_total", "Feature flag evaluations by outcome"),
            &["flag", "outcome"],
        )
        .expect("metric creation failed");

        let active_flags = IntGauge::new("canaryflag_active_flags", "Number of configured feature flags")
            .expect("metric creation failed");

        let errors_total = IntCounterVec::new(
            Opts::new("canaryflag_errors_total", "Total application errors by kind"),
            &["kind"],
        )
        .expect("metric creation failed");

        registry.register(Box::new(http_requests_total.clone())).expect("register metric");
        registry.register(Box::new(http_request_duration_seconds.clone())).expect("register metric");
        registry.register(Box::new(evaluations_total.clone())).expect("register metric");
        registry.register(Box::new(active_flags.clone())).expect("register metric");
        registry.register(Box::new(errors_total.clone())).expect("register metric");

        Self {
            registry,
            http_requests_total,
            http_request_duration_seconds,
            evaluations_total,
            active_flags,
            errors_total,
        }
    }
}

pub struct AppState {
    pub flags: RwLock<HashMap<String, FeatureFlag>>,
    pub metrics: Metrics,
    pub started_at: Instant,
}

impl AppState {
    pub fn new() -> Arc<Self> {
        let mut initial = HashMap::new();
        let now = Utc::now().to_rfc3339();

        initial.insert(
            "dark_mode_ui".to_string(),
            FeatureFlag {
                key: "dark_mode_ui".to_string(),
                description: "Global dark theme rollout".to_string(),
                enabled: true,
                rollout_percentage: 100,
                allowed_users: vec![],
                updated_at: now.clone(),
            },
        );
        initial.insert(
            "canary_checkout_v2".to_string(),
            FeatureFlag {
                key: "canary_checkout_v2".to_string(),
                description: "Canary rollout for checkout v2 pipeline".to_string(),
                enabled: true,
                rollout_percentage: 25,
                allowed_users: vec!["beta-admin".to_string()],
                updated_at: now.clone(),
            },
        );
        initial.insert(
            "ai_search_beta".to_string(),
            FeatureFlag {
                key: "ai_search_beta".to_string(),
                description: "Semantic search early canary".to_string(),
                enabled: true,
                rollout_percentage: 10,
                allowed_users: vec!["maksut".to_string()],
                updated_at: now,
            },
        );

        let metrics = Metrics::new();
        metrics.active_flags.set(initial.len() as i64);

        Arc::new(Self {
            flags: RwLock::new(initial),
            metrics,
            started_at: Instant::now(),
        })
    }
}

pub fn compute_bucket(flag_key: &str, user_id: &str) -> u8 {
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{}", flag_key, user_id).as_bytes());
    let digest = hasher.finalize();
    let val = u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]]);
    (val % 100) as u8
}

fn is_valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn json_error(status: StatusCode, msg: impl Into<String>) -> Response {
    (
        status,
        Json(ErrorResponse {
            error: msg.into(),
            owner: OWNER_NAME.to_string(),
            student_id: STUDENT_ID.to_string(),
        }),
    )
        .into_response()
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(ui_page))
        .route("/health", get(health_check))
        .route("/metrics", get(metrics_handler))
        .route("/flags", get(list_flags).post(upsert_flag))
        .route("/flags/{key}", delete(delete_flag))
        .route("/evaluate", post(evaluate_flag))
        .layer(middleware::from_fn_with_state(state.clone(), track_metrics))
        .with_state(state)
}

async fn track_metrics(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let method = req.method().to_string();
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| req.uri().path().to_string());

    let start = Instant::now();
    let response = next.run(req).await;
    let elapsed = start.elapsed().as_secs_f64();
    let status = response.status().as_u16().to_string();

    state
        .metrics
        .http_requests_total
        .with_label_values(&[&method, &path, &status])
        .inc();
    state
        .metrics
        .http_request_duration_seconds
        .with_label_values(&[&method, &path])
        .observe(elapsed);

    response
}

async fn ui_page() -> Html<&'static str> {
    Html(include_str!("ui.html"))
}

async fn health_check(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    let flags_count = state.flags.read().expect("lock poisoned").len();
    let uptime_seconds = state.started_at.elapsed().as_secs();

    tracing::info!(
        owner = OWNER_LOG_NAME,
        student_id = STUDENT_ID,
        flags_count = flags_count,
        uptime_seconds = uptime_seconds,
        "health check completed"
    );

    Json(HealthResponse {
        status: "healthy".to_string(),
        service: "canaryflag".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        owner: OWNER_NAME.to_string(),
        student_id: STUDENT_ID.to_string(),
        flags_count,
        uptime_seconds,
    })
}

async fn metrics_handler(State(state): State<Arc<AppState>>) -> Response {
    let encoder = TextEncoder::new();
    let metric_families = state.metrics.registry.gather();
    let mut buffer = Vec::new();

    if let Err(err) = encoder.encode(&metric_families, &mut buffer) {
        tracing::error!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            error = %err,
            "failed to encode prometheus metrics"
        );
        return (StatusCode::INTERNAL_SERVER_ERROR, "metrics encoding error").into_response();
    }

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, encoder.format_type().to_string())],
        buffer,
    )
        .into_response()
}

async fn list_flags(State(state): State<Arc<AppState>>) -> Json<Vec<FeatureFlag>> {
    let guard = state.flags.read().expect("lock poisoned");
    let mut list: Vec<FeatureFlag> = guard.values().cloned().collect();
    list.sort_by(|a, b| a.key.cmp(&b.key));

    tracing::info!(
        owner = OWNER_LOG_NAME,
        student_id = STUDENT_ID,
        count = list.len(),
        "listed feature flags"
    );

    Json(list)
}

async fn upsert_flag(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<UpsertFlagRequest>,
) -> Response {
    let key = payload.key.trim().to_string();
    if !is_valid_key(&key) {
        state
            .metrics
            .errors_total
            .with_label_values(&["validation_error"])
            .inc();
        tracing::warn!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            flag_key = %key,
            "rejected invalid feature flag key"
        );
        return json_error(
            StatusCode::BAD_REQUEST,
            "flag key must be 1-64 characters of ASCII alphanumeric, underscore, or hyphen",
        );
    }

    if payload.rollout_percentage > 100 {
        state
            .metrics
            .errors_total
            .with_label_values(&["validation_error"])
            .inc();
        tracing::warn!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            flag_key = %key,
            rollout_percentage = payload.rollout_percentage,
            "rejected invalid rollout_percentage over 100"
        );
        return json_error(
            StatusCode::BAD_REQUEST,
            "rollout_percentage must be between 0 and 100",
        );
    }

    let flag = FeatureFlag {
        key: key.clone(),
        description: payload.description.unwrap_or_default(),
        enabled: payload.enabled,
        rollout_percentage: payload.rollout_percentage,
        allowed_users: payload.allowed_users.unwrap_or_default(),
        updated_at: Utc::now().to_rfc3339(),
    };

    let mut guard = state.flags.write().expect("lock poisoned");
    let existed = guard.insert(key.clone(), flag.clone()).is_some();
    state.metrics.active_flags.set(guard.len() as i64);

    let status = if existed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };

    tracing::info!(
        owner = OWNER_LOG_NAME,
        student_id = STUDENT_ID,
        flag_key = %flag.key,
        enabled = flag.enabled,
        rollout_percentage = flag.rollout_percentage,
        action = if existed { "updated" } else { "created" },
        "saved feature flag"
    );

    (status, Json(flag)).into_response()
}

async fn delete_flag(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> Response {
    let mut guard = state.flags.write().expect("lock poisoned");
    match guard.remove(&key) {
        Some(removed) => {
            state.metrics.active_flags.set(guard.len() as i64);
            tracing::info!(
                owner = OWNER_LOG_NAME,
                student_id = STUDENT_ID,
                flag_key = %removed.key,
                "deleted feature flag"
            );
            (StatusCode::OK, Json(removed)).into_response()
        }
        None => {
            state
                .metrics
                .errors_total
                .with_label_values(&["not_found"])
                .inc();
            tracing::warn!(
                owner = OWNER_LOG_NAME,
                student_id = STUDENT_ID,
                flag_key = %key,
                "attempted to delete missing feature flag"
            );
            json_error(StatusCode::NOT_FOUND, format!("flag '{}' not found", key))
        }
    }
}

async fn evaluate_flag(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<EvaluateRequest>,
) -> Response {
    let flag_key = payload.flag_key.trim().to_string();
    let user_id = payload.user_id.trim().to_string();

    if flag_key.is_empty() || user_id.is_empty() {
        state
            .metrics
            .errors_total
            .with_label_values(&["validation_error"])
            .inc();
        tracing::warn!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            flag_key = %flag_key,
            user_id = %user_id,
            "missing flag_key or user_id in evaluation request"
        );
        return json_error(
            StatusCode::BAD_REQUEST,
            "both flag_key and user_id are required",
        );
    }

    if user_id == "trigger-error" || flag_key == "force_error" {
        state
            .metrics
            .errors_total
            .with_label_values(&["simulated_fault"])
            .inc();
        state
            .metrics
            .evaluations_total
            .with_label_values(&[&flag_key, "error"])
            .inc();
        tracing::error!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            flag_key = %flag_key,
            user_id = %user_id,
            "simulated downstream evaluation fault triggered"
        );
        return json_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "simulated evaluation engine failure",
        );
    }

    let flag = {
        let guard = state.flags.read().expect("lock poisoned");
        guard.get(&flag_key).cloned()
    };

    let Some(flag) = flag else {
        state
            .metrics
            .errors_total
            .with_label_values(&["not_found"])
            .inc();
        state
            .metrics
            .evaluations_total
            .with_label_values(&[&flag_key, "not_found"])
            .inc();
        tracing::warn!(
            owner = OWNER_LOG_NAME,
            student_id = STUDENT_ID,
            flag_key = %flag_key,
            user_id = %user_id,
            "evaluation requested for unknown feature flag"
        );
        return json_error(
            StatusCode::NOT_FOUND,
            format!("flag '{}' does not exist", flag_key),
        );
    };

    let bucket = compute_bucket(&flag.key, &user_id);

    let (enabled, reason) = if !flag.enabled {
        (false, "flag_disabled")
    } else if flag.allowed_users.iter().any(|u| u == &user_id) {
        (true, "allowlist_match")
    } else if bucket < flag.rollout_percentage {
        (true, "canary_rollout_match")
    } else {
        (false, "canary_rollout_miss")
    };

    let outcome = if enabled { "enabled" } else { "disabled" };
    state
        .metrics
        .evaluations_total
        .with_label_values(&[&flag.key, outcome])
        .inc();

    tracing::info!(
        owner = OWNER_LOG_NAME,
        student_id = STUDENT_ID,
        flag_key = %flag.key,
        user_id = %user_id,
        bucket = bucket,
        enabled = enabled,
        reason = reason,
        "evaluated feature flag"
    );

    (
        StatusCode::OK,
        Json(EvaluateResponse {
            flag_key: flag.key,
            user_id,
            enabled,
            bucket,
            reason: reason.to_string(),
            owner: OWNER_NAME.to_string(),
            student_id: STUDENT_ID.to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_endpoint_returns_healthy_and_student_info() {
        let app = build_router(AppState::new());
        let response = app
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let health: HealthResponse = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(health.status, "healthy");
        assert_eq!(health.student_id, STUDENT_ID);
        assert_eq!(health.owner, OWNER_NAME);
        assert!(health.flags_count >= 3);
    }

    #[tokio::test]
    async fn create_and_list_flags_succeeds() {
        let app = build_router(AppState::new());

        let create_req = Request::builder()
            .method("POST")
            .uri("/flags")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"key":"new_billing_ui","description":"Canary billing","enabled":true,"rollout_percentage":50,"allowed_users":["alice"]}"#,
            ))
            .unwrap();

        let create_res = app.clone().oneshot(create_req).await.unwrap();
        assert_eq!(create_res.status(), StatusCode::CREATED);

        let list_res = app
            .oneshot(Request::builder().uri("/flags").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(list_res.status(), StatusCode::OK);

        let bytes = list_res.into_body().collect().await.unwrap().to_bytes();
        let flags: Vec<FeatureFlag> = serde_json::from_slice(&bytes).unwrap();
        assert!(flags.iter().any(|f| f.key == "new_billing_ui" && f.rollout_percentage == 50));
    }

    #[tokio::test]
    async fn create_flag_rejects_invalid_rollout_percentage() {
        let app = build_router(AppState::new());
        let req = Request::builder()
            .method("POST")
            .uri("/flags")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"key":"bad_flag","enabled":true,"rollout_percentage":150}"#,
            ))
            .unwrap();

        let res = app.oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn evaluate_flag_is_deterministic_and_handles_allowlist() {
        let app = build_router(AppState::new());

        let allow_req = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"flag_key":"ai_search_beta","user_id":"maksut"}"#,
            ))
            .unwrap();
        let allow_res = app.clone().oneshot(allow_req).await.unwrap();
        assert_eq!(allow_res.status(), StatusCode::OK);
        let allow_body: EvaluateResponse =
            serde_json::from_slice(&allow_res.into_body().collect().await.unwrap().to_bytes())
                .unwrap();
        assert!(allow_body.enabled);
        assert_eq!(allow_body.reason, "allowlist_match");

        let eval_req_1 = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"flag_key":"canary_checkout_v2","user_id":"user-777"}"#,
            ))
            .unwrap();
        let eval_req_2 = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"flag_key":"canary_checkout_v2","user_id":"user-777"}"#,
            ))
            .unwrap();

        let r1: EvaluateResponse = serde_json::from_slice(
            &app.clone()
                .oneshot(eval_req_1)
                .await
                .unwrap()
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();
        let r2: EvaluateResponse = serde_json::from_slice(
            &app.oneshot(eval_req_2)
                .await
                .unwrap()
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes(),
        )
        .unwrap();

        assert_eq!(r1.bucket, r2.bucket);
        assert_eq!(r1.enabled, r2.enabled);
    }

    #[tokio::test]
    async fn evaluate_missing_flag_returns_404_and_simulated_fault_returns_500() {
        let app = build_router(AppState::new());

        let missing_req = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"flag_key":"does_not_exist","user_id":"user-1"}"#,
            ))
            .unwrap();
        let missing_res = app.clone().oneshot(missing_req).await.unwrap();
        assert_eq!(missing_res.status(), StatusCode::NOT_FOUND);

        let fault_req = Request::builder()
            .method("POST")
            .uri("/evaluate")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"flag_key":"canary_checkout_v2","user_id":"trigger-error"}"#,
            ))
            .unwrap();
        let fault_res = app.oneshot(fault_req).await.unwrap();
        assert_eq!(fault_res.status(), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[tokio::test]
    async fn metrics_endpoint_exposes_custom_prometheus_metrics() {
        let app = build_router(AppState::new());

        let _ = app
            .clone()
            .oneshot(Request::builder().uri("/health").body(Body::empty()).unwrap())
            .await
            .unwrap();

        let metrics_res = app
            .oneshot(Request::builder().uri("/metrics").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(metrics_res.status(), StatusCode::OK);

        let body = String::from_utf8(
            metrics_res
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        )
        .unwrap();

        assert!(body.contains("canaryflag_http_requests_total"));
        assert!(body.contains("canaryflag_http_request_duration_seconds"));
        assert!(body.contains("canaryflag_active_flags"));
    }
}
