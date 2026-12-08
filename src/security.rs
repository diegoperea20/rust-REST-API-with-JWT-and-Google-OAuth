use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::{decode, encode, Algorithm, DecodingKey, EncodingKey, Header, Validation};
use pbkdf2::pbkdf2_hmac;
use rand::RngCore;
use scrypt::{scrypt, Params};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use subtle::ConstantTimeEq;
use thiserror::Error;
use uuid::Uuid;

const SALT_BYTES: usize = 16;
const SCRYPT_N: u32 = 32768;
const SCRYPT_R: u32 = 8;
const SCRYPT_P: u32 = 1;
const SCRYPT_LEN: usize = 64;

#[derive(Debug, Error)]
pub enum PasswordError {
    #[error("parámetros de scrypt inválidos: {0}")]
    Params(String),
    #[error("no se pudo calcular scrypt: {0}")]
    Scrypt(String),
}

/// Genera un hash compatible con `werkzeug.security.generate_password_hash`.
pub fn hash_password(password: &str) -> Result<String, PasswordError> {
    let mut salt_bytes = [0u8; SALT_BYTES];
    rand::thread_rng().fill_bytes(&mut salt_bytes);
    let salt = URL_SAFE_NO_PAD.encode(salt_bytes);

    let params = Params::new(log2(SCRYPT_N), SCRYPT_R, SCRYPT_P, SCRYPT_LEN)
        .map_err(|err| PasswordError::Params(err.to_string()))?;
    let mut output = [0u8; SCRYPT_LEN];
    scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut output)
        .map_err(|err| PasswordError::Scrypt(err.to_string()))?;

    Ok(format!(
        "scrypt:{SCRYPT_N}:{SCRYPT_R}:{SCRYPT_P}${salt}${}",
        hex::encode(output)
    ))
}

/// Verifica hashes de Werkzeug 3.x (`scrypt`) y hashes `pbkdf2` heredados.
pub fn verify_password(stored: &str, password: &str) -> bool {
    let mut parts = stored.splitn(3, '$');
    let (Some(method), Some(salt), Some(expected_hex)) = (parts.next(), parts.next(), parts.next())
    else {
        return false;
    };

    let expected = match hex::decode(expected_hex) {
        Ok(value) if !value.is_empty() => value,
        _ => return false,
    };

    let computed = match compute_hash(method, salt, password, expected.len()) {
        Some(value) => value,
        None => return false,
    };

    computed.ct_eq(&expected).into()
}

fn compute_hash(method: &str, salt: &str, password: &str, dklen: usize) -> Option<Vec<u8>> {
    let mut parts = method.split(':');
    match parts.next()? {
        "scrypt" => {
            let n = match parts.next() {
                Some(value) => value.parse::<u32>().ok()?,
                None => SCRYPT_N,
            };
            let r = match parts.next() {
                Some(value) => value.parse::<u32>().ok()?,
                None => SCRYPT_R,
            };
            let p = match parts.next() {
                Some(value) => value.parse::<u32>().ok()?,
                None => SCRYPT_P,
            };

            if !n.is_power_of_two() || r == 0 || p == 0 {
                return None;
            }

            let params = Params::new(log2(n), r, p, dklen).ok()?;
            let mut output = vec![0u8; dklen];
            scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut output).ok()?;
            Some(output)
        }
        "pbkdf2" => {
            let hash_name = parts.next().unwrap_or("sha256");
            let iterations = parts
                .next()
                .and_then(|value| value.parse::<u32>().ok())
                .unwrap_or(1_000_000);
            if iterations == 0 {
                return None;
            }

            let mut output = vec![0u8; dklen];
            match hash_name {
                "sha256" => pbkdf2_hmac::<Sha256>(
                    password.as_bytes(),
                    salt.as_bytes(),
                    iterations,
                    &mut output,
                ),
                "sha512" => pbkdf2_hmac::<Sha512>(
                    password.as_bytes(),
                    salt.as_bytes(),
                    iterations,
                    &mut output,
                ),
                "sha1" => pbkdf2_hmac::<Sha1>(
                    password.as_bytes(),
                    salt.as_bytes(),
                    iterations,
                    &mut output,
                ),
                _ => return None,
            }
            Some(output)
        }
        _ => None,
    }
}

fn log2(value: u32) -> u8 {
    value.trailing_zeros() as u8
}

