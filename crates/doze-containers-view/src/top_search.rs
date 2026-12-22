//! The live view's one search (`^k`): what its box is called, the kinds of thing it finds and the heading each
//! stands under, how a name is matched and ranked, and what it says when nothing is found or more is out of sight.

/// The box's name, in its top edge.
pub const TITLE: &str = "Find anything";

/// What its key is said to do, in the row of keys and on the sheet of them.
pub const DOES: &str = "find anything";

/// What stands in the box until something is typed: everything it finds.
pub const HINT: &str = "a container, stack, image, volume, screen or action";

/// What it says when nothing typed is the name of anything.
pub const NOTHING: &str = "nothing is called that";

/// A kind of thing the search finds. Their order here is the order their groups stand in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A Compose project or a doze stack: Enter opens its screen. First, so that a group's name finds the group
    /// before the containers named after it.
    Stack,
    /// A container: Enter opens it.
    Container,
    /// An image: Enter goes to it among the images.
    Image,
    /// A volume: Enter goes to it among the volumes.
    Volume,
    /// A screen of the live view.
    Screen,
    /// Something done to a container or the engine.
    Action,
}

impl Kind {
    /// The heading its group stands under.
    #[must_use]
    pub const fn heading(self) -> &'static str {
        match self {
            Kind::Stack => "Stacks",
            Kind::Container => "Containers",
            Kind::Image => "Images",
            Kind::Volume => "Volumes",
            Kind::Screen => "Screens",
            Kind::Action => "Actions",
        }
    }
}

/// Whether `c` parts two words of a name (`shop-web-1`, `registry.example.com/team/api:1`).
fn parts(c: char) -> bool {
    !c.is_alphanumeric()
}

/// How well `name` answers what was `typed`, the lower the better; `None` when it does not. Every typed word must
/// be in the name, whatever its case. A name that begins with the first word comes before one where a word of the
/// name begins with it (`web` in `shop-web-1`), and that before one that only holds it.
#[must_use]
pub fn rank(name: &str, typed: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let typed = typed.to_lowercase();
    let mut words = typed.split_whitespace();
    let first = words.next()?;
    if !name.contains(first) || !words.all(|w| name.contains(w)) {
        return None;
    }
    if name.starts_with(first) {
        return Some(0);
    }
    let begins_a_word = name.match_indices(first).any(|(at, _)| {
        name.get(..at)
            .and_then(|before| before.chars().next_back())
            .is_some_and(parts)
    });
    Some(if begins_a_word { 1 } else { 2 })
}

/// How many were found, at the right of the box's top edge: `12 found`.
#[must_use]
pub fn found(n: usize) -> String {
    format!("{n} found")
}

/// What is out of sight above and below, in the box's bottom edge: `↑ 3 more   ↓ 12 more`. Empty when all is seen.
#[must_use]
pub fn more(above: usize, below: usize) -> String {
    let said: Vec<String> = [(above, "↑"), (below, "↓")]
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, way)| format!("{way} {n} more"))
        .collect();
    said.join("   ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_whatever_its_case_and_a_beginning_comes_first() {
        assert_eq!(rank("shop-web-1", "SHOP"), Some(0));
        assert_eq!(rank("shop-web-1", "web"), Some(1));
        assert_eq!(rank("cobweb", "web"), Some(2));
        assert_eq!(rank("Shop-Web-1", "web shop"), Some(1));
        assert_eq!(rank("registry.example.com/team/api:1", "api"), Some(1));
        assert_eq!(rank("shop-web-1", "web db"), None);
        assert_eq!(
            rank("shop-web-1", "  "),
            None,
            "nothing typed finds nothing"
        );
    }

    #[test]
    fn what_is_out_of_sight_is_counted_each_way() {
        assert_eq!(more(0, 0), "");
        assert_eq!(more(0, 12), "↓ 12 more");
        assert_eq!(more(3, 12), "↑ 3 more   ↓ 12 more");
        assert_eq!(found(1), "1 found");
        assert!(Kind::Stack < Kind::Container && Kind::Container < Kind::Action);
        assert_eq!(Kind::Volume.heading(), "Volumes");
    }
}
