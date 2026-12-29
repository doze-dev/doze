//! A project whose folder was moved: `doze up` refuses to start it without the data it had until a person says which data it
//! starts with. The question; each answer is the same action with that said.

use super::{Button, Dialog, Fact, Span, StackAction};
use serde::Deserialize;

/// `error.old_folder`: the data that the project had where its folder was.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct OldFolder {
    /// Where the project was.
    pub folder: String,
    /// The name its stack had there.
    pub stack: String,
    /// Where its data is.
    pub state: String,
    /// The blocks that keep something there.
    pub blocks: Vec<String>,
    /// `false`: it may be another project's.
    pub sure: bool,
    /// It was this project's, and another folder in its place uses it now.
    pub used: bool,
    /// The folder that its path led to then, when that was another one.
    pub led_to: Option<String>,
    /// What is said of each other state folder with files in it: then none is taken without its name.
    pub others: Vec<String>,
    /// Its containers go on with the data they have, whichever is chosen.
    pub containers_stay: bool,
    /// The name that its containers keep their data under, which doze writes in doze.hcl as the stack's when the old data is
    /// used; `None`: doze.hcl stays as it is.
    pub writes_stack: Option<String>,
}

impl OldFolder {
    /// What the banner says over the way to answer.
    #[must_use]
    pub fn problem(&self) -> String {
        format!(
            "{} in {} before, and what it kept there ({}) is there still. Nothing was started.",
            if self.sure || self.used {
                "It was"
            } else {
                "It may have been"
            },
            self.folder,
            self.blocks.join(", ")
        )
    }
}

