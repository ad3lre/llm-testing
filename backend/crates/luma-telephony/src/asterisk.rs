//! Asterisk ARI integration (Phase 2).
//!
//! Flow (no voice-logic changes required):
//!
//! ```text
//! Inbound Call → Stasis App → External Media → AudioStream Adapter → Voice Pipeline
//! ```
//!
//! This is a configuration/seam stub: it captures connection parameters and the
//! intended surface. The WebSocket event loop and external-media bridge are
//! implemented when telephony is enabled.

use crate::TelephonyError;

#[derive(Debug, Clone)]
pub struct AsteriskConfig {
    pub ari_url: String,
    pub username: String,
    pub password: String,
    pub app_name: String,
}

impl AsteriskConfig {
    pub fn from_env() -> Self {
        Self {
            ari_url: std::env::var("ASTERISK_ARI_URL")
                .unwrap_or_else(|_| "http://localhost:8088".into()),
            username: std::env::var("ASTERISK_ARI_USER").unwrap_or_else(|_| "luma".into()),
            password: std::env::var("ASTERISK_ARI_PASSWORD").unwrap_or_default(),
            app_name: "luma".into(),
        }
    }
}

pub struct AsteriskAri {
    #[allow(dead_code)]
    cfg: AsteriskConfig,
    #[allow(dead_code)]
    http: reqwest::Client,
}

impl AsteriskAri {
    pub fn new(cfg: AsteriskConfig) -> Self {
        Self {
            cfg,
            http: reqwest::Client::new(),
        }
    }

    /// Connect to the ARI WebSocket and run the Stasis event loop.
    ///
    /// TODO(phase-2): subscribe to the Stasis app, accept inbound channels,
    /// start external media, and bridge frames into the voice pipeline.
    pub async fn run(&self) -> Result<(), TelephonyError> {
        Err(TelephonyError::NotImplemented(
            "Asterisk ARI is enabled in Phase 2",
        ))
    }
}
