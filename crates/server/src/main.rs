mod database;
mod config;

use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use axum::{
    async_trait,
    extract::{FromRef, FromRequestParts, Path, State},
    http::{header, request::Parts, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::{Duration, Utc};
use haksul_domain::{
    Answer, AuthResponse, Citation, CreateAnswerRequest, CreateCitationRequest,
    CreateQuestionRequest, LoginRequest, RegisterRequest, User,
};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use sha2::Sha256;
use sqlx::{postgres::PgPoolOptions, PgPool, Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    session_secret: String,
}

#[derive(Clone, Debug)]
pub struct AuthUser {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
}

#[async_trait]
impl<S> FromRequestParts<S> for AuthUser
where
    S: Send + Sync,
    AppState: FromRef<S>,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let app_state = AppState::from_ref(state);
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                parts
                    .headers
                    .get(header::COOKIE)
                    .and_then(|value| value.to_str().ok())
                    .and_then(|cookies| {
                        cookies.split(';').find_map(|cookie| {
                            let (name, value) = cookie.trim().split_once('=')?;
                            (name == "haksul_session").then_some(value.trim())
                        })
                    })
            })
            .ok_or(ApiError::unauthorized())?;

        let token_hash = hash_session_token(token, &app_state.session_secret);
        let now = Utc::now();
        let record = sqlx::query_as::<_, (Uuid, String, String)>(
            r#"SELECT u.id, u.email, u.display_name
               FROM sessions s
               JOIN users u ON u.id = s.user_id
               WHERE s.token_hash = $1 AND s.expires_at > $2"#,
        )
        .bind(token_hash)
        .bind(now)
        .fetch_optional(&app_state.db)
        .await
        .map_err(ApiError::database)?
        .ok_or(ApiError::unauthorized())?;

        Ok(AuthUser {
            id: record.0,
            email: record.1,
            display_name: record.2,
        })
    }
}

#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    message: &'static str,
}

impl ApiError {
    fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            message: "Authentication required",
        }
    }

    fn bad_request(message: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message,
        }
    }

    fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: "Record not found",
        }
    }

    fn database(error: sqlx::Error) -> Self {
        tracing::error!(%error, "Database operation failed");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: "Database operation failed",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(serde_json::json!({ "error": self.message }))).into_response()
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let config = config::ServerConfig::from_env();
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await
        .expect("Unable to connect to PostgreSQL");

    database::migrate(&pool)
        .await
        .expect("Unable to run PostgreSQL migrations");

    let app = app(AppState {
        db: pool,
        session_secret: config.session_secret,
    });
    let listener = tokio::net::TcpListener::bind(config.bind_addr)
        .await
        .expect("Unable to bind server");
    tracing::info!("Haksul server listening on {}", config.bind_addr);
    axum::serve(listener, app).await.expect("Server failed");
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/api/auth/register", post(register))
        .route("/api/auth/login", post(login))
        .route("/api/fields", get(list_fields).post(create_field))
        .route("/api/questions", get(list_questions).post(create_question))
        .route("/api/questions/:id", get(get_question))
        .route("/api/questions/:id/answers", post(create_answer).get(list_answers))
        .route("/api/answers/:id/citations", post(create_citation).get(list_citations))
        .route("/api/answers/:id/vote", post(vote_answer))
        .with_state(state)
}

async fn health(State(state): State<AppState>) -> impl IntoResponse {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.db)
        .await
    {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ok", "database": "ok" })),
        ),
        Err(error) => {
            tracing::error!(%error, "Database health check failed");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({
                    "status": "unavailable",
                    "database": "unavailable"
                })),
            )
        }
    }
}

fn hash_password(password: &str) -> Result<String, ApiError> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| ApiError::bad_request("Unable to hash password"))
}

fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .ok()
        .and_then(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .ok()
        })
        .is_some()
}

