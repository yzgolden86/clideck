use std::{error::Error, fmt, io};

#[derive(Debug)]
pub enum CoreError {
    Database(rusqlite::Error),
    Io(io::Error),
    Json(serde_json::Error),
    TomlDecode(toml::de::Error),
    TomlEncode(toml::ser::Error),
    InvalidInput(String),
    NotFound { entity: &'static str, id: String },
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl fmt::Display for CoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(error) => write!(formatter, "database error: {error}"),
            Self::Io(error) => write!(formatter, "file error: {error}"),
            Self::Json(error) => write!(formatter, "JSON error: {error}"),
            Self::TomlDecode(error) => write!(formatter, "settings parse error: {error}"),
            Self::TomlEncode(error) => write!(formatter, "settings serialization error: {error}"),
            Self::InvalidInput(message) => formatter.write_str(message),
            Self::NotFound { entity, id } => write!(formatter, "{entity} not found: {id}"),
        }
    }
}

impl Error for CoreError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Database(error) => Some(error),
            Self::Io(error) => Some(error),
            Self::Json(error) => Some(error),
            Self::TomlDecode(error) => Some(error),
            Self::TomlEncode(error) => Some(error),
            Self::InvalidInput(_) | Self::NotFound { .. } => None,
        }
    }
}

macro_rules! from_error {
    ($error_type:ty, $variant:ident) => {
        impl From<$error_type> for CoreError {
            fn from(error: $error_type) -> Self {
                Self::$variant(error)
            }
        }
    };
}

from_error!(rusqlite::Error, Database);
from_error!(io::Error, Io);
from_error!(serde_json::Error, Json);
from_error!(toml::de::Error, TomlDecode);
from_error!(toml::ser::Error, TomlEncode);
