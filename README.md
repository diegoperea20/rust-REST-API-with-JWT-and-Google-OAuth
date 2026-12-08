# Rust REST API with JWT and Google OAuth

Rust port of the Flask backend
[`flask-rest-api-with-jwt-google-oauth-tasks`](../flask-rest-api-with-jwt-google-oauth-tasks),
designed to work as a drop-in replacement. It implements the same routes, JSON contracts,
status codes, SQLite schema, and environment variables, using
**Axum + Tokio + SQLx**.

Rust authentication API, including JWT authentication and Google OAuth aplications tasks.

same project in others backends:

[Flask](https://github.com/diegoperea20/flask-rest-api-with-jwt-google-oauth-tasks)

[Fastapi](https://github.com/diegoperea20/fastapi-google-auth-backend-tasks)

[Django](https://github.com/diegoperea20/django-google-authentication-api-tasks)

[Java spring](https://github.com/diegoperea20/Backend-API-Spring-Boot-Java-Tasks)

Frontend

[Nextjs](https://github.com/diegoperea20/nextjs-frontend-jwt-api-backend-integration-tasks)


- JWT authentication with `username`/`password`.
- Login with Google OAuth 2.0 / OpenID Connect.
- Task CRUD with per-user authorization (includes the inherited particularities
  documented below).
- `countsames` and `countsame` filters.
- Rate limiting per IP, global per endpoint, and per route.
- CORS with credentials, health, and stats.
- Compatible with `app.db` databases created by the original Flask.
- Compatible with Werkzeug password hashes (`scrypt` and `pbkdf2`).


## Requirements

- Rust rustc 1.100.1 or higher (edition 2021; tested with rustc 1.100.1).
- A SQLite database (it is created automatically).
- Google OAuth credentials for Google login (optional for testing JWT and tasks).
- Docker is optional.

## Quick start

```bash
cp .env.example .env
cargo run
```

The server listens on `http://localhost:5000`. Quick check:

```bash
curl -s http://localhost:5000/api/health
```

```json
{"database":"connected","message":"API Flask funcionando correctamente","status":"ok","timestamp":"2026-12-08T10:00:00.000000"}
```

## Configuration

Copy `.env.example` to `.env` and adjust the values. If `.env` does not exist, the default
values shown in the table are used. The `.env` file is excluded from Git.

```bash
cp .env.example .env
```


```env
SECRET_KEY=your-secret-key-here-change-in-production
JWT_SECRET_KEY=your-jwt-secret-here-change-in-production
DATABASE_URL=sqlite:///app.db
GOOGLE_CLIENT_ID=your-google-client-id
GOOGLE_CLIENT_SECRET=your-google-client-secret
CORS_ORIGINS=http://localhost:3000
```

In Google Cloud Console, the authorized redirect URI must be:

```text
http://localhost:5000/authorize/google
```

In production use HTTPS and configure `PUBLIC_BASE_URL` so that the `redirect_uri` matches
exactly the one registered in Google.

## Running

```bash
cargo run
```

The server creates the `user` and `task` tables if they do not exist and keeps the SQLAlchemy
schema of the Flask project. It also shows a configuration summary on startup and shuts down
cleanly with `Ctrl+C`.

For an optimized build:

```bash
cargo build --release
./target/release/rust-rest-google-oauth
```

If an `app.db` from the original Flask exists, point `DATABASE_URL` to that file and the
existing users and tasks will keep working:

```bash
DATABASE_URL=sqlite:///path/to/app.db cargo run
```

### Docker

```bash
docker build -t rust-rest-google-oauth .
docker run --rm -p 5000:5000 --env-file .env \
  -v "$PWD/data:/data" \
  -e DATABASE_URL=sqlite:////data/app.db \
  rust-rest-google-oauth
```

In PowerShell, replace `$PWD` with `${PWD}`. The volume keeps the database outside the
container.

## Endpoints

| Method | Route | Auth | Limit |
|---|---|---|---|
| `POST` | `/api/register` | — | 5/min |
| `POST` | `/api/login` | — | 10/min |
| `GET` | `/api/protected` | JWT | global |
| `GET` | `/api/user/profile` | JWT | global |
| `GET` | `/api/login/google` | — | global |
| `GET` | `/authorize/google` | — | global |
| `POST` | `/api/auth/google/exchange` | — | 10/min |
| `POST` | `/api/tasks` | JWT | 20/min |
| `GET` | `/api/tasks` | JWT | global |
| `GET` | `/api/tasks/user/{user}` | JWT | global |
| `GET` | `/api/tasks/{id}` | JWT | global |
| `PUT` | `/api/tasks/{id}` | JWT | 20/min |
| `DELETE` | `/api/tasks/{id}` | JWT | 20/min |
| `DELETE` | `/api/tasks/user/{user}/deleteall` | JWT | 5/min |
| `GET` | `/api/tasks/countsames/{user}` | JWT | global |
| `GET` | `/api/tasks/countsame/{user}` | JWT | global |
| `GET` | `/api/health` | — | global |
| `GET` | `/api/stats` | JWT | global |

The global limits are `200/day` and `50/hour` per IP **and per endpoint**, just like
Flask-Limiter. Non-existent routes (`404`) do not consume those limits.

### Registration

```bash
curl -s -X POST http://localhost:5000/api/register \
  -H "Content-Type: application/json" \
  -d '{"username":"usuario@ejemplo.com","password":"contraseña123"}'
```

Response `201`:

```json
{
  "message": "Usuario registrado exitosamente",
  "access_token": "eyJ...",
  "user": {
    "id": 1,
    "username": "usuario@ejemplo.com",
    "created_at": "2026-12-08T10:00:00.000000"
  }
}
```

### Login and protected routes

```bash
TOKEN=$(curl -s -X POST http://localhost:5000/api/login \
  -H "Content-Type: application/json" \
  -d '{"username":"usuario@ejemplo.com","password":"contraseña123"}' \
  | jq -r .access_token)

curl -s http://localhost:5000/api/protected \
  -H "Authorization: Bearer $TOKEN"

curl -s http://localhost:5000/api/user/profile \
  -H "Authorization: Bearer $TOKEN"
```

### Tasks

```bash
# Create
curl -s -X POST http://localhost:5000/api/tasks \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"user":"usuario@ejemplo.com","title":"Mi tarea","description":"detalle"}'

# List the tasks of the authenticated user
curl -s http://localhost:5000/api/tasks/user/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Get a task
curl -s http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN"

# Update title and description
curl -s -X PUT http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"title":"Título nuevo","description":"detalle nuevo"}'

# Delete
curl -s -X DELETE http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN"

# Delete all the user's tasks
curl -s -X DELETE http://localhost:5000/api/tasks/user/usuario@ejemplo.com/deleteall \
  -H "Authorization: Bearer $TOKEN"
```

### Filters and statistics

```bash
# Distinct users that have any of my titles
curl -s http://localhost:5000/api/tasks/countsames/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Repeated titles and emails of the other users
curl -s http://localhost:5000/api/tasks/countsame/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Statistics (requires JWT)
curl -s http://localhost:5000/api/stats \
  -H "Authorization: Bearer $TOKEN"
```

### Google OAuth

1. The frontend opens `GET /api/login/google`.
2. The backend stores the `state` in a session cookie and redirects to Google.
3. Google calls `GET /authorize/google?code=...&state=...`.
4. The backend validates the `state`, obtains the email, creates or updates the user, and
   redirects to `FRONTEND_URL/auth/google/callback?code=<temporary code>`.
5. The frontend makes `POST /api/auth/google/exchange` with `{"code":"..."}` and receives the JWT.

```bash
curl -s -X POST http://localhost:5000/api/auth/google/exchange \
  -H "Content-Type: application/json" \
  -d '{"code":"codigo-temporal"}'
```

The `state` expires after 10 minutes. Temporary codes expire after 5 minutes and are
single-use. On failure, the backend redirects to the frontend with
`?error=invalid_state`, `no_token`, `no_email`, or `auth_failed`.

### CORS

- The origins in `CORS_ORIGINS`, separated by commas, are allowed.
- Credentials are sent (`Access-Control-Allow-Credentials: true`).
- The `OPTIONS` preflight responds with the allowed methods and reflects the requested
  headers.
- The frontend uses the JWT in the `Authorization` header; cookies are only used for the
  OAuth flow `state`, not to authenticate the API routes.

## Flask compatibility

- JSON responses are serialized the same way as `jsonify`: sorted keys, compact separators,
  non-ASCII characters escaped (`\u00f1`), and a trailing newline.
- Dates are returned as `datetime.isoformat()` (`YYYY-MM-DDTHH:MM:SS[.ffffff]`).
- JWTs include the same claims (`sub`, `iat`, `nbf`, `jti`, `exp`, `fresh`, `csrf`,
  `type`) and tokens issued by Flask-JWT-Extended are accepted.
- The `scrypt:32768:8:1$...` and `pbkdf2:sha256:...` password hashes from the original Flask
  are verified without migration.
- The SQLite schema is the SQLAlchemy one (`user` and `task`).
- Rate limiting uses the same thresholds as the original.

### Verification against the real Flask

During the migration, the original Flask and this server were run against copies of the
same `app.db`, with the same sequence of 54 requests. **53 responses matched**
(status, `Content-Type`, and body) after normalizing only tokens, dates, and the
`database` field of `health`. The only difference was the already documented one for
`PUT /api/tasks/{id}` without `description`.

### Intentional differences

They are detailed below:

- `GET /api/health` actually checks the database (the original always responded
  `disconnected` due to incompatibility with SQLAlchemy 2.x).
- `PUT /api/tasks/{id}` only changes `description` if the key is present; it accepts `null`.
  The original emptied it when it was missing and returned `500` if it was `null`.
- Malformed JSON returns `400` JSON instead of `500`.
- The delete endpoints return a snapshot of what was deleted without depending on the ORM.
- Rate limiting uses in-memory sliding windows instead of fixed windows; the
  thresholds are the same.
- CORS uses `tower-http`: origins, credentials, and preflight are equivalent, but some
  decorative headers (`Allow`, `Vary`, and the order of methods) may differ from Flask-CORS.

### Inherited behavior

- `GET /api/tasks` returns the tasks of **all** users. Use
  `/api/tasks/user/{user}` for the per-user listing.
- `PUT /api/tasks/{id}` allows changing `user` to another username without validating it.
- `countsames` counts distinct users per title, not the number of tasks.
- `GET /api/tasks/{id}` accepts `?user=...` and returns `404` if the task does not belong to the
  queried user; `PUT` and `DELETE` do distinguish `403` when the task exists but belongs to
  another user.
- Users created with Google have a null `password_hash` and cannot log in with
  `username`/`password`.
- OAuth sessions, temporary codes, and rate limiting live in memory, so they are intended
  for a single instance.

## Tests and quality

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Current status: **22 unit tests + 6 integration tests**, all green. The integration suite
(`tests/api.rs`) starts the real server and covers:

- registration, login, profile, protected route, and expired token;
- task CRUD, permissions between users, bulk deletion, and filters;
- CORS, preflight, `429`, and global per-endpoint limits;
- full Google OAuth flow against a simulated local provider, including the
  code exchange and the rejection of reused codes.

The tests use a temporary database and disable rate limiting except in the tests that
verify it.

## Structure

```text
Cargo.toml          # dependencies and metadata
README.md
.env.example        # documented environment variables
Dockerfile
src/
  main.rs           # startup, configuration, pool, router, and signals
  lib.rs            # router, CORS, global rate limit, and panic handling
  config.rs         # environment variables
  db.rs             # SQLite and SQLAlchemy schema
  models.rs         # UserRow / TaskRow and their JSON
  security.rs       # scrypt, pbkdf2, and JWT
  state.rs          # OAuth sessions, temporary codes, and rate limiter
  oauth.rs          # Google discovery, token, and userinfo
  json.rs           # Flask-compatible JSON
  time.rs           # Python-compatible dates
  error.rs          # JSON errors
  routes/
    auth.rs         # register, login, protected, profile
    google.rs       # login, callback, and exchange
    tasks.rs        # CRUD, deleteall, countsames, and countsame
    system.rs       # health, stats, 404, and 405
tests/
  api.rs            # full HTTP integration
```

## Production

- Change `JWT_SECRET_KEY`; do not use the development value. `SECRET_KEY` is kept for
  Flask compatibility, but OAuth sessions are opaque and do not depend on it.
- Use HTTPS and configure `PUBLIC_BASE_URL` so that the `redirect_uri` matches Google.
- If there are multiple replicas, move OAuth sessions, temporary codes, and rate limiting to a
  shared store (for example Redis). This first release uses memory and is intended
  for a single instance.
- Run behind a reverse proxy (Nginx, Caddy, Traefik), with Docker, or directly the binary
  `target/release/rust-rest-google-oauth`.
- Back up `app.db`; SQLite is a single file.
- Check `RUST_LOG` and the startup logs to confirm the database, CORS, and the OAuth
  status.

## Troubleshooting

| Symptom | Probable cause | Solution |
|---|---|---|
| `redirect_uri_mismatch` in Google | The registered URL does not match exactly. | Register `PUBLIC_BASE_URL/authorize/google` or `http://localhost:5000/authorize/google`. |
| `Token inválido` | `JWT_SECRET_KEY` differs from the one that issued the token. | Use the same key in Flask and Rust, or log in again. |
| `429 Demasiadas peticiones` in development | Rate limiting is active. | Set `RATE_LIMIT_ENABLED=false`. |
| `database is locked` | Another process (for example Flask) is writing to the same `app.db`. | Stop the other process or use another database. |
| The browser blocks the request | Origin not included in `CORS_ORIGINS`. | Add the exact origin, without a trailing slash. |
| OAuth responds `auth_failed` | Incorrect credentials, discovery, or redirect URI. | Check `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_DISCOVERY_URL`, and the logs. |
| Port 5000 is in use | Another server is listening. | Change `PORT` or stop the previous process. |



# Youtube tutorial

[Rust course](https://www.youtube.com/watch?v=83R56Fz4jCw&list=PLU8oAlHdN5BmhyZZQN0IyYUgimevrPL-i)

[Axum web api](https://www.youtube.com/watch?v=3E4Ua0xU8y4&list=PL8aBwUBHv2TjgSyC0kZN7it0-psGrccOs)


----

### 📄 License

This project is licensed under the MIT License - see the [LICENSE](LICENSE) file for details.

---

## 👨‍💻 Author

**Diego Ivan Perea Montealegre**

- GitHub: [@diegoperea20](https://github.com/diegoperea20)

---

Created by [Diego Ivan Perea Montealegre](https://github.com/diegoperea20)
