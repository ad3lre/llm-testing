//! Persistence layer for Luma (PostgreSQL via SQLx).
//!
//! Uses runtime queries (not the compile-time `query!` macros) so the workspace
//! builds without a live database. Redis support is intentionally deferred; see
//! [`RedisHandle`] for the placeholder seam.

mod models;

pub use models::*;

use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use uuid::Uuid;

/// Embedded migrations from `infra/migrations` (relative to this crate manifest).
pub static MIGRATOR: Migrator = sqlx::migrate!("../../../infra/migrations");

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlx(#[from] sqlx::Error),
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error("not found")]
    NotFound,
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Thin wrapper around a Postgres connection pool with Luma-specific helpers.
#[derive(Clone)]
pub struct Store {
    pool: PgPool,
}

impl Store {
    /// Create a lazily-connected store. The pool does not open a connection
    /// until first use, so the API can boot without a running database and
    /// surface readiness through [`Store::ping`].
    pub fn connect_lazy(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            // Fail fast so readiness probes don't hang when the DB is down.
            .acquire_timeout(std::time::Duration::from_secs(3))
            .connect_lazy(database_url)?;
        Ok(Self { pool })
    }

    /// Eagerly connect (used by tooling/tests that require a live DB).
    pub async fn connect(database_url: &str) -> Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .connect(database_url)
            .await?;
        Ok(Self { pool })
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Liveness/readiness probe.
    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    /// Apply pending migrations.
    pub async fn migrate(&self) -> Result<()> {
        MIGRATOR.run(&self.pool).await?;
        Ok(())
    }

    // --- calls -----------------------------------------------------------

