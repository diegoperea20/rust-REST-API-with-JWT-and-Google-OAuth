use std::io::Read;
use std::net::SocketAddr;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Json;
use axum::routing::{get, post};
use axum::Router;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use rust_rest_google_oauth::build_router;
use rust_rest_google_oauth::config::Config;
use rust_rest_google_oauth::db;
use rust_rest_google_oauth::security::Claims;
use rust_rest_google_oauth::state::AppState;
use serde_json::{json, Value};
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use url::Url;

struct TestApp {
    base_url: String,
    _dir: TempDir,
    handle: JoinHandle<()>,
}

impl Drop for TestApp {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

struct MockGoogle {
    base_url: String,
    handle: JoinHandle<()>,
}

impl Drop for MockGoogle {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn start_app(mutate: impl FnOnce(&mut Config)) -> TestApp {
    let dir = tempfile::tempdir().expect("tempdir");
    let db_path = dir.path().join("app.db");
    let db_url = format!("sqlite:///{}", db_path.to_string_lossy().replace('\\', "/"));

    let mut config = Config::for_tests(db_url);
    mutate(&mut config);

    let pool = db::connect(&config.database_url).await.expect("db");
    db::ensure_schema(&pool).await.expect("schema");

    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    if config.public_base_url.is_none() {
        config.public_base_url = Some(format!("http://{addr}"));
    }

    let state = AppState::new(config, pool);
    let router = build_router(state);

    let handle = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .expect("server");
    });

    TestApp {
        base_url: format!("http://{addr}"),
        _dir: dir,
        handle,
    }
}

async fn start_mock_google() -> MockGoogle {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");
    let base_url = format!("http://{addr}");

    let metadata = json!({
        "authorization_endpoint": format!("{base_url}/authorize"),
        "token_endpoint": format!("{base_url}/token"),
        "userinfo_endpoint": format!("{base_url}/userinfo"),
    });

    let router = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/authorize", get(|| async { StatusCode::OK }))
        .route("/token", post(token))
        .route("/userinfo", get(userinfo))
        .with_state(metadata);

    let handle = tokio::spawn(async move {
        axum::serve(listener, router).await.expect("mock server");
    });

    MockGoogle { base_url, handle }
}

async fn discovery(State(metadata): State<Value>) -> Json<Value> {
    Json(metadata)
}

async fn token(_body: axum::body::Bytes) -> Json<Value> {
    Json(json!({
        "access_token": "mock-access-token",
        "token_type": "Bearer",
        "expires_in": 3600,
    }))
}

async fn userinfo(headers: HeaderMap) -> Json<Value> {
    let authorized = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        == Some("Bearer mock-access-token");

    if !authorized {
        return Json(json!({ "error": "unauthorized" }));
    }

    Json(json!({
        "email": "oauth@example.com",
        "email_verified": true,
        "name": "OAuth User",
    }))
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|err| panic!("JSON inválido ({err}): {}", self.body))
    }
}

async fn request(
    method: &'static str,
    url: String,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> HttpResponse {
    tokio::task::spawn_blocking(move || blocking_request(method, &url, &headers, body.as_deref()))
        .await
        .expect("http join")
}

fn blocking_request(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Option<&str>,
) -> HttpResponse {
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(20))
        .build();

    let mut req = agent.request(method, url);
    for (name, value) in headers {
        req = req.set(name, value);
    }

    let result = match body {
        Some(body) => req.send_string(body),
        None => req.call(),
    };

    let response = match result {
        Ok(response) => response,
        Err(ureq::Error::Status(_, response)) => response,
        Err(err) => panic!("error HTTP: {err}"),
    };

    let status = response.status();
    let mut collected = Vec::new();
    for name in response.headers_names() {
        for value in response.all(&name) {
            collected.push((name.clone(), value.to_string()));
        }
    }

    let mut body = String::new();
    response
        .into_reader()
        .read_to_string(&mut body)
        .expect("read body");

    HttpResponse {
        status,
        headers: collected,
        body,
    }
}

async fn api(
    app: &TestApp,
    method: &'static str,
    path: &str,
    headers: Vec<(String, String)>,
    body: Option<String>,
) -> HttpResponse {
    request(method, format!("{}{}", app.base_url, path), headers, body).await
}

async fn post_json(
    app: &TestApp,
    path: &str,
    value: &Value,
    mut headers: Vec<(String, String)>,
) -> HttpResponse {
    headers.push(("Content-Type".into(), "application/json".into()));
    api(app, "POST", path, headers, Some(value.to_string())).await
}

