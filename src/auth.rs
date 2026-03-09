//! JWT utilities for user sessions and OAuth CSRF state tokens.

use anyhow::Result;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// ── Session tokens (30-day, carry user_id) ───────────────────────────────────

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String, // user_id as UUID string
    pub exp: u64,
    pub iat: u64,
}

/// Create a JWT valid for 30 days.
pub fn create_token(user_id: Uuid, secret: &str) -> Result<String> {
    let now = chrono::Utc::now();
    let claims = Claims {
        sub: user_id.to_string(),
        exp: (now + chrono::Duration::days(30)).timestamp() as u64,
        iat: now.timestamp() as u64,
    };
    encode(&Header::default(), &claims, &EncodingKey::from_secret(secret.as_bytes()))
        .map_err(|e| anyhow::anyhow!("token creation failed: {e}"))
}

/// Verify a session JWT and return the embedded user_id.
pub fn decode_token(token: &str, secret: &str) -> Result<Uuid> {
    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|e| anyhow::anyhow!("token validation failed: {e}"))?;
    data.claims
        .sub
        .parse::<Uuid>()
        .map_err(|e| anyhow::anyhow!("invalid user id in token: {e}"))
}

// ── OAuth CSRF state tokens (10-minute, opaque to Google) ────────────────────

#[derive(Debug, Serialize, Deserialize)]
struct StateClaims {
    nonce:    String,
    exp:      u64,
    iat:      u64,
    guest_id: Option<String>, // guest user to migrate after OAuth sign-in
}

/// Create a short-lived signed state token for OAuth CSRF protection.
/// Optionally embeds a guest user ID to enable data migration after sign-in.
pub fn create_state_token(secret: &str, guest_id: Option<Uuid>) -> Result<String> {
    let now = chrono::Utc::now();
    let claims = StateClaims {
        nonce:    Uuid::new_v4().to_string(),
        exp:      (now + chrono::Duration::minutes(10)).timestamp() as u64,
        iat:      now.timestamp() as u64,
        guest_id: guest_id.map(|id| id.to_string()),
    };
    encode(&Header::default(), &claims, &EncodingKey::from_secret(secret.as_bytes()))
        .map_err(|e| anyhow::anyhow!("state token creation failed: {e}"))
}

/// Verifies the state token. Returns `Ok(guest_id_option)` on success, `Err` if invalid/expired.
pub fn verify_state_token(token: &str, secret: &str) -> Result<Option<Uuid>> {
    let data = decode::<StateClaims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .map_err(|e| anyhow::anyhow!("state token invalid: {e}"))?;
    let guest_id = data.claims.guest_id
        .as_deref()
        .map(str::parse::<Uuid>)
        .transpose()
        .map_err(|e| anyhow::anyhow!("invalid guest_id in state: {e}"))?;
    Ok(guest_id)
}
