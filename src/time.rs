use chrono::{DateTime, NaiveDateTime, Utc};

/// Formato que usa SQLAlchemy para `DateTime` en SQLite.
const DB_FORMAT: &str = "%Y-%m-%d %H:%M:%S%.6f";

/// Instante actual listo para guardar en SQLite.
pub fn now_db() -> String {
    Utc::now().naive_utc().format(DB_FORMAT).to_string()
}

/// Instante actual en el formato `datetime.utcnow().isoformat()` de Python.
pub fn utc_now_iso() -> String {
    format_python_iso(Utc::now().naive_utc())
}

pub fn now_epoch() -> i64 {
    Utc::now().timestamp()
}

/// Convierte una fecha de SQLite (o ISO) al formato de Python, sin zona horaria.
pub fn python_isoformat(raw: Option<&str>) -> Option<String> {
    let raw = raw?;
    match parse_db_timestamp(raw) {
        Some(dt) => Some(format_python_iso(dt)),
        // Si el dato viene de otra versión/formatos, se devuelve tal cual en vez de perderlo.
        None => Some(raw.to_string()),
    }
}

pub fn parse_db_timestamp(raw: &str) -> Option<NaiveDateTime> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }

    for format in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(parsed) = NaiveDateTime::parse_from_str(raw, format) {
            return Some(parsed);
        }
    }

    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|date| date.naive_utc())
}

/// Equivalente a `datetime.isoformat()`: omite los microsegundos si son cero.
pub fn format_python_iso(dt: NaiveDateTime) -> String {
    if dt.and_utc().timestamp_subsec_micros() == 0 {
        dt.format("%Y-%m-%dT%H:%M:%S").to_string()
    } else {
        dt.format("%Y-%m-%dT%H:%M:%S%.6f").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sqlalchemy_text_and_formats_like_python() {
        let parsed = parse_db_timestamp("2026-12-07 12:34:56.123456").unwrap();
        assert_eq!(format_python_iso(parsed), "2026-12-07T12:34:56.123456");
    }

    #[test]
    fn omits_zero_microseconds() {
        let parsed = parse_db_timestamp("2026-12-07 12:34:56.000000").unwrap();
        assert_eq!(format_python_iso(parsed), "2026-12-07T12:34:56");
    }

    #[test]
    fn accepts_iso_with_offset() {
        let parsed = parse_db_timestamp("2026-12-07T12:34:56+00:00").unwrap();
        assert_eq!(format_python_iso(parsed), "2026-12-07T12:34:56");
    }
}