async fn put_json(
    app: &TestApp,
    path: &str,
    value: &Value,
    mut headers: Vec<(String, String)>,
) -> HttpResponse {
    headers.push(("Content-Type".into(), "application/json".into()));
    api(app, "PUT", path, headers, Some(value.to_string())).await
}

fn auth(token: &str) -> Vec<(String, String)> {
    vec![("Authorization".into(), format!("Bearer {token}"))]
}

async fn register(app: &TestApp, username: &str, password: &str) -> HttpResponse {
    post_json(
        app,
        "/api/register",
        &json!({ "username": username, "password": password }),
        vec![],
    )
    .await
}

async fn login(app: &TestApp, username: &str, password: &str) -> HttpResponse {
    post_json(
        app,
        "/api/login",
        &json!({ "username": username, "password": password }),
        vec![],
    )
    .await
}

fn token_from(response: &HttpResponse) -> String {
    response.json()["access_token"]
        .as_str()
        .expect("access_token")
        .to_string()
}

#[tokio::test]
async fn health_errors_and_validation_match_flask() {
    let app = start_app(|_| {}).await;

    let health = api(&app, "GET", "/api/health", vec![], None).await;
    assert_eq!(health.status, 200);
    assert_eq!(health.header("content-type"), Some("application/json"));
    let body = health.json();
    assert_eq!(body["status"], "ok");
    assert_eq!(body["database"], "connected");
    assert_eq!(body["message"], "API Flask funcionando correctamente");
    assert!(health.body.ends_with('\n'));

    let not_found = api(&app, "GET", "/api/no-existe", vec![], None).await;
    assert_eq!(not_found.status, 404);
    assert_eq!(not_found.body, "{\"error\":\"Ruta no encontrada\"}\n");

    let method = api(&app, "PUT", "/api/register", vec![], None).await;
    assert_eq!(method.status, 405);
    assert_eq!(method.body, "{\"error\":\"M\\u00e9todo no permitido\"}\n");

    let missing = api(&app, "GET", "/api/protected", vec![], None).await;
    assert_eq!(missing.status, 401);
    assert_eq!(
        missing.body,
        "{\"error\":\"Token de autorizaci\\u00f3n requerido\",\
         \"message\":\"Debes proporcionar un token de autenticaci\\u00f3n v\\u00e1lido\"}\n"
    );

    let invalid = api(&app, "GET", "/api/protected", auth("no-es-un-jwt"), None).await;
    assert_eq!(invalid.status, 401);
    assert_eq!(invalid.json()["error"], "Token inválido");

    let malformed = api(
        &app,
        "POST",
        "/api/register",
        vec![("Content-Type".into(), "application/json".into())],
        Some("{".into()),
    )
    .await;
    assert_eq!(malformed.status, 400);
    assert_eq!(malformed.json()["error"], "JSON inválido");

    let empty = post_json(&app, "/api/register", &json!({}), vec![]).await;
    assert_eq!(empty.status, 400);
    assert_eq!(empty.json()["error"], "No se proporcionaron datos");

    let short_username = register(&app, "ab", "password123").await;
    assert_eq!(short_username.status, 400);
    assert_eq!(
        short_username.json()["error"],
        "El username debe tener al menos 3 caracteres"
    );

    let short_password = register(&app, "abc@example.com", "12345").await;
    assert_eq!(short_password.status, 400);
    assert_eq!(
        short_password.json()["error"],
        "La contraseña debe tener al menos 6 caracteres"
    );
}

