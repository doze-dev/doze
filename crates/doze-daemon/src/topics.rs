//! The streams (Go's `server.go` stream path and `daemon/subscribe.go`): `subscribe` with its topics, `events`, and
//! `logs` with `follow`. A stream is acknowledged with `{ok: true}`, sends its frames, and ends with `end` (and the
//! error, if it failed and was not cancelled).

use crate::session::{Writer, reply, send};
use crate::{Daemon, view};
use doze_control::{Frame, InstanceView, JOURNAL_FROM_START, LogFrame, Op, Response, Timestamp};
use doze_os::task::boxed;
use std::collections::BTreeMap;
use std::time::Duration;
use tokio::sync::watch;

/// The least time between two instances frames (Go's `instancesMinGap`).
const INSTANCES_GAP: Duration = Duration::from_millis(100);
/// Stats every second unless asked otherwise, never more often than every 250 ms (Go's).
const STATS_GAP: Duration = Duration::from_secs(1);
const STATS_MIN_GAP: Duration = Duration::from_millis(250);
/// What the logs topic sends of each instance before following (Go's `logBacklog`).
const LOG_BACKLOG: i64 = 200;

/// A topic's outcome: `Err` ends the stream with that error.
type Done = Result<(), String>;

/// Runs the stream `req` until it ends; the frame that ends it (its refusal, or its `end`), for the caller to send
/// once the stream is no longer counted as open. `None`: the client went before the acknowledgement.
pub(crate) async fn run(
    d: &Daemon,
    w: &Writer,
    req: &doze_control::Request,
    end: watch::Receiver<bool>,
) -> Option<Frame> {
    let op = req.known_op();
    let interval = if req.interval.is_empty() {
        Ok(STATS_GAP)
    } else {
        doze_control::parse_go_duration(&req.interval).ok_or(())
    };
    // Go's checks before the acknowledgement, answered as a unary error.
    if op == Some(Op::Subscribe) {
        let refused = match &interval {
            Err(()) => Some(format!("subscribe: {:?} is not an interval", req.interval)),
            Ok(_) if req.topics.is_empty() => Some("subscribe: name at least one topic".into()),
            Ok(_) => None,
        };
        if let Some(error) = refused {
            let r = Response {
                error,
                ..Response::default()
            };
            return Some(reply(req.id, r));
        }
    }
    let ok = Response {
        ok: true,
        ..Response::default()
    };
    if send(w, &reply(req.id, ok)).await.is_err() {
        return None;
    }
    let gap = interval.unwrap_or(STATS_GAP).max(STATS_MIN_GAP);
    let mut ended = end.clone();
    let body = async {
        match op {
            Some(Op::Subscribe) => subscribe(d, w, req, gap).await,
            Some(Op::Events) => events(d, w, req.id).await,
            Some(Op::Hold) => crate::hold::hold(d, w, req).await,
            _ => logs_for(d, w, req.id, &req.names, -1).await,
        }
    };
    let result = tokio::select! {
        _ = ended.wait_for(|e| *e) => Ok(()),
        r = body => r,
    };
    let error = match result {
        Err(e) if !*end.borrow() => e,
        _ => String::new(),
    };
    Some(Frame {
        id: req.id,
        end: true,
        error,
        ..Frame::default()
    })
}

async fn subscribe(d: &Daemon, w: &Writer, req: &doze_control::Request, gap: Duration) -> Done {
    let _connected = crate::share::connected(d, req).map_err(|e| e.to_string())?;
    let mut set = tokio::task::JoinSet::new();
    for t in &req.topics {
        let (d, w, names) = (d.clone(), w.clone(), req.names.clone());
        let (since, backlog, id) = (req.since, req.backlog, req.id);
        let topic = match t.as_str() {
            "instances" => boxed(async move { instances(&d, &w, id).await }),
            "stats" => boxed(async move { stats(&d, &w, id, gap).await }),
            "journal" => boxed(async move { journal(&d, &w, id, since).await }),
            "logs" => boxed(async move { logs_for(&d, &w, id, &names, backlog).await }),
            "console" => {
                let req = req.clone();
                boxed(async move { crate::console::console(&d, &w, &req).await })
            }
            other => {
                return Err(format!(
                    "subscribe: no topic called {other:?} (want instances, stats, journal, logs or console)"
                ));
            }
        };
        set.spawn(topic);
    }
    while let Some(r) = set.join_next().await {
        r.map_err(|e| e.to_string())??;
    }
    Ok(())
}

