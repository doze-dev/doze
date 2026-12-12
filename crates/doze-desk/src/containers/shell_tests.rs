use super::*;
use doze_containers_view::shell::tab;

fn sessions() -> Vec<Session> {
    vec![
        Session::Idle,
        Session::Opening,
        Session::Live,
        Session::Ended(Some(0)),
        Session::Ended(Some(1)),
        Session::Ended(None),
        Session::Failed("no".into()),
        Session::Waking,
        Session::Slept,
    ]
}

fn events() -> Vec<Ev> {
    vec![
        Ev::Shown,
        Ev::Pressed(Press::Shell),
        Ev::Pressed(Press::Container),
        Ev::Began,
        Ev::Ended(Some(2)),
        Ev::Ended(None),
        Ev::Failed("why".into()),
        Ev::Closed,
    ]
}

/// Short names for the table.
fn name(s: &Session) -> &'static str {
    match s {
        Session::Idle => "idle",
        Session::Opening => "opening",
        Session::Live => "live",
        Session::Ended(_) => "ended",
        Session::Failed(_) => "failed",
        Session::Waking => "waking",
        Session::Slept => "slept",
    }
}

/// What every session does with every event in every room: (session, room, event) → (session after, what to do).
/// Written out whole, so a change to any cell is a change to this table.
fn expected(s: &Session, room: Room, ev: &Ev) -> (String, Do) {
    let running = matches!(s, Session::Opening | Session::Live);
    let can_shell = matches!(room, Room::Runs | Room::Asleep);
    let same = (name(s).to_owned(), Do::Nothing);
    match (s, ev) {
        (Session::Idle | Session::Waking, Ev::Shown) if room == Room::Runs => {
            ("opening".into(), Do::Open)
        }
        // Gone to sleep or stopped under a live shell; under one opening, unless it is the exec's own wake of a
        // container no stack owns.
        (Session::Live, Ev::Shown) if room != Room::Runs => ("slept".into(), Do::End),
        (Session::Opening, Ev::Shown)
            if matches!(room, Room::StackAsleep | Room::Stopped | Room::Gone) =>
        {
            ("slept".into(), Do::End)
        }
        (Session::Waking, Ev::Shown) if room != Room::StackAsleep => ("idle".into(), Do::Nothing),
        (Session::Waking, Ev::Closed) => ("idle".into(), Do::Nothing),
        _ => expected_rest(s, room, ev, running, can_shell, same),
    }
}

fn expected_rest(
    s: &Session,
    room: Room,
    ev: &Ev,
    running: bool,
    can_shell: bool,
    same: (String, Do),
) -> (String, Do) {
    match ev {
        Ev::Shown => same,
        // A doze stack's asleep container: its stack wakes it, never the shell's exec.
        Ev::Pressed(Press::Shell) if !running && room == Room::StackAsleep => {
            ("waking".into(), Do::WakeContainer)
        }
        Ev::Pressed(Press::Shell) if !running && can_shell => ("opening".into(), Do::Open),
        Ev::Pressed(Press::Shell) => same,
        Ev::Pressed(Press::Container) if !running && room == Room::Stopped => {
            ("idle".into(), Do::StartContainer)
        }
        Ev::Pressed(Press::Container) => same,
        Ev::Began if *s == Session::Opening => ("live".into(), Do::Nothing),
        Ev::Began => same,
        Ev::Ended(_) if running => ("ended".into(), Do::End),
        Ev::Failed(_) if running => ("failed".into(), Do::End),
        Ev::Ended(_) | Ev::Failed(_) => same,
        Ev::Closed if running => ("idle".into(), Do::End),
        Ev::Closed => ("idle".into(), Do::Nothing),
    }
}

#[test]
fn every_session_room_and_event_steps_as_the_table_says() {
    let mut cells = 0;
    for s in sessions() {
        for room in Room::ALL {
            for ev in events() {
                let (after, what) = s.step(room, &ev);
                assert_eq!(
                    (name(&after).to_owned(), what),
                    expected(&s, room, &ev),
                    "{s:?} in {room:?} on {ev:?}"
                );
                // A step that does nothing changes nothing.
                // (A wait for its stack's wake ends when the container is no longer its stack's asleep one.)
                if what == Do::Nothing
                    && !matches!(ev, Ev::Began | Ev::Closed)
                    && s != Session::Waking
                {
                    assert_eq!(after, s, "{s:?} in {room:?} on {ev:?}");
                }
                cells += 1;
            }
        }
    }
    assert_eq!(cells, 9 * 5 * 8);
}

#[test]
fn an_ended_session_keeps_its_code_and_a_failed_one_its_words() {
    let (s, _) = Session::Live.step(Room::Runs, &Ev::Ended(Some(1)));
    assert_eq!(s, Session::Ended(Some(1)));
    let (s, _) = Session::Opening.step(Room::Runs, &Ev::Failed("no shell".into()));
    assert_eq!(s, Session::Failed("no shell".into()));
}