#[tokio::test]
async fn register_login_profile_and_expired_token() {
    let app = start_app(|_| {}).await;

    let registered = register(&app, "uñ@example.com", "contraseña123").await;
    assert_eq!(registered.status, 201, "{}", registered.body);
    assert_eq!(registered.header("content-type"), Some("application/json"));
    assert!(registered.body.ends_with('\n'));
    assert!(registered.body.starts_with("{\"access_token\":\""));
    assert!(registered.body.contains("u\\u00f1@example.com"));
    assert!(!registered.body.contains('ñ'));

    let body = registered.json();
    assert_eq!(body["message"], "Usuario registrado exitosamente");
    assert_eq!(body["user"]["id"], 1);
    assert_eq!(body["user"]["username"], "uñ@example.com");
    assert!(body["user"]["created_at"].as_str().unwrap().contains('T'));

    let duplicated = register(&app, "uñ@example.com", "contraseña123").await;
    assert_eq!(duplicated.status, 409);
    assert_eq!(duplicated.json()["error"], "El username ya existe");

    let logged = login(&app, "uñ@example.com", "contraseña123").await;
    assert_eq!(logged.status, 200);
    let logged_body = logged.json();
    assert_eq!(logged_body["message"], "Login exitoso");
    let token = token_from(&logged);

    let protected = api(&app, "GET", "/api/protected", auth(&token), None).await;
    assert_eq!(protected.status, 200);
    assert_eq!(protected.json()["message"], "Acceso autorizado");
    assert_eq!(protected.json()["user"]["username"], "uñ@example.com");

    let profile = api(&app, "GET", "/api/user/profile", auth(&token), None).await;
    assert_eq!(profile.status, 200);
    assert_eq!(profile.json()["user"]["username"], "uñ@example.com");

    let wrong = login(&app, "uñ@example.com", "incorrecta").await;
    assert_eq!(wrong.status, 401);
    assert_eq!(wrong.json()["error"], "Username o password inválidos");

    let now = chrono::Utc::now().timestamp();
    let claims = Claims {
        sub: "uñ@example.com".into(),
        iat: now - 7200,
        nbf: now - 7200,
        jti: "test".into(),
        exp: now - 3600,
        fresh: false,
        csrf: "csrf".into(),
        typ: "access".into(),
    };
    let expired = encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(b"test-jwt-secret"),
    )
    .expect("expired token");

    let expired_response = api(&app, "GET", "/api/protected", auth(&expired), None).await;
    assert_eq!(expired_response.status, 401);
    assert_eq!(expired_response.json()["error"], "El token ha expirado");
}

