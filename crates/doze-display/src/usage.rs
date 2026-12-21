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

#[cfg(test)]
mod tests {
    use super::usage_said;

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
