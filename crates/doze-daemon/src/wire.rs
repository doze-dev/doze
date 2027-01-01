//! What the front asks the daemon about a connection: where a module's or a container's other listeners are reached,
//! and whether
//! its module takes its clients itself (`wire.accept`), with the TLS it terminates them with.

use crate::front::{Wire, dial};
use crate::tls::WireTls;
use crate::{Daemon, Inner};
use doze_module_host::BoxFuture;
use doze_module_proto::msg::console::WireAccept;
use doze_module_proto::msg::hello::caps;
use std::sync::Weak;

/// The daemon's answers, held weakly: the front outlives nothing it asks about.
pub(crate) struct Targets {
    d: Weak<Inner>,
    tls: Option<WireTls>,
}

impl Targets {
    pub(crate) fn new(d: &Daemon, tls: Option<WireTls>) -> Targets {
        Targets {
            d: std::sync::Arc::downgrade(&d.inner),
            tls,
        }
    }

    fn daemon(&self) -> Option<Daemon> {
        self.d.upgrade().map(|inner| Daemon {
            inner,
            // The front door's, not the control socket's: it serves no control connections.
            limits: crate::Limits::default(),
        })
    }
}

impl crate::front::Targets for Targets {
    fn align<'a>(&'a self, instance: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if let Some(d) = self.daemon() {
                crate::container::align(d.engine(), &d.inner.containers.now(), instance, false)
                    .await;
            }
        })
    }

    fn listener(&self, instance: &str, listener: &str) -> Option<String> {
        let d = self.daemon()?;
        match d.module(instance) {
            Some(mi) => mi.listener_backend(listener).map(|a| dial(&a)),
            None => d.container(instance)?.beside(listener),
        }
    }

    fn answered(&self, instance: &str) -> Option<Box<dyn FnOnce() + Send>> {
        let block = self.daemon()?.container(instance)?;
        block.is_open().then(|| {
            let noted: Box<dyn FnOnce() + Send> = Box::new(move || {
                doze_os::task::spawn(async move {
                    let _ = doze_os::task::apart("note", move || block.answered()).await;
                });
            });
            noted
        })
    }

    fn wire<'a>(&'a self, instance: &'a str) -> BoxFuture<'a, Option<Wire>> {
        Box::pin(async move {
            let d = self.daemon()?;
            let mi = d.module(instance)?;
            let live = d.inner.live.as_ref()?;
            let catalog = live.catalog();
            // What it declares is static: a module that does not take its clients (kafka) is not started on every
            // connection to hear so. Only one that does is asked for its process, to hand the connection to.
            let declared = catalog
                .manifest(mi.key())
                .map(|m| m.caps)
                .or_else(|| catalog.pool.manifest(mi.key()).map(|m| m.caps));
            if declared.is_some_and(|c| c & caps::WIRE == 0) {
                return None;
            }
            let module = catalog.module_of(mi.key()).await?;
            if module.manifest.caps & caps::WIRE == 0 {
                return None;
            }
            let accept = WireAccept {
                instance: instance.to_owned(),
                require_tls: self.tls.as_ref().is_some_and(WireTls::required),
                local: false,
                // As it is now: renewed, rotated or replaced since the stack loaded.
                tls: self.tls.as_ref().map(|t| {
                    let p = t.pair();
                    (p.0.clone().into(), p.1.clone().into())
                }),
            };
            Some(Wire { module, accept })
        })
    }
}
