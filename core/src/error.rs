//! Çekirdeğin hatası: kullanıcıya gösterilecek kısa bir açıklama.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error(format!("Bağlantı hatası: {e}"))
    }
}

impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error(format!("Şifreli kanal: {e}"))
    }
}
