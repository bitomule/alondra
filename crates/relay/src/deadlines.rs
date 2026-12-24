//! Bounds on how long a connection may be held and how many may be open at once, so a client that
//! stalls cannot keep capacity from the others.

use axum::serve::{IncomingStream, Listener};
use std::{
    future::Future,
    io,
    net::SocketAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpListener, TcpStream},
    sync::{OwnedSemaphorePermit, Semaphore},
    time::{Instant, Sleep, sleep},
};

#[derive(Clone, Copy)]
pub(crate) struct ConnectionLimits {
    pub max_open: usize,
    pub idle: Duration,
    pub lifetime: Duration,
}

pub(crate) const PUBLIC_CONNECTIONS: ConnectionLimits = ConnectionLimits {
    max_open: 1024,
    idle: Duration::from_secs(60),
    lifetime: Duration::from_secs(10 * 60),
};

/// Where a connection came from, read by handlers through `ConnectInfo<Peer>`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Peer(pub SocketAddr);

pub(crate) struct BoundedListener {
    inner: TcpListener,
    open: Arc<Semaphore>,
    limits: ConnectionLimits,
}

impl BoundedListener {
    pub(crate) fn new(inner: TcpListener, limits: ConnectionLimits) -> Self {
        Self { inner, open: Arc::new(Semaphore::new(limits.max_open)), limits }
    }
}

impl Listener for BoundedListener {
    type Io = BoundedIo;
    type Addr = Peer;

    async fn accept(&mut self) -> (BoundedIo, Peer) {
        let slot = self.open.clone().acquire_owned().await.expect("the connection semaphore is never closed");
        loop {
            match self.inner.accept().await {
                Ok((stream, addr)) => return (BoundedIo::new(stream, slot, self.limits), Peer(addr)),
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }

    fn local_addr(&self) -> io::Result<Peer> {
        self.inner.local_addr().map(Peer)
    }
}

impl axum::extract::connect_info::Connected<IncomingStream<'_, BoundedListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, BoundedListener>) -> Self {
        *stream.remote_addr()
    }
}

/// A connection that fails once it has moved no bytes for `idle`, or has lived for `lifetime`.
/// It holds one of the listener's slots until it is dropped.
pub(crate) struct BoundedIo {
    stream: TcpStream,
    idle: Duration,
    idle_deadline: Pin<Box<Sleep>>,
    lifetime_deadline: Pin<Box<Sleep>>,
    _slot: OwnedSemaphorePermit,
}

impl BoundedIo {
    fn new(stream: TcpStream, slot: OwnedSemaphorePermit, limits: ConnectionLimits) -> Self {
        Self {
            stream,
            idle: limits.idle,
            idle_deadline: Box::pin(sleep(limits.idle)),
            lifetime_deadline: Box::pin(sleep(limits.lifetime)),
            _slot: slot,
        }
    }

    fn poll_deadlines<T>(&mut self, cx: &mut Context<'_>, outcome: Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        match outcome {
            Poll::Ready(result) => {
                self.idle_deadline.as_mut().reset(Instant::now() + self.idle);
                Poll::Ready(result)
            }
            Poll::Pending => {
                let idle = self.idle_deadline.as_mut().poll(cx).is_ready();
                let old = self.lifetime_deadline.as_mut().poll(cx).is_ready();
                if idle || old {
                    return Poll::Ready(Err(io::ErrorKind::TimedOut.into()));
                }
                Poll::Pending
            }
        }
    }
}

impl AsyncRead for BoundedIo {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let outcome = Pin::new(&mut self.stream).poll_read(cx, buf);
        self.poll_deadlines(cx, outcome)
    }
}

impl AsyncWrite for BoundedIo {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        let outcome = Pin::new(&mut self.stream).poll_write(cx, buf);
        self.poll_deadlines(cx, outcome)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let outcome = Pin::new(&mut self.stream).poll_flush(cx);
        self.poll_deadlines(cx, outcome)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
