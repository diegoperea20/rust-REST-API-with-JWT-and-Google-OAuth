use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::Value;

/// Serializa un `serde_json::Value` igual que Flask por defecto:
/// claves ordenadas, separadores compactos y no-ASCII escapado como `\uXXXX`.
pub fn to_python_json(value: &Value) -> String {
    let raw = match serde_json::to_string(value) {
        Ok(raw) => raw,
        Err(err) => {
            tracing::error!(error = %err, "no se pudo serializar JSON");
            "null".to_string()
        }
    };
    escape_non_ascii(&raw)
}

/// Convierte los caracteres no ASCII a escapes `\uXXXX` (pares surrogados incluidos).
fn escape_non_ascii(input: &str) -> String {
    if input.is_ascii() {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len() + 16);
    for ch in input.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

pub fn json_response(status: StatusCode, value: &Value) -> Response {
    // Flask termina todas las respuestas JSON con un salto de línea.
    let body = format!("{}\n", to_python_json(value));
    (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sorts_keys_and_escapes_non_ascii_like_flask() {
        let value = json!({
            "b": 1,
            "a": "contraseña",
            "emoji": "😀"
        });
        assert_eq!(
            to_python_json(&value),
            r#"{"a":"contrase\u00f1a","b":1,"emoji":"\ud83d\ude00"}"#
        );
    }

    #[test]
    fn keeps_ascii_and_control_escapes() {
        let value = json!({ "a": "line\nbreak", "b": true, "c": null });
        assert_eq!(
            to_python_json(&value),
            r#"{"a":"line\nbreak","b":true,"c":null}"#
        );
    }
}