#[test]
fn looking_never_wakes_a_sleeper_and_a_press_does() {
    for s in sessions() {
        assert_ne!(s.step(Room::Asleep, &Ev::Shown).1, Do::Open, "{s:?}");
        assert_ne!(s.step(Room::Stopped, &Ev::Shown).1, Do::Open, "{s:?}");
        assert_ne!(s.step(Room::Gone, &Ev::Shown).1, Do::Open, "{s:?}");
    }
    assert_eq!(
        Session::Idle
            .step(Room::Asleep, &Ev::Pressed(Press::Shell))
            .1,
        Do::Open
    );
}

#[test]
fn a_stopped_container_started_from_the_tab_opens_its_shell_once_it_runs() {
    let (s, d) = Session::Ended(Some(0)).step(Room::Stopped, &Ev::Pressed(Press::Container));
    assert_eq!((s.clone(), d), (Session::Idle, Do::StartContainer));
    assert_eq!(s.step(Room::Stopped, &Ev::Shown).1, Do::Nothing);
    assert_eq!(s.step(Room::Runs, &Ev::Shown), (Session::Opening, Do::Open));
}

#[test]
fn every_room_maps_from_every_phase() {
    use doze_containers_client::control::ContainerPhase as P;
    let all = [
        (Some(P::Running), Room::Runs),
        (Some(P::Dozing), Room::Runs),
        (Some(P::Waking), Room::Runs),
        (Some(P::Asleep), Room::Asleep),
        (Some(P::Created), Room::Stopped),
        (Some(P::Exited), Room::Stopped),
        (None, Room::Gone),
    ];
    for (phase, room) in all {
        assert_eq!(Room::of(phase), room, "{phase:?}");
    }
}

