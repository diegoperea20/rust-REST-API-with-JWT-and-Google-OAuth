# Rust REST API con JWT y Google OAuth

Port en Rust del backend Flask
[`flask-rest-api-with-jwt-google-oauth-tasks`](../flask-rest-api-with-jwt-google-oauth-tasks),
pensado para funcionar como reemplazo directo. Implementa las mismas rutas, contratos JSON,
códigos de estado, esquema SQLite y variables de entorno, usando
**Axum + Tokio + SQLx**.


same project in others backends:

[Flask](https://github.com/diegoperea20/flask-rest-api-with-jwt-google-oauth-tasks)

[Fastapi](https://github.com/diegoperea20/fastapi-google-auth-backend-tasks)

[Django](https://github.com/diegoperea20/django-google-authentication-api-tasks)

[Java spring](https://github.com/diegoperea20/Backend-API-Spring-Boot-Java-Tasks)

Frontend

[Nextjs](https://github.com/diegoperea20/nextjs-frontend-jwt-api-backend-integration-tasks)


- Autenticación JWT con `username`/`password`.
- Login con Google OAuth 2.0 / OpenID Connect.
- CRUD de tareas con autorización por usuario (incluye las particularidades heredadas
  documentadas más abajo).
- Filtros `countsames` y `countsame`.
- Rate limiting por IP, global por endpoint y por ruta.
- CORS con credenciales, health y stats.
- Compatible con bases de datos `app.db` creadas por el Flask original.
- Compatible con hashes de contraseña de Werkzeug (`scrypt` y `pbkdf2`).


## Requisitos

- Rust rustc 1.100.1 o superior (edición 2021; probado con rustc 1.100.1).
- Una base de datos SQLite (se crea sola).
- Credenciales de Google OAuth para el login con Google (opcional para probar JWT y tareas).
- Docker es opcional.

## Inicio rápido

```bash
cp .env.example .env
cargo run
```

El servidor escucha en `http://localhost:5000`. Comprobación rápida:

```bash
curl -s http://localhost:5000/api/health
```

```json
{"database":"connected","message":"API Flask funcionando correctamente","status":"ok","timestamp":"2026-12-08T10:00:00.000000"}
```

## Configuración

Copia `.env.example` a `.env` y ajusta los valores. Si no existe `.env`, se usan los valores
por defecto indicados en la tabla. El archivo `.env` está excluido de Git.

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

En Google Cloud Console, el redirect URI autorizado debe ser:

```text
http://localhost:5000/authorize/google
```

En producción usa HTTPS y configura `PUBLIC_BASE_URL` para que el `redirect_uri` coincida
exactamente con el registrado en Google.

## Ejecutar

```bash
cargo run
```

El servidor crea las tablas `user` y `task` si no existen y mantiene el esquema de SQLAlchemy
del proyecto Flask. También muestra un resumen de configuración al arrancar y se cierra
limpiamente con `Ctrl+C`.

Para una compilación optimizada:

```bash
cargo build --release
./target/release/rust-rest-google-oauth
```

Si existe un `app.db` del Flask original, apunta `DATABASE_URL` a ese archivo y los usuarios
y tareas existentes seguirán funcionando:

```bash
DATABASE_URL=sqlite:///ruta/al/app.db cargo run
```

### Docker

```bash
docker build -t rust-rest-google-oauth .
docker run --rm -p 5000:5000 --env-file .env \
  -v "$PWD/data:/data" \
  -e DATABASE_URL=sqlite:////data/app.db \
  rust-rest-google-oauth
```

En PowerShell, sustituye `$PWD` por `${PWD}`. El volumen mantiene la base de datos fuera del
contenedor.

## Endpoints

| Método | Ruta | Auth | Límite |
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

Los límites globales son `200/día` y `50/hora` por IP **y por endpoint**, igual que
Flask-Limiter. Las rutas inexistentes (`404`) no consumen esos límites.

### Registro

```bash
curl -s -X POST http://localhost:5000/api/register \
  -H "Content-Type: application/json" \
  -d '{"username":"usuario@ejemplo.com","password":"contraseña123"}'
```

Respuesta `201`:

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

### Login y rutas protegidas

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

### Tareas

```bash
# Crear
curl -s -X POST http://localhost:5000/api/tasks \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"user":"usuario@ejemplo.com","title":"Mi tarea","description":"detalle"}'

# Listar las tareas del usuario autenticado
curl -s http://localhost:5000/api/tasks/user/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Obtener una tarea
curl -s http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN"

# Actualizar título y descripción
curl -s -X PUT http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"title":"Título nuevo","description":"detalle nuevo"}'

# Eliminar
curl -s -X DELETE http://localhost:5000/api/tasks/1 \
  -H "Authorization: Bearer $TOKEN"

# Borrar todas las tareas del usuario
curl -s -X DELETE http://localhost:5000/api/tasks/user/usuario@ejemplo.com/deleteall \
  -H "Authorization: Bearer $TOKEN"
```

### Filtros y estadísticas

```bash
# Usuarios distintos que tienen alguno de mis títulos
curl -s http://localhost:5000/api/tasks/countsames/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Títulos repetidos y emails de los otros usuarios
curl -s http://localhost:5000/api/tasks/countsame/usuario@ejemplo.com \
  -H "Authorization: Bearer $TOKEN"

# Estadísticas (requiere JWT)
curl -s http://localhost:5000/api/stats \
  -H "Authorization: Bearer $TOKEN"
```

### Google OAuth

1. El frontend abre `GET /api/login/google`.
2. El backend guarda el `state` en una cookie de sesión y redirige a Google.
3. Google llama a `GET /authorize/google?code=...&state=...`.
4. El backend valida el `state`, obtiene el email, crea o actualiza el usuario y redirige a
   `FRONTEND_URL/auth/google/callback?code=<código temporal>`.
5. El frontend hace `POST /api/auth/google/exchange` con `{"code":"..."}` y recibe el JWT.

```bash
curl -s -X POST http://localhost:5000/api/auth/google/exchange \
  -H "Content-Type: application/json" \
  -d '{"code":"codigo-temporal"}'
```

El `state` expira a los 10 minutos. Los códigos temporales expiran a los 5 minutos y son de
un solo uso. En caso de fallo, el backend redirige al frontend con
`?error=invalid_state`, `no_token`, `no_email` o `auth_failed`.

### CORS

- Se permiten los orígenes de `CORS_ORIGINS`, separados por coma.
- Se envían credenciales (`Access-Control-Allow-Credentials: true`).
- El preflight `OPTIONS` responde con los métodos permitidos y refleja las cabeceras
  solicitadas.
- El frontend usa el JWT en la cabecera `Authorization`; las cookies solo se usan para el
  `state` del flujo OAuth, no para autenticar las rutas de la API.

## Compatibilidad con Flask

- Las respuestas JSON se serializan igual que `jsonify`: claves ordenadas, separadores
  compactos, caracteres no ASCII escapados (`\u00f1`) y salto de línea final.
- Las fechas se devuelven como `datetime.isoformat()` (`YYYY-MM-DDTHH:MM:SS[.ffffff]`).
- Los JWT incluyen los mismos claims (`sub`, `iat`, `nbf`, `jti`, `exp`, `fresh`, `csrf`,
  `type`) y se aceptan tokens emitidos por Flask-JWT-Extended.
- Los hashes de contraseña `scrypt:32768:8:1$...` y `pbkdf2:sha256:...` del Flask original
  se verifican sin migración.
- El esquema SQLite es el de SQLAlchemy (`user` y `task`).
- El rate limiting usa los mismos umbrales que el original.

### Verificación contra el Flask real

Durante la migración se ejecutaron el Flask original y este servidor contra copias de la
misma `app.db`, con la misma secuencia de 54 peticiones. **53 respuestas coincidieron**
(estado, `Content-Type` y cuerpo) después de normalizar solo tokens, fechas y el campo
`database` de `health`. La única diferencia fue la ya documentada de
`PUT /api/tasks/{id}` sin `description`.

### Diferencias conscientes

Están detalladas en Las principales:

- `GET /api/health` comprueba la base de datos de verdad (el original siempre respondía
  `disconnected` por incompatibilidad con SQLAlchemy 2.x).
- `PUT /api/tasks/{id}` solo cambia `description` si la clave está presente; acepta `null`.
  El original la vaciaba cuando faltaba y devolvía `500` si era `null`.
- JSON malformado devuelve `400` JSON en lugar de `500`.
- Los endpoints de borrado devuelven un snapshot de lo borrado sin depender del ORM.
- El rate limiting usa ventanas deslizantes en memoria en lugar de ventanas fijas; los
  umbrales son los mismos.
- CORS usa `tower-http`: orígenes, credenciales y preflight son equivalentes, pero algunas
  cabeceras decorativas (`Allow`, `Vary` y el orden de métodos) pueden diferir de Flask-CORS.

### Comportamiento heredado

- `GET /api/tasks` devuelve las tareas de **todos** los usuarios. Usa
  `/api/tasks/user/{user}` para el listado por usuario.
- `PUT /api/tasks/{id}` permite cambiar `user` a otro username sin validarlo.
- `countsames` cuenta usuarios distintos por título, no la cantidad de tareas.
- `GET /api/tasks/{id}` admite `?user=...` y devuelve `404` si la tarea no pertenece al
  usuario consultado; `PUT` y `DELETE` sí distinguen `403` cuando la tarea existe pero es de
  otro usuario.
- Los usuarios creados con Google tienen `password_hash` nulo y no pueden iniciar sesión con
  `username`/`password`.
- Las sesiones OAuth, los códigos temporales y el rate limiting viven en memoria, así que
  están pensados para una sola instancia.

## Pruebas y calidad

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Estado actual: **22 pruebas unitarias + 6 de integración**, todas en verde. La suite de
integración (`tests/api.rs`) levanta el servidor real y cubre:

- registro, login, perfil, ruta protegida y token expirado;
- CRUD de tareas, permisos entre usuarios, borrado masivo y filtros;
- CORS, preflight, `429` y límites globales por endpoint;
- flujo completo de Google OAuth contra un proveedor local simulado, incluido el
  intercambio del código y el rechazo de códigos reutilizados.

Las pruebas usan una base de datos temporal y desactivan el rate limiting salvo en las
pruebas que lo verifican.

## Estructura

```text
Cargo.toml          # dependencias y metadatos
README.md
.env.example        # variables de entorno documentadas
Dockerfile
src/
  main.rs           # arranque, configuración, pool, router y señales
  lib.rs            # router, CORS, rate limit global y manejo de panics
  config.rs         # variables de entorno
  db.rs             # SQLite y esquema SQLAlchemy
  models.rs         # UserRow / TaskRow y su JSON
  security.rs       # scrypt, pbkdf2 y JWT
  state.rs          # sesiones OAuth, códigos temporales y rate limiter
  oauth.rs          # discovery, token y userinfo de Google
  json.rs           # JSON compatible con Flask
  time.rs           # fechas compatibles con Python
  error.rs          # errores JSON
  routes/
    auth.rs         # register, login, protected, profile
    google.rs       # login, callback y exchange
    tasks.rs        # CRUD, deleteall, countsames y countsame
    system.rs       # health, stats, 404 y 405
tests/
  api.rs            # integración HTTP completa
```

## Producción

- Cambia `JWT_SECRET_KEY`; no uses el valor de desarrollo. `SECRET_KEY` se conserva por
  compatibilidad con Flask, pero las sesiones OAuth son opacas y no dependen de ella.
- Usa HTTPS y configura `PUBLIC_BASE_URL` para que el `redirect_uri` coincida con Google.
- Si hay varias réplicas, mueve sesiones OAuth, códigos temporales y rate limiting a un
  almacén compartido (por ejemplo Redis). Esta primera entrega usa memoria y está pensada
  para una sola instancia.
- Ejecuta con un proxy inverso (Nginx, Caddy, Traefik), con Docker o directamente el binario
  `target/release/rust-rest-google-oauth`.
- Haz copias de seguridad de `app.db`; SQLite es un único archivo.
- Revisa `RUST_LOG` y los logs de arranque para confirmar la base de datos, CORS y el estado
  de OAuth.

## Solución de problemas

| Síntoma | Causa probable | Solución |
|---|---|---|
| `redirect_uri_mismatch` en Google | La URL registrada no coincide exactamente. | Registra `PUBLIC_BASE_URL/authorize/google` o `http://localhost:5000/authorize/google`. |
| `Token inválido` | `JWT_SECRET_KEY` distinto al que emitió el token. | Usa la misma clave en Flask y Rust, o vuelve a iniciar sesión. |
| `429 Demasiadas peticiones` en desarrollo | Rate limiting activo. | Define `RATE_LIMIT_ENABLED=false`. |
| `database is locked` | Otro proceso (por ejemplo Flask) está escribiendo en el mismo `app.db`. | Detén el otro proceso o usa otra base de datos. |
| El navegador bloquea la petición | Origen no incluido en `CORS_ORIGINS`. | Añade el origen exacto, sin barra final. |
| OAuth responde `auth_failed` | Credenciales, discovery o redirect URI incorrectos. | Revisa `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_DISCOVERY_URL` y los logs. |
| El puerto 5000 está ocupado | Otro servidor está escuchando. | Cambia `PORT` o detén el proceso anterior. |



# Youtube tutorial

[Curso rust](https://www.youtube.com/watch?v=83R56Fz4jCw&list=PLU8oAlHdN5BmhyZZQN0IyYUgimevrPL-i)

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