#[tokio::test]
async fn tasks_crud_filters_and_authorization() {
    let app = start_app(|_| {}).await;

    let u1 = token_from(&register(&app, "u1@example.com", "password123").await);
    let u2 = token_from(&register(&app, "u2@example.com", "password123").await);

    let created = post_json(
        &app,
        "/api/tasks",
        &json!({
            "user": "u1@example.com",
            "title": "Título ñ",
            "description": "desc",
        }),
        auth(&u1),
    )
    .await;
    assert_eq!(created.status, 201, "{}", created.body);
    assert!(created.body.contains("T\\u00edtulo \\u00f1"));
    let task = created.json();
    assert_eq!(task["description"], "desc");
    let task_id = task["id"].as_i64().unwrap();

    let forbidden_create = post_json(
        &app,
        "/api/tasks",
        &json!({ "user": "u1@example.com", "title": "x" }),
        auth(&u2),
    )
    .await;
    assert_eq!(forbidden_create.status, 403);

    let all = api(&app, "GET", "/api/tasks", auth(&u1), None).await;
    assert_eq!(all.status, 200);
    assert_eq!(all.json().as_array().unwrap().len(), 1);

    let by_user = api(
        &app,
        "GET",
        "/api/tasks/user/u1@example.com",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(by_user.status, 200);
    assert_eq!(by_user.json()[0]["id"], task_id);

    let forbidden_list = api(
        &app,
        "GET",
        "/api/tasks/user/u1@example.com",
        auth(&u2),
        None,
    )
    .await;
    assert_eq!(forbidden_list.status, 403);

    let by_id = api(
        &app,
        "GET",
        &format!("/api/tasks/{task_id}"),
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(by_id.status, 200);
    assert_eq!(by_id.json()["title"], "Título ñ");

    let missing = api(&app, "GET", "/api/tasks/999", auth(&u1), None).await;
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json()["error"], "Tarea no encontrada");

    let bad_id = api(&app, "GET", "/api/tasks/abc", auth(&u1), None).await;
    assert_eq!(bad_id.status, 404);
    assert_eq!(bad_id.json()["error"], "Ruta no encontrada");

    // Solo cambia el título: la descripción se conserva.
    let updated = put_json(
        &app,
        &format!("/api/tasks/{task_id}"),
        &json!({ "title": "nuevo" }),
        auth(&u1),
    )
    .await;
    assert_eq!(updated.status, 200);
    assert_eq!(updated.json()["title"], "nuevo");
    assert_eq!(updated.json()["description"], "desc");

    let cleared = put_json(
        &app,
        &format!("/api/tasks/{task_id}"),
        &json!({ "description": null }),
        auth(&u1),
    )
    .await;
    assert_eq!(cleared.status, 200);
    assert!(cleared.json()["description"].is_null());

    let match_task = post_json(
        &app,
        "/api/tasks",
        &json!({
            "user": "u2@example.com",
            "title": "nuevo",
            "description": "",
        }),
        auth(&u2),
    )
    .await;
    assert_eq!(match_task.status, 201);

    let countsames = api(
        &app,
        "GET",
        "/api/tasks/countsames/u1@example.com",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(countsames.status, 200);
    let countsames_body = countsames.json();
    assert_eq!(countsames_body["results"][0]["Number of titles"], 1);
    assert_eq!(countsames_body["results"][0]["title"], "nuevo");

    let countsame = api(
        &app,
        "GET",
        "/api/tasks/countsame/u1@example.com",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(countsame.status, 200);
    assert_eq!(
        countsame.json()["results"][0]["emails"][0],
        "u2@example.com"
    );

    let forbidden_delete = api(
        &app,
        "DELETE",
        &format!("/api/tasks/{task_id}"),
        auth(&u2),
        None,
    )
    .await;
    assert_eq!(forbidden_delete.status, 403);

    let deleted = api(
        &app,
        "DELETE",
        &format!("/api/tasks/{task_id}"),
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(deleted.status, 200);
    assert_eq!(deleted.json()["id"], task_id);

    let gone = api(
        &app,
        "GET",
        &format!("/api/tasks/{task_id}"),
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(gone.status, 404);

    let deleted_empty = api(
        &app,
        "DELETE",
        "/api/tasks/user/u1@example.com/deleteall",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(deleted_empty.status, 200);
    assert_eq!(
        deleted_empty.json(),
        json!({ "message": "No hay tareas para eliminar", "tasks": [] })
    );

    let recreated = post_json(
        &app,
        "/api/tasks",
        &json!({ "user": "u1@example.com", "title": "otra" }),
        auth(&u1),
    )
    .await;
    assert_eq!(recreated.status, 201);

    let deleted_all = api(
        &app,
        "DELETE",
        "/api/tasks/user/u1@example.com/deleteall",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(deleted_all.status, 200);
    assert_eq!(deleted_all.json().as_array().unwrap().len(), 1);

    let deleted_again = api(
        &app,
        "DELETE",
        "/api/tasks/user/u1@example.com/deleteall",
        auth(&u1),
        None,
    )
    .await;
    assert_eq!(deleted_again.status, 200);
    assert_eq!(
        deleted_again.json(),
        json!({ "message": "No hay tareas para eliminar", "tasks": [] })
    );

    let stats = api(&app, "GET", "/api/stats", auth(&u1), None).await;
    assert_eq!(stats.status, 200);
    assert_eq!(stats.json()["total_users"], 2);
}

#[tokio::test]
async fn cors_and_rate_limiting() {
    let app = start_app(|config| {
        config.rate_limit_enabled = true;
    })
    .await;

    let allowed = api(
        &app,
        "GET",
        "/api/health",
        vec![("Origin".into(), "http://localhost:3000".into())],
        None,
    )
    .await;
    assert_eq!(
        allowed.header("access-control-allow-origin"),
        Some("http://localhost:3000")
    );
    assert_eq!(
        allowed.header("access-control-allow-credentials"),
        Some("true")
    );

    let foreign = api(
        &app,
        "GET",
        "/api/health",
        vec![("Origin".into(), "http://evil.test".into())],
        None,
    )
    .await;
    assert_eq!(foreign.header("access-control-allow-origin"), None);

    let preflight = api(
        &app,
        "OPTIONS",
        "/api/tasks",
        vec![
            ("Origin".into(), "http://localhost:3000".into()),
            ("Access-Control-Request-Method".into(), "POST".into()),
            (
                "Access-Control-Request-Headers".into(),
                "authorization,content-type".into(),
            ),
        ],
        None,
    )
    .await;
    assert_eq!(preflight.status, 200);
    assert_eq!(
        preflight.header("access-control-allow-origin"),
        Some("http://localhost:3000")
    );
    let methods = preflight
        .header("access-control-allow-methods")
        .expect("allow methods");
    assert!(methods.contains("DELETE"));
    assert!(methods.contains("PUT"));
    let allowed_headers = preflight
        .header("access-control-allow-headers")
        .expect("allow headers");
    assert!(allowed_headers.contains("authorization"));

    // El endpoint de exchange permite 10 peticiones por minuto.
    for index in 0..10 {
        let response = post_json(
            &app,
            "/api/auth/google/exchange",
            &json!({ "code": format!("invalido-{index}") }),
            vec![],
        )
        .await;
        assert_eq!(response.status, 401, "{}", response.body);
    }

    let limited = post_json(
        &app,
        "/api/auth/google/exchange",
        &json!({ "code": "invalido-final" }),
        vec![],
    )
    .await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.json()["error"], "Demasiadas peticiones");
}

#[tokio::test]
async fn global_limits_are_per_endpoint_and_skip_404() {
    let app = start_app(|config| {
        config.rate_limit_enabled = true;
    })
    .await;

    for index in 0..50 {
        let response = api(&app, "GET", "/api/health", vec![], None).await;
        assert_eq!(response.status, 200, "petición {index}: {}", response.body);
    }

    let limited = api(&app, "GET", "/api/health", vec![], None).await;
    assert_eq!(limited.status, 429);
    assert_eq!(limited.json()["error"], "Demasiadas peticiones");

    // Flask-Limiter aplica los límites por defecto a cada endpoint por separado.
    let other_endpoint = api(&app, "GET", "/api/protected", vec![], None).await;
    assert_eq!(other_endpoint.status, 401);

    // Las rutas inexistentes no consumen el límite global.
    let not_found = api(&app, "GET", "/api/no-existe", vec![], None).await;
    assert_eq!(not_found.status, 404);
}

#[tokio::test]
async fn google_oauth_success_and_invalid_state() {
    let mock = start_mock_google().await;
    let discovery_url = format!("{}/.well-known/openid-configuration", mock.base_url);

    let app = start_app(|config| {
        config.google_client_id = Some("test-client".into());
        config.google_client_secret = Some("test-secret".into());
        config.google_discovery_url = discovery_url.clone();
        config.frontend_url = "http://localhost:3000".into();
    })
    .await;

    let login_response = api(&app, "GET", "/api/login/google", vec![], None).await;
    assert_eq!(login_response.status, 302, "{}", login_response.body);
    let location = login_response
        .header("location")
        .expect("location")
        .to_string();
    let authorize_url = Url::parse(&location).expect("authorize url");
    assert!(location.starts_with(&format!("{}/authorize", mock.base_url)));

    let state = authorize_url
        .query_pairs()
        .find(|(key, _)| key == "state")
        .map(|(_, value)| value.to_string())
        .expect("state");
    let redirect_uri = authorize_url
        .query_pairs()
        .find(|(key, _)| key == "redirect_uri")
        .map(|(_, value)| value.to_string())
        .expect("redirect_uri");
    assert!(redirect_uri.ends_with("/authorize/google"));

    let cookie = login_response
        .header("set-cookie")
        .expect("set-cookie")
        .split(';')
        .next()
        .unwrap()
        .to_string();

    // Sin cookie de sesión no hay state válido; no consume la sesión real.
    let invalid_state = request(
        "GET",
        format!("{redirect_uri}?code=x&state=incorrecto"),
        vec![],
        None,
    )
    .await;
    assert_eq!(invalid_state.status, 302);
    assert_eq!(
        invalid_state.header("location"),
        Some("http://localhost:3000/auth/google/callback?error=invalid_state")
    );

    let callback = request(
        "GET",
        format!("{redirect_uri}?code=mock-code&state={state}"),
        vec![("Cookie".into(), cookie)],
        None,
    )
    .await;
    assert_eq!(callback.status, 302, "{}", callback.body);
    let callback_location = callback
        .header("location")
        .expect("callback location")
        .to_string();
    let callback_url = Url::parse(&callback_location).expect("callback url");
    assert!(callback_location.starts_with("http://localhost:3000/auth/google/callback?"));
    assert!(
        callback_url.query_pairs().any(|(key, _)| key == "code"),
        "callback sin code: {callback_location}"
    );

    let code = callback_url
        .query_pairs()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.to_string())
        .expect("auth code");

    let exchanged = post_json(
        &app,
        "/api/auth/google/exchange",
        &json!({ "code": code }),
        vec![],
    )
    .await;
    assert_eq!(exchanged.status, 200, "{}", exchanged.body);
    let exchanged_body = exchanged.json();
    assert_eq!(
        exchanged_body["message"],
        "Autenticación con Google exitosa"
    );
    assert_eq!(exchanged_body["user"]["username"], "oauth@example.com");
    let token = exchanged_body["access_token"]
        .as_str()
        .expect("access token")
        .to_string();

    let protected = api(&app, "GET", "/api/protected", auth(&token), None).await;
    assert_eq!(protected.status, 200);
    assert_eq!(protected.json()["user"]["username"], "oauth@example.com");

    let reused = post_json(
        &app,
        "/api/auth/google/exchange",
        &json!({ "code": code }),
        vec![],
    )
    .await;
    assert_eq!(reused.status, 401);
    assert_eq!(reused.json()["error"], "Código inválido o expirado");

    let missing = post_json(&app, "/api/auth/google/exchange", &json!({}), vec![]).await;
    assert_eq!(missing.status, 400);
    assert_eq!(missing.json()["error"], "Código requerido");

    let empty = post_json(
        &app,
        "/api/auth/google/exchange",
        &json!({ "code": "   " }),
        vec![],
    )
    .await;
    assert_eq!(empty.status, 400);
    assert_eq!(empty.json()["error"], "Código vacío");
}
