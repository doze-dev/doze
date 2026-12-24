//! What a new block, volume or port gets when the usual one is taken: decided here, for `doze init` and `doze add`.

/// `base`, or `base2`, `base3`… when it is taken.
pub fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    std::iter::once(base.to_owned())
        .chain((2u32..).map(|i| format!("{base}{i}")))
        .find(|n| !taken(n))
        .unwrap_or_else(|| base.to_owned())
}

/// `want`, or the next port that is free; `want` when there is none.
pub fn free_port(want: u16, taken: impl Fn(u16) -> bool) -> u16 {
    (want..=u16::MAX).find(|p| !taken(*p)).unwrap_or(want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_one_else_the_next() {
        assert_eq!(free_name("db", |_| false), "db");
        assert_eq!(free_name("db", |n| n == "db" || n == "db2"), "db3");
        assert_eq!(free_port(5432, |_| false), 5432);
        assert_eq!(free_port(5432, |p| p < 5434), 5434);
        assert_eq!(free_port(65535, |_| true), 65535);
    }
}