/// The question that `action` on `stack` was refused with.
#[must_use]
pub fn old_folder_dialog(stack: &str, old: &OldFolder, action: &StackAction) -> Dialog {
    let says = |k: &str, text: &str| Fact {
        k: k.to_owned(),
        spans: vec![Span::plain(text)],
        tone: "text".to_owned(),
    };
    let was = match old.sure || old.used {
        true => "was",
        false => "may have been",
    };
    let mut facts = vec![says("it was in", &old.folder)];
    if old.stack != stack && !old.stack.is_empty() {
        facts.push(says("called", &old.stack));
    }
    if old.used {
        let now = "another folder, which would be without it then";
        facts.push(says("used now by", now));
    }
    if let Some(name) = &old.led_to {
        facts.push(says(
            "that path led to",
            &format!("{name} then, which may be another project"),
        ));
    }
    facts.extend([
        says("its data", &old.blocks.join(", ")),
        says("kept in", &old.state),
    ]);
    facts.extend(old.others.iter().map(|other| says("also", other)));
    if let Some(name) = old.writes_stack.as_ref().filter(|_| old.others.is_empty()) {
        facts.push(says(
            "to use it",
            &format!(
                "doze writes stack = \"{name}\" in doze.hcl, the name its containers keep their data under"
            ),
        ));
    }
    facts.push(says("or", "start without it: that data stays where it is"));
    if old.containers_stay {
        let stay = "go on with the data they have, whichever you choose";
        facts.push(says("its containers", stay));
    }
    let chosen = action.chosen();
    let chosen: Vec<&str> = chosen.iter().map(String::as_str).collect();
    let answer = |take| StackAction::OldData(Box::new(action.clone()), take).name();
    let mut buttons = vec![
        Button::run("Start without it", &answer(false), &chosen),
        Button::cancel(),
    ];
    let mut title = format!("{stack} may have data in several folders · which should it use?");
    let mut script = "To choose one, run doze up in a terminal: it has a command for each";
    if old.others.is_empty() {
        buttons.insert(0, Button::run("Use the old data", &answer(true), &chosen));
        title = format!("{stack} {was} in another folder before · use the data it had there?");
        script = "From a script: doze up --take-data, or doze up --start-empty";
    }
    Dialog {
        kind: "old-folder".into(),
        needed: true,
        title,
        facts,
        shown: action.changes().to_vec(),
        left: action.leaves().to_vec(),
        stack: true,
        default: buttons.len().saturating_sub(1),
        buttons,
        foot: vec![script.to_owned()],
        ..Dialog::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::act::read_ran;

    #[test]
    fn each_answer_is_the_same_start_with_it_said() {
        let refused = r#"{"ok":false,"error":{"code":"needs_confirmation","message":"m","old_folder":{"folder":"/code/shop","stack":"shop","state":"/h/projects/shop-1","blocks":["db","web"],"sure":true}}}"#;
        let old = read_ran(false, refused, "").old_folder.unwrap_or_default();
        assert_eq!((old.folder.as_str(), old.sure), ("/code/shop", true));
        let up = StackAction::Up(vec!["web".into()]);
        let d = old_folder_dialog("shop-two", &old, &up);
        assert_eq!(
            d.title,
            "shop-two was in another folder before · use the data it had there?"
        );
        assert!(d.facts.iter().all(|f| f.k != "its containers"));
        let stay = OldFolder {
            containers_stay: true,
            ..old.clone()
        };
        let used = OldFolder {
            sure: false,
            used: true,
            ..old.clone()
        };
        assert!(used.problem().starts_with("It was in /code/shop"));
        let used = old_folder_dialog("shop", &used, &up);
        assert!(used.title.starts_with("shop was in another folder before"));
        assert!(used.facts.iter().any(|f| f.k == "used now by"));
        let led = OldFolder {
            led_to: Some("v1".to_owned()),
            ..old.clone()
        };
        let led = old_folder_dialog("shop", &led, &up);
        assert!(led.facts.iter().any(|f| f.k == "that path led to"));
        // Of two none is taken without its name.
        let two = OldFolder {
            others: vec!["another".to_owned()],
            ..old.clone()
        };
        let two = old_folder_dialog("shop", &two, &up);
        assert!(two.facts.iter().any(|f| f.k == "also"));
        assert_eq!((two.buttons.len(), two.default), (2, 1));
        assert!(two.title.ends_with("which should it use?"));
        // What it writes in a person's file is said before it does.
        assert!(d.facts.iter().all(|f| f.k != "to use it"));
        let writes = OldFolder {
            writes_stack: Some("visits".to_owned()),
            ..old.clone()
        };
        let writes = old_folder_dialog("guests", &writes, &up);
        let said = writes.facts.iter().find(|f| f.k == "to use it").unwrap();
        assert!(
            said.spans[0].text.contains("stack = \"visits\""),
            "{said:?}"
        );
        let with = old_folder_dialog("shop", &stay, &up);
        assert!(with.facts.iter().any(|f| f.k == "its containers"));
        let runs = |d: &Dialog, n: usize| {
            let b = d.buttons.get(n)?;
            let a = StackAction::parse(&b.verb, &b.targets)?;
            Some(a.having_shown(&d.shown, &d.left).runs().concat().join(" "))
        };
        assert_eq!(runs(&d, 0).as_deref(), Some("--json -y up web --take-data"));
        assert_eq!(
            runs(&d, 1).as_deref(),
            Some("--json -y up web --start-empty")
        );
        assert!(d.buttons.get(2).is_some_and(|b| b.cancel) && d.default == 2);
        // A yes that was given before goes along.
        let agreed = up.leaving(&["db moves".to_owned()]);
        let d = old_folder_dialog("shop", &old, &agreed);
        assert_eq!(
            runs(&d, 0).as_deref(),
            Some("--json -y up web --data-agreed-as [\"db moves\"] --take-data")
        );
    }

    /// `doze up` does it once every question is answered: with the next answer it is said again.
    #[test]
    fn it_is_said_again_with_the_next_answer() {
        let up = StackAction::OldData(Box::new(StackAction::UpLast), true);
        let next = up.leaving(&["db moves".to_owned()]);
        let runs = next.runs().concat().join(" ");
        assert!(
            runs.contains("--take-data") && runs.contains("--data-agreed-as"),
            "{runs}"
        );
    }
}