pub fn random_urlsafe(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buffer);
    URL_SAFE_NO_PAD.encode(buffer)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub iat: i64,
    pub nbf: i64,
    pub jti: String,
    pub exp: i64,
    #[serde(default)]
    pub fresh: bool,
    #[serde(default)]
    pub csrf: String,
    #[serde(rename = "type", default = "default_token_type")]
    pub typ: String,
}

fn default_token_type() -> String {
    "access".to_string()
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum JwtError {
    #[error("token expirado")]
    Expired,
    #[error("token inválido")]
    Invalid,
}

/// Emite un token con los mismos claims que Flask-JWT-Extended.
pub fn create_access_token(
    username: &str,
    secret: &str,
    expires_secs: i64,
) -> Result<String, JwtError> {
    let now = Utc::now().timestamp();
    let claims = Claims {
        sub: username.to_string(),
        iat: now,
        nbf: now,
        jti: Uuid::new_v4().to_string(),
        exp: now + expires_secs.max(1),
        fresh: false,
        csrf: Uuid::new_v4().to_string(),
        typ: "access".to_string(),
    };

    let mut header = Header::new(Algorithm::HS256);
    header.typ = Some("JWT".to_string());

    encode(
        &header,
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|_| JwtError::Invalid)
}

pub fn decode_access_token(token: &str, secret: &str) -> Result<Claims, JwtError> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    validation.validate_nbf = true;
    validation.leeway = 0;
    validation.required_spec_claims = ["exp".to_string()].into_iter().collect();

    let data = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map_err(|err| match err.kind() {
        ErrorKind::ExpiredSignature => JwtError::Expired,
        _ => JwtError::Invalid,
    })?;

    if data.claims.sub.trim().is_empty() || data.claims.typ == "refresh" {
        return Err(JwtError::Invalid);
    }

    Ok(data.claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRYPT_VECTOR: &str = "scrypt:32768:8:1$abcdefghijklmnopqrstuv$4abae61b6038d753d6fcb25a104934ce13ef2ecb9201bd8ce06cbca8498d7bf35a262dd8daea62da72cd371764baef159f15f61c24eb47b695372737b025e8d6";
    const PBKDF2_VECTOR: &str = "pbkdf2:sha256:1000$abcdefghijklmnopqrstuv$9eec97e02b1bffd5699a98331f0c5d1198e3b6be25f49c3613f713dfe97c00b5";

    #[test]
    fn verifies_werkzeug_scrypt_vector() {
        assert!(verify_password(SCRYPT_VECTOR, "password123"));
        assert!(!verify_password(SCRYPT_VECTOR, "password124"));
    }

    #[test]
    fn verifies_werkzeug_pbkdf2_vector() {
        assert!(verify_password(PBKDF2_VECTOR, "password123"));
        assert!(!verify_password(PBKDF2_VECTOR, "wrong"));
    }

    #[test]
    fn generated_hash_can_be_verified() {
        let hash = hash_password("secreto-123").expect("hash");
        assert!(hash.starts_with("scrypt:32768:8:1$"));
        assert!(verify_password(&hash, "secreto-123"));
        assert!(!verify_password(&hash, "otro"));
    }

    #[test]
    fn jwt_round_trip() {
        let token = create_access_token("user@example.com", "secret", 3600).expect("token");
        let claims = decode_access_token(&token, "secret").expect("claims");
        assert_eq!(claims.sub, "user@example.com");
        assert_eq!(claims.typ, "access");
    }

    #[test]
    fn jwt_rejects_wrong_secret() {
        let token = create_access_token("user@example.com", "secret", 3600).expect("token");
        assert_eq!(
            decode_access_token(&token, "other").unwrap_err(),
            JwtError::Invalid
        );
    }

    #[test]
    fn jwt_reports_expired() {
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: "user@example.com".into(),
            iat: now - 7200,
            nbf: now - 7200,
            jti: "jti".into(),
            exp: now - 3600,
            fresh: false,
            csrf: "csrf".into(),
            typ: "access".into(),
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(b"secret"),
        )
        .expect("token");
        assert_eq!(
            decode_access_token(&token, "secret").unwrap_err(),
            JwtError::Expired
        );
    }

    #[test]
    fn random_values_are_url_safe_and_unique() {
        let first = random_urlsafe(32);
        let second = random_urlsafe(32);
        assert_eq!(first.len(), 43);
        assert_ne!(first, second);
        assert!(first
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'));
    }
}
