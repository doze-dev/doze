//! `status [-w]`: the engine from `engine.status`, `disk.usage` and `container.list` (none wakes anything), with
//! Docker's side. `-w` keeps it live on the engine's own push stream (`events`), never a poll: on a terminal each
//! frame replaces the last; piped, frames follow each other with a blank line; with `-o json`, NDJSON: the `Engine`
//! document, then one `Change` line per change (never a repeat), then `End`.
//!
//! The last wake: while watching, the `wake` event itself; otherwise what the engine keeps (`last_wake`).

use super::{Run, docker};
use crate::out::{Done, Outcome, Render, SCHEMA, View, text};
use crate::place::{self, Conn};
use crate::render::engine::Engine;
use doze_containers_client::control::EventKind;
use doze_containers_view::problem::{Problem, codes};
use doze_containers_view::{engine, needs, wake};
use std::sync::mpsc;
use std::time::Duration;

/// Clears a terminal and puts the cursor home.
const CLEAR: &str = "\x1b[H\x1b[2J";

pub(crate) fn run(x: &mut Run<'_, '_>, watch: bool) -> Outcome {
    let place = place::of(x.io);
    let mut conn = Conn::open(x, &place)?;
    let mut e = Engine::status(conn.status()?, x.now_ms(), *x.inv);
    e.disk = conn.disk().ok();
    e.containers = super::told(x, conn.containers().unwrap_or_default());
    e.docker = Some(docker::facts(x, &place, false));
    if !watch {
        return Ok(Done::ok(e));
    }
    // The stream holds its connection until it ends; it runs on a thread so Ctrl-C is looked at in between.
    let (tx, rx) = mpsc::channel();
    let ended = std::thread::spawn(move || conn.events(None, |ev| tx.send(ev).is_ok()));
    let interrupted = x.io.host.interrupt();
    let mut screen = Screen {
        tty: x.io.term.stdout,
        last: None,
    };
    let mut read = screen.draw(x, &e).is_ok();
    let problem = loop {
        if interrupted() || !read {
            break None;
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(ev) => {
                let changed = match ev.kind {
                    EventKind::Engine(mut v) => {
                        // The VM's part of a container's wake is not said: the wake before it stays until the
                        // whole one comes.
                        if v.last_wake.as_ref().is_some_and(wake::pending) {
                            v.last_wake = e.view.last_wake.take();
                        }
                        // What needs the person is kept by its own events, after what the first answer said.
                        v.needs_you = std::mem::take(&mut e.view.needs_you);
                        e.view = v;
                        true
                    }
                    EventKind::NeedsYou(n) => {
                        needs::apply(&mut e.view.needs_you, n);
                        true
                    }
                    kind => match wake::of_event(&kind, ev.at_ms) {
                        Some((w, container)) => {
                            e.saw(w, container.as_deref());
                            true
                        }
                        None => false,
                    },
                };
                e.now_ms = x.now_ms();
                read = !changed || screen.draw(x, &e).is_ok();
            }
            Err(mpsc::RecvTimeoutError::Timeout) if x.io.host.reader_gone() => break None,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                break match ended.join() {
                    Ok(Ok(())) => None,
                    Ok(Err(d)) => Some(d),
                    Err(_) => Some(Problem::new(codes::BUG, "the watch's thread failed")),
                }
                .map(|d| engine::went_away(&d.message, x.inv));
            }
        }
    };
    if x.mode.v2 {
        let end = serde_json::json!({"schema": SCHEMA, "kind": "End", "ok": problem.is_none()});
        let _ = writeln!(x.io.out, "{}", text(end, false));
    }
    Ok(Done {
        view: View::Streamed,
        problem,
    })
}

struct Screen {
    tty: bool,
    /// The last frame or document written, so a change that changes nothing is not drawn again.
    last: Option<String>,
}

impl Screen {
    fn draw(&mut self, x: &mut Run<'_, '_>, e: &Engine) -> std::io::Result<()> {
        if x.mode.quiet {
            return Ok(());
        }
        if x.mode.v2 {
            return self.document(x, e);
        }
        let p = x.mode.out();
        let frame = e.human(p);
        if self.last.as_deref() == Some(frame.as_str()) {
            return Ok(());
        }
        self.last = Some(frame.clone());
        if self.tty {
            write!(
                x.io.out,
                "{CLEAR}  {}\n\n",
                p.dim("watching · Ctrl-C to stop")
            )?;
        }
        write!(x.io.out, "{frame}")?;
        if !self.tty {
            writeln!(x.io.out)?;
        }
        x.io.out.flush()
    }

    fn document(&mut self, x: &mut Run<'_, '_>, e: &Engine) -> std::io::Result<()> {
        let mut doc = e.doc();
        let line = text(doc.clone(), false);
        if self.last.as_deref() == Some(line.as_str()) {
            return Ok(());
        }
        let out = if self.last.is_none() {
            line.clone()
        } else {
            if let Some(m) = doc.as_object_mut() {
                m.remove("schema");
            }
            text(
                serde_json::json!({"schema": SCHEMA, "kind": "Change", "op": "upsert", "item": doc}),
                false,
            )
        };
        self.last = Some(line);
        writeln!(x.io.out, "{out}")?;
        x.io.out.flush()
    }
}
