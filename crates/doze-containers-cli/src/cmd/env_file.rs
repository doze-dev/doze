//! `run --env-file`, as Docker's CLI reads such a file: a `NAME=value` a line, the value as it stands (quotes too),
//! `#` before a remark, and a `NAME` alone for this shell's value. A line that is none of these is refused.

use super::request::wrong;
use doze_containers_view::problem::Problem;

/// The variables of the file at `path`.
pub(super) fn read(
    path: &str,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, Problem> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| wrong(format!("--env-file {path}: it cannot be read: {e}")))?;
    variables(&text, var).map_err(|(n, why)| wrong(format!("--env-file {path}: line {n} {why}")))
}

/// Those of `text`, or the line that is wrong, and how.
fn variables(
    text: &str,
    var: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<String>, (usize, &'static str)> {
    let mut out = Vec::new();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_start();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = match line.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (line, var(line)),
        };
        if name.is_empty() {
            return Err((n + 1, "has no name before its ="));
        }
        if name.contains(char::is_whitespace) {
            return Err((n + 1, "has a space in the name: write NAME=value"));
        }
        out.extend(value.map(|v| format!("{name}={v}")));
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_as_dockers_cli_reads_it() {
        let var = |n: &str| (n == "HOME").then(|| "/home/me".to_owned());
        let text = "\u{feff}# ours\n\nA=1\r\n  B=\"two words\" # kept\nC=\nHOME\nUNSET\nD=x=y\n";
        assert_eq!(
            variables(text, &var).unwrap(),
            [
                "A=1",
                "B=\"two words\" # kept",
                "C=",
                "HOME=/home/me",
                "D=x=y"
            ]
        );
        assert_eq!(variables("A=1\n=2", &var).unwrap_err().0, 2);
        assert_eq!(variables("export A=1", &var).unwrap_err().0, 1);
        let gone = read("/no/such/file.env", &var).unwrap_err().message;
        assert!(
            gone.contains("/no/such/file.env: it cannot be read"),
            "{gone}"
        );
    }
}
