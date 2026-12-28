//! "Did you mean": how far apart two words are, for everything of doze that names the word a mistyped one is near to.

/// How many slips of the finger lie between two words: a letter too many, one left out, a wrong one, and two that changed
/// places (`stauts`, `prot`), each one.
#[must_use]
pub fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let at = |row: &[usize], j: usize| row.get(j).copied().unwrap_or(usize::MAX / 2);
    let mut before: Vec<usize> = Vec::new();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut next = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let wrong = at(&row, j) + usize::from(ca != cb);
            let mut here = wrong.min(at(&row, j + 1) + 1).min(at(&next, j) + 1);
            let swapped = i > 0 && j > 0 && a.get(i - 1) == Some(cb) && b.get(j - 1) == Some(ca);
            if swapped {
                here = here.min(at(&before, j - 1) + 1);
            }
            next.push(here);
        }
        before = std::mem::replace(&mut row, next);
    }
    row.last().copied().unwrap_or(0)
}

/// The name in `known` nearest to `name`, within two slips and not the whole word; the first of equals.
pub fn nearest<'k>(name: &str, known: impl Iterator<Item = &'k str>) -> Option<&'k str> {
    known
        .map(|k| (distance(name, k), k))
        .filter(|(d, _)| *d <= 2 && *d < name.chars().count())
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_letters_that_changed_places_are_one_slip() {
        for (a, b, d) in [
            ("kitten", "sitting", 3),
            ("", "abc", 3),
            ("prot", "port", 1),
            ("stauts", "status", 1),
            ("ünï", "uni", 2),
        ] {
            assert_eq!(distance(a, b), d, "{a} {b}");
        }
        assert_eq!(nearest("prot", ["path", "port"].into_iter()), Some("port"));
        assert_eq!(nearest("ab", ["cd"].into_iter()), None);
    }
}
