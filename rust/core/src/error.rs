//! Erreurs. Comme dans la version Python, l'utilisateur ne reçoit qu'un code et des paramètres :
//! l'interface en fait une phrase (clés « err.* » des fichiers de langue).

use serde_json::{json, Value};
use std::fmt;

#[derive(Debug, Clone)]
pub struct UserError {
    pub code: String,
    pub params: Value,
}

#[derive(Debug)]
pub enum Error {
    /// À montrer à l'utilisateur
    User(UserError),
    Io(std::io::Error),
    /// Fichier illisible ou incohérent
    Data(String),
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn user(code: &str) -> Error {
        Error::with(code, json!({}))
    }

    pub fn with(code: &str, params: Value) -> Error {
        Error::User(UserError { code: code.into(), params })
    }

    pub fn data(text: impl Into<String>) -> Error {
        Error::Data(text.into())
    }

    /// Forme envoyée à l'interface : `{code, params}`.
    pub fn as_value(&self) -> Value {
        match self {
            Error::User(e) => json!({"code": e.code, "params": e.params}),
            Error::Cancelled => json!({"code": "cancelled", "params": {}}),
            other => json!({"code": "unexpected", "params": {"detail": other.to_string()}}),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Error::User(e) => write!(f, "{} {}", e.code, e.params),
            Error::Io(e) => e.fmt(f),
            Error::Data(text) => f.write_str(text),
            Error::Cancelled => f.write_str("annulé"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Error {
        Error::Data(e.to_string())
    }
}