async fn emit(w: &Writer, id: u64, mut f: Frame) -> Done {
    f.id = id;
    send(w, &f).await.map_err(|e| e.to_string())
}

/// How often it is looked whether the machine still leads names to doze, while somebody watches.
const NAMES_LOOK: Duration = Duration::from_secs(30);

/// A full snapshot first, then the instances that changed (and the ones gone), at most every 100 ms.
async fn instances(d: &Daemon, w: &Writer, id: u64) -> Done {
    let mut changes = d.engine().changes();
    let mut names = d.names_changes();
    let mut last: BTreeMap<String, InstanceView> = BTreeMap::new();
    let mut first = true;
    let mut said = Timestamp::zero();
    let mut look = tokio::time::interval(NAMES_LOOK);
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    look.tick().await;
    d.look_at_names().await;
    loop {
        let reread = d.reread_at();
        let now = view::snapshot(
            d.engine(),
            &d.labels(),
            &d.inner.containers.now(),
            &d.around(),
        );
        let mut frame = Frame {
            topic: "instances".into(),
            snapshot: first,
            ..Frame::default()
        };
        let present: Vec<String> = now.iter().map(|v| v.name.clone()).collect();
        for v in now {
            if first || last.get(&v.name) != Some(&v) {
                last.insert(v.name.clone(), v.clone());
                frame.instances.push(v);
            }
        }
        last.retain(|n, _| {
            let keep = present.contains(n);
            if !keep {
                frame.removed.push(n.clone());
            }
            keep
        });
        if reread != said {
            (said, frame.reread) = (reread.clone(), reread);
        }
        let news = !frame.instances.is_empty() || !frame.removed.is_empty();
        if first || news || !frame.reread.is_zero() {
            emit(w, id, frame).await?;
        }
        first = false;
        // The engine's changes, and the registry's: the front door taken or let go moves an app's URL, though no
        // instance changed. Only views that differ are sent.
        tokio::select! {
            r = changes.changed() => r.map_err(|e| e.to_string())?,
            () = registry_changed(&mut names) => {}
            // Only while somebody watches: a change wakes the loop as an instance's does.
            _ = look.tick() => {
                d.look_at_names().await;
                continue;
            }
        }
        tokio::time::sleep(INSTANCES_GAP).await;
    }
}

/// Returns at the next change to the names registry; never where nothing watches it (names off, or a system that
/// cannot say), and never again once its watcher ended.
async fn registry_changed(rx: &mut Option<tokio::sync::watch::Receiver<u64>>) {
    let Some(r) = rx else {
        return std::future::pending().await;
    };
    if r.changed().await.is_err() {
        *rx = None;
        std::future::pending::<()>().await;
    }
}

/// Go's `subStats`: the kept readings, then every running instance's meters every `gap` (each kept too).
async fn stats(d: &Daemon, w: &Writer, id: u64, gap: Duration) -> Done {
    let ring = &d.inner.meters;
    let _watching = ring.watch();
    for f in ring.history() {
        emit(w, id, f).await?;
    }
    loop {
        let frame = crate::meters::sample(d).await;
        ring.record(&frame);
        emit(w, id, frame).await?;
        tokio::time::sleep(gap).await;
    }
}

/// `e` as it goes to whoever asks for the journal.
pub(crate) fn wire_event(e: &doze_journal::Event) -> Option<doze_control::Event> {
    serde_json::from_slice(doze_journal::encode(e).as_bytes()).ok()
}

fn journal_frame(e: &doze_journal::Event) -> Option<Frame> {
    Some(Frame {
        topic: "journal".into(),
        event: Some(wire_event(e)?),
        ..Frame::default()
    })
}

