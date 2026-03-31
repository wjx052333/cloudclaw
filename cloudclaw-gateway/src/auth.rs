use axum::{
    extract::{Request, State},
    http::{header, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use cloudclaw_core::{ApiError, JwtClaims, TenantId};
use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};

/// Gateway 共享状态（auth 部分）
#[derive(Clone)]
pub struct AuthState {
    pub decoding_key: DecodingKey,
    pub validation:   Validation,
}

impl AuthState {
    pub fn from_pem(public_key_pem: &[u8]) -> anyhow::Result<Self> {
        let decoding_key = DecodingKey::from_ec_pem(public_key_pem)
            .map_err(|e| anyhow::anyhow!("invalid EC public key: {e}"))?;
        let mut validation = Validation::new(Algorithm::ES256);
        validation.validate_exp = true;
        Ok(Self { decoding_key, validation })
    }
}

/// Axum 中间件：验证 JWT Bearer Token，提取 TenantId 注入 Extension
pub async fn jwt_auth_middleware(
    State(state): State<AuthState>,
    mut request: Request,
    next: Next,
) -> Response {
    let token = match extract_bearer_token(request.headers()) {
        Some(t) => t,
        None => return unauthorized("missing bearer token"),
    };

    let claims = match decode::<JwtClaims>(token, &state.decoding_key, &state.validation) {
        Ok(data) => data.claims,
        Err(e)   => return unauthorized(&format!("invalid token: {e}")),
    };

    let tenant_id = TenantId(claims.tenant_id);
    request.extensions_mut().insert(tenant_id);
    request.extensions_mut().insert(claims);

    next.run(request).await
}

fn extract_bearer_token(headers: &axum::http::HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
}

fn unauthorized(msg: &str) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(ApiError {
            code:    "unauthorized".to_string(),
            message: msg.to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
        middleware,
        routing::get,
        Router,
    };
    use chrono::Utc;
    use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
    use tower::ServiceExt;
    use uuid::Uuid;

    /// 测试用密钥对：使用 `p256` crate 在内存中生成，无文件依赖，CI 安全。
    fn test_keys() -> (EncodingKey, DecodingKey) {
        use p256::{
            pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding},
            SecretKey,
        };
        use rand::rngs::OsRng;

        let secret = SecretKey::random(&mut OsRng);
        let private_pem = secret
            .to_pkcs8_pem(LineEnding::LF)
            .expect("encode private pem");
        let public_pem = secret
            .public_key()
            .to_public_key_pem(LineEnding::LF)
            .expect("encode public pem");

        (
            EncodingKey::from_ec_pem(private_pem.as_bytes()).unwrap(),
            DecodingKey::from_ec_pem(public_pem.as_bytes()).unwrap(),
        )
    }

    fn make_token(encoding_key: &EncodingKey, expired: bool) -> String {
        let now = Utc::now().timestamp();
        let claims = JwtClaims {
            tenant_id: Uuid::new_v4(),
            user_id:   Uuid::new_v4(),
            scopes:    vec!["agent:write".to_string()],
            iat: now,
            exp: if expired { now - 100 } else { now + 86400 },
        };
        encode(&Header::new(Algorithm::ES256), &claims, encoding_key).unwrap()
    }

    fn test_router(auth_state: AuthState) -> Router {
        Router::new()
            .route("/protected", get(|| async { "ok" }))
            .layer(middleware::from_fn_with_state(auth_state, jwt_auth_middleware))
    }

    #[tokio::test]
    async fn test_missing_token_returns_401() {
        let (_, decoding_key) = test_keys();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.validate_exp = true;
        let state = AuthState { decoding_key, validation };
        let app = test_router(state);

        let resp = app
            .oneshot(Request::builder().uri("/protected").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_valid_token_returns_200() {
        let (encoding_key, decoding_key) = test_keys();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.validate_exp = true;
        let state = AuthState { decoding_key, validation };
        let app = test_router(state);

        let token = make_token(&encoding_key, false);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/protected")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_expired_token_returns_401() {
        let (encoding_key, decoding_key) = test_keys();
        let mut validation = Validation::new(Algorithm::ES256);
        validation.validate_exp = true;
        let state = AuthState { decoding_key, validation };
        let app = test_router(state);

        let token = make_token(&encoding_key, true);
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/protected")
                    .header("Authorization", format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
}
