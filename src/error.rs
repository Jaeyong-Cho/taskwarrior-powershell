use std::fmt;
use std::io;

/// Why a command did nothing. It exits with 2.
pub enum Error {
    Message(String),
    /// Whoever read the output has stopped reading.
    ClosedPipe,
}

pub type Result<T> = std::result::Result<T, Error>;

/// An `Err` that carries a message.
pub fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Error::Message(message.into()))
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Message(message) => f.write_str(message),
            Error::ClosedPipe => f.write_str("the output was closed"),
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::BrokenPipe => Error::ClosedPipe,
            _ => Error::Message(error.to_string()),
        }
    }
}

impl From<taskchampion::Error> for Error {
    fn from(error: taskchampion::Error) -> Self {
        Error::Message(error.to_string())
    }
}
