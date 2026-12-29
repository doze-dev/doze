//! The hover titles of a stack page's controls, in Go's words (`pages/overview.tsx`: `Switch`, the head's buttons).
//! GPUI draws them as tooltips; Go's `aria-label`s have no counterpart (GPUI has no accessibility tree).

use super::Row;

/// The paused lock (`.lock`).
pub const LOCK: &str = "enabled = false in doze.hcl: only the file brings it back";

/// The "shared" mark, and why the row has no switch.
pub const SHARED: &str =
    "Other stacks use this container too: sleep, restart, off and reset are in Containers";

/// The head's All logs button.
pub const ALL_LOGS: &str = "Every service's logs, merged (L)";

/// The head's doze.hcl link, beside All logs: the stack's setup as written.
pub const SETUP: &str = "The stack's doze.hcl as written (5)";

/// The figures strip, faded while its daemon does not answer (`.strip.faded`).
pub const STALE_STRIP: &str = "the last figures heard; doze does not answer now";

/// The switch of a service whose stack doze does not answer for.
pub const FROZEN: &str = "doze does not answer for this stack; nothing can change until it does";

/// The head's Up switch: what on and off mean for the whole stack.
pub const UP: &str = "Up: doze is running this stack and holding its ports. Off stops everything and frees the ports.";

/// The head's switch and its button while the stack starts.
pub const STOP_STARTING: &str = "Ends the start, then stops what had started. Nothing is deleted.";

/// The head's button once a stop takes long.
pub const STOP_NOW: &str = "Kills what has not stopped; asks first";

/// The head's Up switch while doze.hcl does not load.
pub const BROKEN_UP: &str = "doze.hcl does not load, so the stack cannot start";

/// A row's switch: on a stopped stack, what turning it on starts; else what flipping it does, or why it cannot.
#[must_use]
pub fn switch(r: &Row) -> String {
    if r.down {
        return if r.off {
            "paused in doze.hcl (enabled = false)".into()
        } else {
            format!("Start the stack with {} and what it needs", r.name)
        };
    }
    if !r.shared.is_empty() {
        SHARED.into()
    } else if r.frozen {
        FROZEN.into()
    } else {
        flip(r.on, r.off).into()
    }
}

/// What flipping a running service's switch does (the instance head's switch, and a row's): Go's `title`.
#[must_use]
pub fn flip(on: bool, off: bool) -> &'static str {
    if off {
        "Turned off: switch it on to bring it back and wake it"
    } else if on {
        "Switch off to put it to sleep"
    } else {
        "Switch on to wake it"
    }
}

#[cfg(test)]
mod tests {
    use super::{Row, flip, switch};

    #[test]
    fn a_switch_says_what_go_says() {
        let mut r = Row {
            name: "api".into(),
            ..Row::default()
        };
        assert_eq!(switch(&r), "Switch on to wake it");
        r.on = true;
        assert_eq!(switch(&r), "Switch off to put it to sleep");
        r.off = true;
        assert_eq!(
            switch(&r),
            "Turned off: switch it on to bring it back and wake it"
        );
        r.frozen = true;
        assert_eq!(
            switch(&r),
            "doze does not answer for this stack; nothing can change until it does"
        );
        r.down = true;
        assert_eq!(switch(&r), "paused in doze.hcl (enabled = false)");
        r.off = false;
        assert_eq!(switch(&r), "Start the stack with api and what it needs");
    }

    #[test]
    fn a_faded_strip_says_whose_figures_they_are() {
        assert_eq!(
            super::STALE_STRIP,
            "the last figures heard; doze does not answer now"
        );
    }

    #[test]
    fn the_instance_switch_says_what_go_says() {
        assert_eq!(flip(false, false), "Switch on to wake it");
        assert_eq!(flip(true, false), "Switch off to put it to sleep");
        assert_eq!(
            flip(true, true),
            "Turned off: switch it on to bring it back and wake it"
        );
    }
}
