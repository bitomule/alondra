use super::Found;
use std::time::Duration;

pub struct Advertisement;

impl Advertisement {
    pub fn status(&self) -> Option<i32> {
        None
    }
}

pub fn advertise(_name: &str, _regtype: &str, _port: u16, _txt: &[u8]) -> std::io::Result<Advertisement> {
    Err(std::io::ErrorKind::Unsupported.into())
}

pub fn browse(_regtype: &str, _window: Duration) -> std::io::Result<Vec<Found>> {
    Ok(Vec::new())
}
