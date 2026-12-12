use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("Wrong password")]
    WrongPassword,
    #[error("Decryption failed — the chest data may be damaged")]
    Crypto,
    #[error("Chest data is damaged: {0}")]
    Corrupt(String),
    #[error("This chest is locked")]
    Locked,
    #[error("This chest is busy, please wait a moment")]
    Busy,
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("Too many attempts. Try again in {0} s.")]
    CoolDown(u64),
}

impl Error {
    pub fn code(&self) -> &'static str {
        match self {
            Error::Io(_) => "io",
            Error::WrongPassword => "wrong_password",
            Error::Crypto => "crypto",
            Error::Corrupt(_) => "corrupt",
            Error::Locked => "locked",
            Error::Busy => "busy",
            Error::Invalid(_) => "invalid",
            Error::NotFound(_) => "not_found",
            Error::CoolDown(_) => "cooldown",
        }
    }
}

impl From<walkdir::Error> for Error {
    fn from(e: walkdir::Error) -> Self {
        Error::Io(std::io::Error::other(e.to_string()))
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Corrupt(e.to_string())
    }
}

impl From<tauri::Error> for Error {
    fn from(e: tauri::Error) -> Self {
        Error::Invalid(e.to_string())
    }
}

impl Serialize for Error {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Error", 3)?;
        st.serialize_field("code", self.code())?;
        st.serialize_field("message", &self.to_string())?;
        st.serialize_field("retry_after", &match self {
            Error::CoolDown(s) => Some(*s),
            _ => None,
        })?;
        st.end()
    }
}

pub type Result<T> = std::result::Result<T, Error>;
