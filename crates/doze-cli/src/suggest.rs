//! "Did you mean": the nearest known name to a typo, close enough to be the same word misspelt.

use doze_hcl::near::distance;

/// The candidate nearest to `typo` by edit distance, if it is within a third of the word (at least one edit).
pub(crate) fn nearest<'a>(typo: &str, candidates: &'a [String]) -> Option<&'a str> {
    let limit = (typo.chars().count() / 3).max(1);
    candidates
        .iter()
        .filter(|c| c.as_str() != typo)
        .map(|c| (distance(typo, c), c))
        .filter(|(d, _)| *d <= limit)
        .min_by(|(d1, c1), (d2, c2)| d1.cmp(d2).then_with(|| c1.cmp(c2)))
        .map(|(_, c)| c.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typo_finds_its_word_and_a_stranger_finds_none() {
        let known: Vec<String> = ["viewdb", "recorddb", "kvstore"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert_eq!(nearest("viedb", &known), Some("viewdb"));
        assert_eq!(nearest("recordd", &known), Some("recorddb"));
        assert_eq!(nearest("mongo", &known), None);

        let words: Vec<String> = ["start", "status", "trust"].map(str::to_owned).into();
        assert_eq!(nearest("stauts", &words), Some("status"));
    }
}
