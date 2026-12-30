// implements: direct-connection
//! Which iroh connections the endpoint keeps. A connection waits for its hello in a small pool
//! where the newest arrival closes the oldest; once a device approved here proves itself, it moves
//! to the main pool, where each device holds a few connections and its newest closes its oldest.
use crate::iroh_endpoint::close;
use crate::locks::Poisonable as _;
use iroh::endpoint::{Connection, SendStream, VarInt};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Connections that have not proven a device yet.
    pub(crate) greeting: usize,
    /// Connections of approved devices.
    pub(crate) connections: usize,
    pub(crate) per_device: usize,
    /// How long a connection has to prove a device; a revoked one also gets its answer in it.
    pub(crate) hello: Duration,
    /// A network that never confirms an answer arrived.
    #[cfg(test)]
    pub(crate) unconfirmed: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            greeting: 16,
            connections: 64,
            per_device: 4,
            hello: HELLO_TIMEOUT,
            #[cfg(test)]
            unconfirmed: false,
        }
    }
}

impl Limits {
    /// Waits until the device confirms it has all that was sent on `send`.
    pub(crate) async fn delivered(&self, send: &mut SendStream) {
        #[cfg(test)]
        if self.unconfirmed {
            return std::future::pending().await;
        }
        let _ = send.stopped().await;
    }
}

pub(crate) struct Admission {
    pub(crate) limits: Limits,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    next: u64,
    greeting: VecDeque<(u64, Connection)>,
    devices: HashMap<String, VecDeque<(u64, Connection)>>,
    established: usize,
}

/// A connection's place in a pool, given back when dropped.
pub(crate) struct Slot {
    admission: Arc<Admission>,
    id: u64,
    device: Option<String>,
}

impl Admission {
    pub(crate) fn new(limits: Limits) -> Arc<Self> {
        Arc::new(Self { limits, held: Mutex::default() })
    }

    pub(crate) fn greet(self: &Arc<Self>, connection: &Connection) -> Slot {
        let mut held = self.held.lock_or_recover("the iroh connections");
        let id = held.take_id();
        while held.greeting.len() >= self.limits.greeting.max(1) {
            let Some((_, oldest)) = held.greeting.pop_front() else { break };
            busy(&oldest);
        }
        held.greeting.push_back((id, connection.clone()));
        Slot { admission: self.clone(), id, device: None }
    }

    /// Moves a proven connection of `device_id` to the main pool; `None` when it is full.
    pub(crate) fn establish(self: &Arc<Self>, greeting: Slot, device_id: &str, connection: &Connection) -> Option<Slot> {
        drop(greeting);
        let mut held = self.held.lock_or_recover("the iroh connections");
        let id = held.take_id();
        let mine = held.devices.get(device_id).map_or(0, VecDeque::len);
        if mine >= self.limits.per_device.max(1) {
            let oldest = held.devices.get_mut(device_id).and_then(VecDeque::pop_front);
            if let Some((_, oldest)) = oldest {
                held.established -= 1;
                busy(&oldest);
            }
        } else if held.established >= self.limits.connections {
            return None;
        }
        held.devices.entry(device_id.to_owned()).or_default().push_back((id, connection.clone()));
        held.established += 1;
        Some(Slot { admission: self.clone(), id, device: Some(device_id.to_owned()) })
    }
}

impl Held {
    fn take_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut held = self.admission.held.lock_or_recover("the iroh connections");
        match &self.device {
            None => held.greeting.retain(|(id, _)| *id != self.id),
            Some(device) => {
                let Some(connections) = held.devices.get_mut(device) else { return };
                let before = connections.len();
                connections.retain(|(id, _)| *id != self.id);
                let removed = before - connections.len();
                if connections.is_empty() {
                    held.devices.remove(device);
                }
                held.established -= removed;
            }
        }
    }
}

fn busy(connection: &Connection) {
    connection.close(VarInt::from_u32(close::BUSY), b"busy");
}
