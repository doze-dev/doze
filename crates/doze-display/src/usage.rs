//! What the argument parser refuses, in doze's words: its own sentences are another voice (and another spelling),
//! and every front door (`doze`, `dzc`) says a mistyped command the same way.

/// The parser's first sentence, reworded where it has a doze wording; anything else is kept as it came.
#[must_use]
pub fn usage_said(parser: &str) -> String {
    let quoted = |rest: &str| {
        let rest = rest.strip_prefix('\'')?;
        let (word, after) = rest.split_once('\'')?;
        Some((word.to_owned(), after.to_owned()))
    };
    if let Some((word, _)) = parser
        .strip_prefix("unrecognized subcommand ")
        .and_then(quoted)
    {
        return format!("there is no command `{word}`");
    }
    if let Some((word, after)) = parser.strip_prefix("unexpected argument ").and_then(quoted)
        && after.trim() == "found"
    {
        return format!("`{word}` is not something this command takes");
    }
    if let Some(missing) =
        parser.strip_prefix("the following required arguments were not provided: ")
    {
        return format!("this command needs {}", missing.trim());
    }
    parser.to_owned()
}

/// The parser's tips in `paragraph` (one line, each after `tip: `), a sentence each. When it knows a word spelt like the
/// one typed, that alone: how to pass the misspelt one as a value helps nobody.
#[must_use]
pub fn usage_tips(paragraph: &str) -> Vec<String> {
    let Some(tips) = paragraph.trim().strip_prefix("tip: ") else {
        return Vec::new();
    };
    let near = tips.split(" tip: ").find_map(|tip| {
        let (what, words) = tip.split_once(": ")?;
        what.contains("similar")
            .then(|| format!("did you mean {}?", words.trim().replace('\'', "`")))
    });
    match near {
        Some(near) => vec![near],
        None => tips.split(" tip: ").map(|t| t.trim().to_owned()).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{usage_said, usage_tips};

    #[test]
    fn a_word_spelt_alike_is_the_one_tip() {
        let both = "tip: a similar argument exists: '--name' tip: to pass '--nam' as a value, use '-- --nam'";
        assert_eq!(usage_tips(both), ["did you mean `--name`?"]);
        let several = "tip: some similar arguments exist: '--all', '--alt'";
        assert_eq!(usage_tips(several), ["did you mean `--all`, `--alt`?"]);
        assert_eq!(usage_tips("tip: read the page"), ["read the page"]);
        assert!(usage_tips("Usage: dzc ps").is_empty());
    }

    #[test]
    fn the_parser_is_reworded_and_the_rest_is_kept() {
        for (parser, said) in [
            (
                "unrecognized subcommand 'frob'",
                "there is no command `frob`",
            ),
            (
                "unexpected argument '--bogus' found",
                "`--bogus` is not something this command takes",
            ),
            (
                "the following required arguments were not provided: <SIZE>",
                "this command needs <SIZE>",
            ),
            ("a sentence of its own", "a sentence of its own"),
        ] {
            assert_eq!(usage_said(parser), said);
        }
    }
}