/// One row of what the tab shows: the session, the room, the screen drawn, the line, the button.
type Said = (
    Session,
    Room,
    bool,
    Option<&'static str>,
    Option<(Press, &'static str)>,
);

#[rustfmt::skip]
fn said() -> Vec<Said> {
    let again = Some((Press::Shell, tab::START_AGAIN));
    let start = Some((Press::Container, tab::START));
    let fail = || Session::Failed("why".into());
    vec![
        (Session::Idle, Room::Runs, false, Some(tab::OPENING), None),
        (Session::Idle, Room::Asleep, false, Some(tab::ASLEEP), Some((Press::Shell, tab::START_SHELL))),
        (Session::Idle, Room::StackAsleep, false, Some(tab::ASLEEP_STACK), Some((Press::Shell, tab::START_SHELL))),
        (Session::Idle, Room::Stopped, false, Some(tab::STOPPED), start),
        (Session::Idle, Room::Gone, false, Some(tab::GONE), None),
        (Session::Opening, Room::Runs, true, Some(tab::OPENING), None),
        (Session::Opening, Room::Asleep, true, Some(tab::WAKING), None),
        (Session::Opening, Room::StackAsleep, true, Some(tab::OPENING), None),
        (Session::Opening, Room::Stopped, true, Some(tab::OPENING), None),
        (Session::Opening, Room::Gone, true, Some(tab::OPENING), None),
        (Session::Live, Room::Runs, true, None, None),
        (Session::Live, Room::Asleep, true, None, None),
        (Session::Live, Room::StackAsleep, true, None, None),
        (Session::Live, Room::Stopped, true, None, None),
        (Session::Live, Room::Gone, true, None, None),
        (Session::Ended(Some(0)), Room::Runs, true, Some("exited 0"), again),
        (Session::Ended(Some(1)), Room::Asleep, true, Some("exited 1"), again),
        (Session::Ended(Some(1)), Room::StackAsleep, true, Some("exited 1"), again),
        (Session::Ended(None), Room::Stopped, true, Some("ended"), start),
        (Session::Ended(Some(0)), Room::Gone, true, Some("exited 0"), None),
        (fail(), Room::Runs, false, Some("why"), again),
        (fail(), Room::Asleep, false, Some("why"), again),
        (fail(), Room::StackAsleep, false, Some("why"), again),
        (Session::Waking, Room::Runs, false, Some(tab::WAKING_STACK), None),
        (Session::Waking, Room::Asleep, false, Some(tab::WAKING_STACK), None),
        (Session::Waking, Room::StackAsleep, false, Some(tab::WAKING_STACK), None),
        (Session::Waking, Room::Stopped, false, Some(tab::WAKING_STACK), None),
        (Session::Waking, Room::Gone, false, Some(tab::WAKING_STACK), None),
        (Session::Slept, Room::Runs, true, Some(tab::SLEPT), again),
        (Session::Slept, Room::Asleep, true, Some(tab::SLEPT), again),
        (Session::Slept, Room::StackAsleep, true, Some(tab::SLEPT), again),
        (Session::Slept, Room::Stopped, true, Some(tab::SLEPT), start),
        (Session::Slept, Room::Gone, true, Some(tab::SLEPT), None),
        (fail(), Room::Stopped, false, Some("why"), start),
        (fail(), Room::Gone, false, Some("why"), None),
    ]
}

/// What the tab says for every session in every room.
#[test]
fn what_the_tab_shows_for_every_session_and_room() {
    let rows = said();
    assert_eq!(rows.len(), 7 * Room::ALL.len());
    for (s, room, screen, line, button) in rows {
        let shown = s.shown(room);
        assert_eq!(
            (shown.screen, shown.line.as_deref(), shown.button),
            (screen, line, button),
            "{s:?} in {room:?}"
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Started,
    Open,
    Ended,
}

/// One row's container: owned by a stack or not, awake in the engine or not, and whether an exec ever woke it.
struct Row {
    owned: bool,
    awake: bool,
    woke_behind: bool,
    case: String,
}

impl Row {
    fn room(&self) -> Room {
        match (self.awake, self.owned) {
            (true, _) => Room::Runs,
            (false, true) => Room::StackAsleep,
            (false, false) => Room::Asleep,
        }
    }

    /// One step of the tab's session; an exec into an asleep container is noted (and refused for a stack's).
    fn step(&mut self, s: &mut Session, ev: &Ev) -> Do {
        let (next, what) = s.step(self.room(), ev);
        if what == Do::Open && !self.awake {
            assert!(
                !self.owned,
                "{}: an exec sent to a stack's asleep container",
                self.case
            );
            self.woke_behind = true;
            self.awake = true; // the exec's own wake, of a container no stack owns
        }
        *s = next;
        what
    }
}

/// The owner's case, as a table: owned by a doze stack or not × asleep or awake × the shell started, open or ended ×
/// Sleep asked. A shell never sends an exec to a stack's asleep container (the engine would wake it behind the stack,
/// and the stack would go on saying asleep); its stack wakes it. At the end of every row the container is asleep in
/// the engine, the stack (which says the engine's phase) agrees, and no shell session is left running.
#[test]
fn a_shell_and_a_sleep_leave_the_stack_and_the_engine_agreeing() {
    for owned in [true, false] {
        for awake in [false, true] {
            for stage in [Stage::Started, Stage::Open, Stage::Ended] {
                let case = format!("owned={owned} awake={awake} {stage:?}");
                let mut r = Row {
                    owned,
                    awake,
                    woke_behind: false,
                    case: case.clone(),
                };
                let mut s = Session::Idle;
                // Start shell (an awake one opens when shown).
                let ev = if awake {
                    Ev::Shown
                } else {
                    Ev::Pressed(Press::Shell)
                };
                if r.step(&mut s, &ev) == Do::WakeContainer {
                    // Routed to the stack's daemon: it wakes the container; the tab follows the engine.
                    r.awake = true;
                    assert_eq!(r.step(&mut s, &Ev::Shown), Do::Open, "{case}");
                }
                assert_eq!(s, Session::Opening, "{case}");
                if stage != Stage::Started {
                    r.step(&mut s, &Ev::Began);
                    assert_eq!(s, Session::Live, "{case}");
                }
                if stage == Stage::Ended {
                    r.step(&mut s, &Ev::Ended(Some(0)));
                }
                // Sleep asked: the stack's sleep (it reads the engine's phase) or the engine's own.
                r.awake = false;
                let what = r.step(&mut s, &Ev::Shown);
                slept(&mut r, &mut s, what, stage);
            }
        }
    }
}

/// After the sleep: nothing runs, the session is over, and showing it again does nothing.
fn slept(r: &mut Row, s: &mut Session, what: Do, stage: Stage) {
    let case = r.case.clone();
    if !r.owned && *s == Session::Opening {
        // An exec still waking one no stack owns cannot tell this sleep from its own wait: the engine ends the
        // exec, and the hub says so.
        let what = r.step(s, &Ev::Ended(None));
        assert_eq!((s.clone(), what), (Session::Ended(None), Do::End), "{case}");
        return;
    }
    assert!(!r.awake, "{case}");
    assert!(!s.running(), "{case}: {s:?} left running");
    if stage != Stage::Ended {
        assert_eq!((s.clone(), what), (Session::Slept, Do::End), "{case}");
    }
    assert!(!(r.owned && r.woke_behind), "{case}");
    assert_eq!(
        s.step(r.room(), &Ev::Shown),
        (s.clone(), Do::Nothing),
        "{case}"
    );
}
