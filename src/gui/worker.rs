//! A single background thread that owns the device connection, so requests
//! run one at a time and never block the UI.

use std::future::Future;
use std::net::UdpSocket;
use std::sync::mpsc;

use crate::api::{self, Nanoleaf};

/// State only the worker thread touches.
#[derive(Default)]
pub struct Ctx {
    pub nl: Option<Nanoleaf>,
    pub stream: Option<UdpSocket>,
}

impl Ctx {
    pub fn nl(&self) -> api::Result<&Nanoleaf> {
        self.nl.as_ref().ok_or_else(|| api::Error::Protocol("no device selected".into()))
    }
}

type Job = Box<dyn FnOnce(&mut Ctx) + Send>;

pub struct Worker {
    tx: mpsc::Sender<Job>,
}

impl Worker {
    pub fn new() -> Worker {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("nanoleaf".into())
            .spawn(move || {
                let mut ctx = Ctx::default();
                for job in rx {
                    job(&mut ctx);
                }
            })
            .expect("spawn worker thread");
        Worker { tx }
    }

    /// Queue `f` without waiting for it.
    pub fn submit(&self, f: impl FnOnce(&mut Ctx) + Send + 'static) {
        let _ = self.tx.send(Box::new(f));
    }

    /// Queue `f`; the future resolves with its result (None if the worker is gone).
    pub fn call<R, F>(&self, f: F) -> impl Future<Output = Option<R>> + use<R, F>
    where
        R: Send + 'static,
        F: FnOnce(&mut Ctx) -> R + Send + 'static,
    {
        let (stx, srx) = async_channel::bounded(1);
        let _ = self.tx.send(Box::new(move |ctx| {
            let _ = stx.send_blocking(f(ctx));
        }));
        async move { srx.recv().await.ok() }
    }
}

/// Run blocking work on a throwaway thread (discovery, pairing).
pub fn background<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> impl Future<Output = Option<R>> {
    let (tx, rx) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let _ = tx.send_blocking(f());
    });
    async move { rx.recv().await.ok() }
}