/// Go's `subJournal`: what was kept after `since` (everything for [`JOURNAL_FROM_START`], nothing for 0), then each
/// event as it is appended, with a gap the subscriber fell behind on filled from disk.
async fn journal(d: &Daemon, w: &Writer, id: u64, since: u64) -> Done {
    let Some(j) = d.engine().journal() else {
        return Ok(());
    };
    let mut live = j.subscribe();
    let mut last = 0;
    if since != 0 {
        let from = if since == JOURNAL_FROM_START {
            0
        } else {
            since
        };
        for e in kept(j, from).await? {
            if let Some(f) = journal_frame(&e) {
                emit(w, id, f).await?;
            }
            last = e.seq;
        }
    }
    loop {
        let e = match live.recv().await {
            Ok(e) => e,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(err) => return Err(err.to_string()),
        };
        if e.seq <= last {
            continue;
        }
        if last != 0 && e.seq > last + 1 {
            for m in kept(j, last).await? {
                if m.seq >= e.seq {
                    break;
                }
                if let Some(f) = journal_frame(&m) {
                    emit(w, id, f).await?;
                }
            }
        }
        if let Some(f) = journal_frame(&e) {
            emit(w, id, f).await?;
        }
        last = e.seq;
    }
}

/// The journal's events after `seq`, read from disk on a blocking thread (the whole file is read).
async fn kept(j: &doze_journal::Journal, seq: u64) -> Result<Vec<doze_journal::Event>, String> {
    let j = j.clone();
    doze_os::task::blocking(move || j.since(seq))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// `events`: each instance as it changes, one per frame (Go's `StreamEvents`).
async fn events(d: &Daemon, w: &Writer, id: u64) -> Done {
    let mut moved = d.engine().transitions();
    loop {
        let inst = match moved.recv().await {
            Ok(i) => i,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(err) => return Err(err.to_string()),
        };
        let v = view::view(d.engine(), &inst, d.label(&inst.name).as_ref(), &d.around());
        let frame = Frame {
            topic: "instances".into(),
            instances: vec![v],
            ..Frame::default()
        };
        emit(w, id, frame).await?;
    }
}

pub(crate) fn log_frame(l: &doze_logstore::Line) -> LogFrame {
    LogFrame {
        instance: l.instance.clone(),
        line: l.text.clone(),
        stream: l.stream.clone(),
        run: i64::from(l.run),
        time: Timestamp::parse(&l.stamp).unwrap_or_else(Timestamp::zero),
    }
}

/// The logs topic: `backlog` recent lines of each name (every declared instance when none), then follows them.
async fn logs_for(d: &Daemon, w: &Writer, id: u64, names: &[String], backlog: i64) -> Done {
    let names: Vec<String> = if names.is_empty() {
        d.engine()
            .stack()
            .services
            .iter()
            .map(|s| s.name.clone())
            .collect()
    } else {
        names.to_vec()
    };
    let most = i64::try_from(crate::unary::LOG_MOST).unwrap_or(i64::MAX);
    // Zero is the default, negative none (`doze up`'s), and past `LOG_MOST` is as much as that.
    let backlog = if backlog == 0 {
        LOG_BACKLOG
    } else {
        backlog.min(most)
    };
    let mut set = tokio::task::JoinSet::new();
    for n in names {
        let (d, w) = (d.clone(), w.clone());
        set.spawn(boxed(
            async move { follow_one(&d, &w, id, &n, backlog).await },
        ));
    }
    while let Some(r) = set.join_next().await {
        r.map_err(|e| e.to_string())??;
    }
    Ok(())
}

async fn follow_one(d: &Daemon, w: &Writer, id: u64, name: &str, backlog: i64) -> Done {
    let store = d.engine().logs().clone();
    let n = usize::try_from(backlog).unwrap_or(0);
    // The backlog is read from disk: on a blocking thread, as the follow reads.
    let (s, inst) = (store.clone(), name.to_owned());
    let (lines, from) = doze_os::task::blocking(move || s.tail_at(&inst, 0, n))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    for l in &lines {
        emit(w, id, log_line(l)).await?;
    }
    store
        .follow_async(name, from, |l| async move {
            emit(w, id, log_line(&l)).await.is_ok()
        })
        .await
        .map_err(|e| e.to_string())?;
    // The follow ends only when a frame could not be sent: the client has gone.
    if w.is_closed() {
        return Err("the client has gone".into());
    }
    Ok(())
}

fn log_line(l: &doze_logstore::Line) -> Frame {
    Frame {
        topic: "logs".into(),
        log: Some(log_frame(l)),
        ..Frame::default()
    }
}