    pub async fn create_call(&self, mode: CallMode) -> Result<Call> {
        let call = sqlx::query_as::<_, Call>(
            "INSERT INTO calls (id, mode, status) VALUES ($1, $2, $3) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(mode.as_str())
        .bind(CallStatus::Active.as_str())
        .fetch_one(&self.pool)
        .await?;
        Ok(call)
    }

    pub async fn end_call(&self, call_id: Uuid, status: CallStatus) -> Result<()> {
        sqlx::query("UPDATE calls SET status = $1, ended_at = now() WHERE id = $2")
            .bind(status.as_str())
            .bind(call_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_call(&self, call_id: Uuid) -> Result<Call> {
        sqlx::query_as::<_, Call>("SELECT * FROM calls WHERE id = $1")
            .bind(call_id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::NotFound)
    }

    pub async fn list_calls(&self, limit: i64) -> Result<Vec<Call>> {
        let calls =
            sqlx::query_as::<_, Call>("SELECT * FROM calls ORDER BY started_at DESC LIMIT $1")
                .bind(limit)
                .fetch_all(&self.pool)
                .await?;
        Ok(calls)
    }

    pub async fn list_chat_sessions(&self, limit: i64) -> Result<Vec<Call>> {
        let calls = sqlx::query_as::<_, Call>(
            "SELECT * FROM calls WHERE mode = $1 ORDER BY updated_at DESC LIMIT $2",
        )
        .bind(CallMode::TextChat.as_str())
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(calls)
    }

    pub async fn create_chat_session(&self, model: &str, title: Option<&str>) -> Result<Call> {
        let call = sqlx::query_as::<_, Call>(
            "INSERT INTO calls (id, mode, status, model, title) \
             VALUES ($1, $2, $3, $4, $5) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(CallMode::TextChat.as_str())
        .bind(CallStatus::Completed.as_str())
        .bind(model)
        .bind(title)
        .fetch_one(&self.pool)
        .await?;
        Ok(call)
    }

    pub async fn touch_chat_session(&self, call_id: Uuid) -> Result<()> {
        sqlx::query("UPDATE calls SET updated_at = now() WHERE id = $1")
            .bind(call_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn update_chat_session(
        &self,
        call_id: Uuid,
        title: Option<&str>,
        model: Option<&str>,
    ) -> Result<()> {
        if title.is_some() {
            sqlx::query("UPDATE calls SET title = $1, updated_at = now() WHERE id = $2")
                .bind(title)
                .bind(call_id)
                .execute(&self.pool)
                .await?;
        }
        if model.is_some() {
            sqlx::query("UPDATE calls SET model = $1, updated_at = now() WHERE id = $2")
                .bind(model)
                .bind(call_id)
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn delete_call(&self, call_id: Uuid) -> Result<()> {
        let rows = sqlx::query("DELETE FROM calls WHERE id = $1")
            .bind(call_id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        if rows == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    // --- turns -----------------------------------------------------------

    pub async fn insert_turn(
        &self,
        call_id: Uuid,
        role: TurnRole,
        text: &str,
        audio_ref: Option<&str>,
        latency_ms: Option<i32>,
    ) -> Result<Turn> {
        let turn = sqlx::query_as::<_, Turn>(
            "INSERT INTO turns (id, call_id, role, text, audio_ref, latency_ms) \
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(call_id)
        .bind(role.as_str())
        .bind(text)
        .bind(audio_ref)
        .bind(latency_ms)
        .fetch_one(&self.pool)
        .await?;
        Ok(turn)
    }

    pub async fn list_turns(&self, call_id: Uuid) -> Result<Vec<Turn>> {
        let turns = sqlx::query_as::<_, Turn>(
            "SELECT * FROM turns WHERE call_id = $1 ORDER BY created_at ASC",
        )
        .bind(call_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(turns)
    }

    /// Recent turns for building LLM context.
    pub async fn recent_turns(&self, call_id: Uuid, limit: i64) -> Result<Vec<Turn>> {
        let mut turns = sqlx::query_as::<_, Turn>(
            "SELECT * FROM turns WHERE call_id = $1 ORDER BY created_at DESC LIMIT $2",
        )
        .bind(call_id)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        turns.reverse();
        Ok(turns)
    }

    // --- metrics ---------------------------------------------------------

    pub async fn insert_metrics(&self, m: &NewCallMetrics) -> Result<CallMetrics> {
        let row = sqlx::query_as::<_, CallMetrics>(
            "INSERT INTO call_metrics \
             (id, call_id, turn_id, vad_end_ms, asr_complete_ms, llm_first_token_ms, \
              tts_first_chunk_ms, playback_start_ms, total_turn_ms) \
             VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(m.call_id)
        .bind(m.turn_id)
        .bind(m.vad_end_ms)
        .bind(m.asr_complete_ms)
        .bind(m.llm_first_token_ms)
        .bind(m.tts_first_chunk_ms)
        .bind(m.playback_start_ms)
        .bind(m.total_turn_ms)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn list_metrics(&self, call_id: Uuid) -> Result<Vec<CallMetrics>> {
        let rows = sqlx::query_as::<_, CallMetrics>(
            "SELECT * FROM call_metrics WHERE call_id = $1 ORDER BY created_at ASC",
        )
        .bind(call_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    // --- settings --------------------------------------------------------

    pub async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        let row = sqlx::query_as::<_, Setting>("SELECT * FROM settings WHERE key = $1")
            .bind(key)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(|s| s.value_json))
    }

    pub async fn set_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        sqlx::query(
            "INSERT INTO settings (key, value_json) VALUES ($1, $2) \
             ON CONFLICT (key) DO UPDATE SET value_json = EXCLUDED.value_json",
        )
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_settings(&self) -> Result<Vec<Setting>> {
        let rows = sqlx::query_as::<_, Setting>("SELECT * FROM settings ORDER BY key")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    // --- ASR benchmarks --------------------------------------------------

    pub async fn insert_benchmark(
        &self,
        provider: &str,
        wav_hash: &str,
        transcript: &str,
        wer: Option<f64>,
        latency_ms: Option<i32>,
    ) -> Result<AsrBenchmark> {
        let row = sqlx::query_as::<_, AsrBenchmark>(
            "INSERT INTO asr_benchmarks (id, provider, wav_hash, transcript, wer, latency_ms) \
             VALUES ($1,$2,$3,$4,$5,$6) RETURNING *",
        )
        .bind(Uuid::new_v4())
        .bind(provider)
        .bind(wav_hash)
        .bind(transcript)
        .bind(wer)
        .bind(latency_ms)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn list_benchmarks(&self) -> Result<Vec<AsrBenchmark>> {
        let rows = sqlx::query_as::<_, AsrBenchmark>(
            "SELECT * FROM asr_benchmarks ORDER BY created_at DESC LIMIT 500",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }
}

/// Placeholder for optional Redis usage (caching, pub/sub for live events).
/// Redis is optional in early phases; this seam keeps the dependency out of
/// the build until it is actually needed.
#[derive(Clone, Default)]
pub struct RedisHandle {
    pub url: Option<String>,
}
