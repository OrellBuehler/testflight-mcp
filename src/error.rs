use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(String);

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(message: impl fmt::Display) -> Self {
        Error(format!("Error: {message}"))
    }

    pub fn named(name: &str, message: impl fmt::Display) -> Self {
        Error(format!("{name}: {message}"))
    }

    pub fn plain(message: impl Into<String>) -> Self {
        Error(message.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::named("SyntaxError", e)
    }
}
