//! The Containers tab's Filter and its keys (storyboard app-06): the rows a typed filter leaves, by the stack List
//! view's rule (a row's name, why it stands as it does, and its address) and the two things a container row has
//! that a service row has not (its image and its group); and the row the arrows move to.

use super::tab::{ListGroup, ListPage};
use crate::overview::Row;

/// Whether `r`, in the group titled `group`, is one the filter `q` (lower case, trimmed) leaves.
fn matches(r: &Row, group: &str, q: &str) -> bool {
    [r.name.as_str(), &r.because, &r.address, &r.engine, group]
        .iter()
        .any(|f| f.to_lowercase().contains(q))
}

/// The page with only the rows `query` leaves; a group with none left goes. An empty query leaves it whole.
#[must_use]
pub fn filtered(p: &ListPage, query: &str) -> ListPage {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return p.clone();
    }
    ListPage {
        groups: p
            .groups
            .iter()
            .filter_map(|g| {
                let rows: Vec<Row> = g
                    .rows
                    .iter()
                    .filter(|r| matches(r, &g.title, &q))
                    .cloned()
                    .collect();
                (!rows.is_empty()).then(|| ListGroup { rows, ..g.clone() })
            })
            .collect(),
        ..p.clone()
    }
}

/// What the page says when the filter leaves nothing.
#[must_use]
pub fn nothing(query: &str) -> String {
    format!("No container matches \u{201c}{}\u{201d}.", query.trim())
}

/// The names of the rows shown, in the page's order: what the arrows move through.
#[must_use]
pub fn names(p: &ListPage) -> Vec<String> {
    p.groups
        .iter()
        .flat_map(|g| g.rows.iter().map(|r| r.opens().to_owned()))
        .collect()
}

/// The row `by` rows from `current` (the first when none is selected, or it is no longer shown), held at the ends.
#[must_use]
pub fn step(names: &[String], current: Option<&str>, by: isize) -> Option<String> {
    let i = current.and_then(|c| names.iter().position(|n| n == c));
    let j = match i {
        Some(i) => i
            .saturating_add_signed(by)
            .min(names.len().saturating_sub(1)),
        None => 0,
    };
    names.get(j).cloned()
}

/// The row of the container `name` on the page, as shown: what its page is opened by.
#[must_use]
pub fn row<'a>(p: &'a ListPage, name: &str) -> Option<&'a Row> {
    p.groups
        .iter()
        .flat_map(|g| g.rows.iter())
        .find(|r| r.opens() == name)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use crate::containers::containers;
    use crate::containers::fixtures::day;

    fn shown(p: &ListPage) -> Vec<String> {
        names(p)
    }

    #[test]
    fn the_filter_finds_a_container_by_name_image_address_or_group() {
        let p = containers(&day(), true, 0);
        let all = shown(&p);
        assert!(all.len() > 3, "{all:?}");
        assert_eq!(shown(&filtered(&p, "")), all, "an empty filter leaves all");
        assert_eq!(shown(&filtered(&p, "  ")), all);
        assert_eq!(
            shown(&filtered(&p, "BLOG-DB")),
            ["blog-db-1"],
            "case is ignored"
        );
        assert_eq!(shown(&filtered(&p, "postgres")), ["blog-db-1"], "by image");
        assert_eq!(shown(&filtered(&p, "5432")), ["blog-db-1"], "by address");
        let blog = shown(&filtered(&p, "blog"));
        assert!(
            blog.len() >= 3 && blog.iter().all(|n| n.starts_with("blog-")),
            "{blog:?}"
        );
        let none = filtered(&p, "no such thing");
        assert!(none.groups.is_empty());
        assert_eq!(
            nothing(" zzz "),
            "No container matches \u{201c}zzz\u{201d}."
        );
    }

    #[test]
    fn the_arrows_move_through_the_rows_shown_and_stop_at_the_ends() {
        let n: Vec<String> = ["a", "b", "c"].map(str::to_owned).to_vec();
        assert_eq!(step(&n, None, 1).as_deref(), Some("a"));
        assert_eq!(step(&n, Some("a"), 1).as_deref(), Some("b"));
        assert_eq!(step(&n, Some("c"), 1).as_deref(), Some("c"));
        assert_eq!(step(&n, Some("a"), -1).as_deref(), Some("a"));
        assert_eq!(step(&n, Some("gone"), -1).as_deref(), Some("a"));
        assert_eq!(step(&[], Some("a"), 1), None);
    }
}
