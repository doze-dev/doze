//! Incoming calls: the guards of the method table, then a task for the handler.

use super::serve::{Cancel, Incoming, Responder};
use super::{Handler, Inner, Out, Side};
use crate::flow::Outbound;
use crate::frame::{self, Frame, Kind};
use crate::method::{Direction, Method, Shape};
use crate::msg::error::{Error, ErrorKind};
use crate::msg::{self, CallHead};
use doze_os::channel::Reader;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;

/// Refuses a call before any handler sees it.
fn refuse(inner: &Arc<Inner>, id: u32, e: &Error) -> Result<(), Error> {
    let body = msg::encode(e).map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?;
    let bytes = frame::encode(id, Kind::Error, 0, &body, None)
        .map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?;
    inner.queue(Out::Frame(bytes))
}

/// Why an incoming call is not allowed, if it is not.
fn guard(inner: &Arc<Inner>, method: Option<Method>, raw: u16, head: &CallHead) -> Option<Error> {
    let unsupported = |m: String| Some(Error::new(ErrorKind::Unsupported, m));
    let Some(m) = method else {
        return unsupported(format!("method {raw} is not known to this side"));
    };
    let theirs = match inner.side {
        Side::Host => Direction::ModuleToHost,
        Side::Module => Direction::HostToModule,
    };
    if m.direction() != theirs {
        return unsupported(format!("{m:?} is not called from that side"));
    }
    if m.capability() != 0 && inner.caps.load(Ordering::SeqCst) & m.capability() == 0 {
        return unsupported(format!(
            "{m:?} needs a capability the module did not declare"
        ));
    }
    let scope = m.scope();
    if !scope.is_empty()
        && !head
            .for_call
            .is_some_and(|id| scope.iter().any(|s| inner.in_flight(id, *s)))
    {
        let calls: Vec<String> = scope.iter().map(|s| format!("{s:?}")).collect();
        return Some(Error::new(
            ErrorKind::Invalid,
            format!(
                "{m:?} is only allowed while a {} call is in flight",
                calls.join(" or ")
            ),
        ));
    }
    None
}

pub(super) fn incoming(
    inner: &Arc<Inner>,
    r: &mut Reader,
    handler: &Handler,
    f: Frame,
) -> Result<(), Error> {
    let handle = match f.handle {
        Some(t) => Some(
            r.import(&t)
                .map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?,
        ),
        None => None,
    };
    let Ok((head, args)) = msg::decode_call(&f.body) else {
        return refuse(
            inner,
            f.id,
            &Error::new(ErrorKind::Invalid, "a call body that does not decode"),
        );
    };
    let method = Method::from_u16(f.method);
    if let Some(e) = guard(inner, method, f.method, &head) {
        return refuse(inner, f.id, &e);
    }
    let Some(method) = method else { return Ok(()) };
    // A callback inside one of our calls: its handler is running, so the handle that came with it has arrived.
    if !method.scope().is_empty()
        && let Some(id) = head.for_call
    {
        inner.let_go(id);
    }
    let cancel = Cancel::default();
    let timed_out = within(&cancel, head.deadline_ms);
    inner
        .serving
        .lock()
        .map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?
        .insert(f.id, cancel.clone());
    let credit = (method.shape() == Shape::Stream)
        .then(|| Arc::new((Mutex::new(Outbound::new()), Notify::new())));
    if let Some(c) = &credit {
        inner
            .credits
            .lock()
            .map_err(|e| Error::new(ErrorKind::Internal, e.to_string()))?
            .insert(f.id, c.clone());
    }
    let responder = Responder {
        id: f.id,
        inner: inner.clone(),
        credit,
        answered: false,
        cancel: cancel.clone(),
        timed_out,
    };
    let call = Incoming {
        method,
        head,
        args: args.to_vec(),
        handle,
        responder,
        cancel: cancel.clone(),
    };
    serve(
        handler(call),
        (method.shape() == Shape::Stream).then_some(cancel),
    );
    Ok(())
}

/// Fires `cancel` when the call's deadline passes, if it has one. The flag says the cancellation came from the
/// deadline and not from the caller: the caller of a call that ran out of time is still waiting and is told; one
/// that cancelled is not.
fn within(cancel: &Cancel, deadline_ms: Option<u32>) -> Arc<std::sync::atomic::AtomicBool> {
    let timed_out = Arc::new(std::sync::atomic::AtomicBool::new(false));
    if let Some(ms) = deadline_ms {
        let (c, t) = (cancel.clone(), timed_out.clone());
        doze_os::task::spawn(async move {
            tokio::time::sleep(Duration::from_millis(u64::from(ms))).await;
            if !c.is_cancelled() {
                t.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            c.fire();
        });
    }
    timed_out
}

/// Runs a handler. A stream (`cut` is its cancellation) is dropped when its receiver gives it up: its handler may
/// be waiting on its own source (a database's command stream) with nothing to send, and would otherwise keep that
/// source open for a reader that has gone. Dropping the handler closes what it holds. A unary call is left to
/// finish: it may be half-way through a change.
fn serve(serving: impl Future<Output = ()> + Send + 'static, cut: Option<Cancel>) {
    let Some(cut) = cut else {
        doze_os::task::spawn(serving);
        return;
    };
    doze_os::task::spawn(async move {
        // The handler first: one that was about to send hears `Cancelled` from its item before it is dropped.
        tokio::select! {
            biased;
            () = serving => {}
            () = cut.cancelled() => {}
        }
    });
}
