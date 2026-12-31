//! There is no Keychain off macOS: nothing is ever saved, and saving says so.

const NOT_AVAILABLE: i32 = -25291;
const ITEM_NOT_FOUND: i32 = -25300;

#[derive(Debug)]
pub(crate) struct Error(i32);

impl Error {
    pub(crate) fn from_code(code: i32) -> Self {
        Self(code)
    }

    pub(crate) fn code(&self) -> i32 {
        self.0
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "there is no Keychain on this system (code {})", self.0)
    }
}

impl std::error::Error for Error {}

pub(crate) fn get_generic_password(_service: &str, _account: &str) -> Result<Vec<u8>, Error> {
    Err(Error(ITEM_NOT_FOUND))
}

pub(crate) fn set_generic_password(_service: &str, _account: &str, _password: &[u8]) -> Result<(), Error> {
    Err(Error(NOT_AVAILABLE))
}

pub(crate) fn delete_generic_password(_service: &str, _account: &str) -> Result<(), Error> {
    Err(Error(ITEM_NOT_FOUND))
}

pub(crate) fn has_generic_password(_service: &str, _account: &str) -> bool {
    false
}