async fn create_session(
    tx: &mut Transaction<'_, Postgres>,
    user_id: Uuid,
    session_secret: &str,
) -> Result<String, ApiError> {
    let mut random_token = [0_u8; 32];
    OsRng.fill_bytes(&mut random_token);
    let token = hex::encode(random_token);
    let token_hash = hash_session_token(&token, session_secret);
    sqlx::query(
        "INSERT INTO sessions (user_id, token_hash, expires_at) VALUES ($1, $2, $3)",
    )
    .bind(user_id)
    .bind(token_hash)
    .bind(Utc::now() + Duration::days(30))
    .execute(&mut **tx)
    .await
    .map_err(ApiError::database)?;
    Ok(token)
}

fn hash_session_token(token: &str, session_secret: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(session_secret.as_bytes())
        .expect("HMAC accepts keys of any length");
    mac.update(token.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

async fn register(
    State(state): State<AppState>,
    Json(request): Json<RegisterRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    if request.email.trim().is_empty()
        || request.display_name.trim().is_empty()
        || request.password.len() < 8
    {
        return Err(ApiError::bad_request(
            "Email and display name are required; password must contain at least 8 characters",
        ));
    }

    let password_hash = hash_password(&request.password)?;
    let mut tx = state.db.begin().await.map_err(ApiError::database)?;
    let user = sqlx::query_as::<_, (Uuid, String, String)>(
        r#"INSERT INTO users (email, display_name, password_hash)
           VALUES ($1, $2, $3)
           RETURNING id, email, display_name"#,
    )
    .bind(request.email.trim().to_lowercase())
    .bind(request.display_name.trim())
    .bind(password_hash)
    .fetch_one(&mut *tx)
    .await
    .map_err(|error| match error {
        sqlx::Error::Database(database_error)
            if database_error.is_unique_violation() =>
        {
            ApiError::bad_request("An account with this email already exists")
        }
        error => ApiError::database(error),
    })?;

    let token = create_session(&mut tx, user.0, &state.session_secret).await?;
    tx.commit().await.map_err(ApiError::database)?;

    Ok(Json(AuthResponse {
        token,
        user: User {
            id: user.0,
            email: user.1,
            display_name: user.2,
        },
    }))
}

async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<Json<AuthResponse>, ApiError> {
    let record = sqlx::query_as::<_, (Uuid, String, String, String)>(
        "SELECT id, email, display_name, password_hash FROM users WHERE email = $1",
    )
    .bind(request.email.trim().to_lowercase())
    .fetch_optional(&state.db)
    .await
    .map_err(ApiError::database)?
    .ok_or(ApiError::unauthorized())?;

    if !verify_password(&request.password, &record.3) {
        return Err(ApiError::unauthorized());
    }

    let mut tx = state.db.begin().await.map_err(ApiError::database)?;
    let token = create_session(&mut tx, record.0, &state.session_secret).await?;
    tx.commit().await.map_err(ApiError::database)?;

    Ok(Json(AuthResponse {
        token,
        user: User {
            id: record.0,
            email: record.1,
            display_name: record.2,
        },
    }))
}

#[derive(serde::Deserialize)]
struct CreateFieldRequest {
    name: String,
}

async fn list_fields(
    State(state): State<AppState>,
) -> Result<Json<Vec<haksul_domain::Field>>, ApiError> {
    database::list_fields(&state.db)
        .await
        .map(Json)
        .map_err(ApiError::database)
}

async fn create_field(
    State(state): State<AppState>,
    _user: AuthUser,
    Json(request): Json<CreateFieldRequest>,
) -> Result<(StatusCode, Json<haksul_domain::Field>), ApiError> {
    let name = request.name.trim();
    if name.is_empty() {
        return Err(ApiError::bad_request("Field name is required"));
    }
    let slug = name
        .chars()
        .flat_map(char::to_lowercase)
        .map(|character| if character.is_ascii_alphanumeric() { character } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if slug.is_empty() {
        return Err(ApiError::bad_request("Field name is required"));
    }

    let row = sqlx::query_as::<_, (Uuid, String, String)>(
        r#"INSERT INTO fields (name, slug)
           VALUES ($1, $2)
           RETURNING id, name, slug"#,
    )
    .bind(name)
    .bind(slug)
    .fetch_one(&state.db)
    .await
    .map_err(|error| match error {
        sqlx::Error::Database(database_error)
            if database_error.is_unique_violation() =>
        {
            ApiError::bad_request("A field with this name already exists")
        }
        error => ApiError::database(error),
    })?;

    Ok((StatusCode::CREATED, Json(haksul_domain::Field {
        id: row.0,
        name: row.1,
        slug: row.2,
    })))
}

async fn list_questions(
    State(state): State<AppState>,
) -> Result<Json<Vec<haksul_domain::Question>>, ApiError> {
    database::list_questions(&state.db)
        .await
        .map(Json)
        .map_err(ApiError::database)
}

async fn get_question(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<haksul_domain::Question>, ApiError> {
    database::get_question(&state.db, id)
        .await
        .map_err(ApiError::database)?
        .map(Json)
        .ok_or(ApiError::not_found())
}

async fn create_question(
    State(state): State<AppState>,
    user: AuthUser,
    Json(request): Json<CreateQuestionRequest>,
) -> Result<(StatusCode, Json<haksul_domain::Question>), ApiError> {
    if request.title.trim().is_empty() {
        return Err(ApiError::bad_request("Title is required"));
    }

    let row = sqlx::query_as::<_, (
        Uuid,
        Uuid,
        Option<Uuid>,
        String,
        String,
        i32,
        i32,
        i32,
    )>(
        r#"INSERT INTO questions (author_id, field_id, title, body)
           VALUES ($1, $2, $3, $4)
           RETURNING id, author_id, field_id, title, body, answer_count,
                     citation_count, upvote_count"#,
    )
    .bind(user.id)
    .bind(request.field_id)
    .bind(request.title.trim())
    .bind(request.body.trim())
    .fetch_one(&state.db)
    .await
    .map_err(ApiError::database)?;

    Ok((StatusCode::CREATED, Json(haksul_domain::Question {
        id: row.0,
        author_id: row.1,
        field_id: row.2,
        title: row.3,
        body: row.4,
        answer_count: row.5,
        citation_count: row.6,
        upvote_count: row.7,
    })))
}

async fn list_answers(
    State(state): State<AppState>,
    Path(question_id): Path<Uuid>,
) -> Result<Json<Vec<Answer>>, ApiError> {
    database::list_answers(&state.db, question_id)
        .await
        .map(Json)
        .map_err(ApiError::database)
}

async fn create_answer(
    State(state): State<AppState>,
    user: AuthUser,
    Path(question_id): Path<Uuid>,
    Json(request): Json<CreateAnswerRequest>,
) -> Result<(StatusCode, Json<Answer>), ApiError> {
    if request.body.trim().is_empty() {
        return Err(ApiError::bad_request("Answer content is required"));
    }
    if sqlx::query_scalar::<_, i32>("SELECT 1 FROM questions WHERE id = $1")
        .bind(question_id)
        .fetch_optional(&state.db)
        .await
        .map_err(ApiError::database)?
        .is_none()
    {
        return Err(ApiError::not_found());
    }

    let mut tx = state.db.begin().await.map_err(ApiError::database)?;
    let row = sqlx::query_as::<_, (Uuid, Uuid, Uuid, String, i32)>(
        r#"INSERT INTO answers (question_id, author_id, body)
           VALUES ($1, $2, $3)
           RETURNING id, question_id, author_id, body, upvote_count"#,
    )
    .bind(question_id)
    .bind(user.id)
    .bind(request.body.trim())
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::database)?;
    sqlx::query(
        "UPDATE questions SET answer_count = answer_count + 1 WHERE id = $1",
    )
    .bind(question_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::database)?;
    tx.commit().await.map_err(ApiError::database)?;

    Ok((StatusCode::CREATED, Json(Answer {
        id: row.0,
        question_id: row.1,
        author_id: row.2,
        body: row.3,
        upvote_count: row.4,
    })))
}

async fn list_citations(
    State(state): State<AppState>,
    Path(answer_id): Path<Uuid>,
) -> Result<Json<Vec<Citation>>, ApiError> {
    database::list_citations(&state.db, answer_id)
        .await
        .map(Json)
        .map_err(ApiError::database)
}

async fn create_citation(
    State(state): State<AppState>,
    user: AuthUser,
    Path(answer_id): Path<Uuid>,
    Json(request): Json<CreateCitationRequest>,
) -> Result<(StatusCode, Json<Citation>), ApiError> {
    if request.title.trim().is_empty() || request.url.trim().is_empty() {
        return Err(ApiError::bad_request("Citation title and URL are required"));
    }
    let mut tx = state.db.begin().await.map_err(ApiError::database)?;
    let answer_author = sqlx::query_scalar::<_, Uuid>(
        "SELECT author_id FROM answers WHERE id = $1",
    )
    .bind(answer_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ApiError::database)?
    .ok_or(ApiError::not_found())?;
    let _ = (user.id, answer_author);

    let row = sqlx::query_as::<_, (Uuid, Uuid, String, String, Option<String>, Option<String>)>(
        r#"INSERT INTO citations (answer_id, title, url, authors, published_at)
           VALUES ($1, $2, $3, $4, $5)
           RETURNING id, answer_id, title, url, authors, published_at"#,
    )
    .bind(answer_id)
    .bind(request.title.trim())
    .bind(request.url.trim())
    .bind(request.authors)
    .bind(request.published_at)
    .fetch_one(&mut *tx)
    .await
    .map_err(ApiError::database)?;

    sqlx::query(
        r#"UPDATE questions q
           SET citation_count = citation_count + 1
           FROM answers a
           WHERE a.id = $1 AND q.id = a.question_id"#,
    )
    .bind(answer_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::database)?;
    tx.commit().await.map_err(ApiError::database)?;

    Ok((StatusCode::CREATED, Json(Citation {
        id: row.0,
        answer_id: row.1,
        title: row.2,
        url: row.3,
        authors: row.4,
        published_at: row.5,
    })))
}

#[derive(serde::Deserialize)]
struct VoteRequest {
    direction: i16,
}

async fn vote_answer(
    State(state): State<AppState>,
    user: AuthUser,
    Path(answer_id): Path<Uuid>,
    Json(request): Json<VoteRequest>,
) -> Result<StatusCode, ApiError> {
    if !(-1..=1).contains(&request.direction) {
        return Err(ApiError::bad_request("Vote direction must be -1, 0, or 1"));
    }
    let mut tx = state.db.begin().await.map_err(ApiError::database)?;
    let old_direction = sqlx::query_scalar::<_, i16>(
        "SELECT direction FROM answer_votes WHERE answer_id = $1 AND user_id = $2",
    )
    .bind(answer_id)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(ApiError::database)?
    .unwrap_or(0);

    if sqlx::query_scalar::<_, i32>("SELECT 1 FROM answers WHERE id = $1")
        .bind(answer_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(ApiError::database)?
        .is_none()
    {
        return Err(ApiError::not_found());
    }

    sqlx::query(
        r#"INSERT INTO answer_votes (answer_id, user_id, direction)
           VALUES ($1, $2, $3)
           ON CONFLICT (answer_id, user_id)
           DO UPDATE SET direction = EXCLUDED.direction"#,
    )
    .bind(answer_id)
    .bind(user.id)
    .bind(request.direction)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::database)?;

    let delta = i32::from(request.direction) - i32::from(old_direction);
    sqlx::query(
        r#"UPDATE answers
           SET upvote_count = GREATEST(upvote_count + $1, 0)
           WHERE id = $2"#,
    )
    .bind(delta)
    .bind(answer_id)
    .execute(&mut *tx)
    .await
    .map_err(ApiError::database)?;
    tx.commit().await.map_err(ApiError::database)?;
    Ok(StatusCode::NO_CONTENT)
}
