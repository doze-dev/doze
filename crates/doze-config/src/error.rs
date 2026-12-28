//! Why a doze.hcl does not load: Go's `diagError` and `posErr` (diagnostics, deduplicated, with
//! doze's fix hints) or a refusal without a position. The text is Go's, word for word; the CLI
//! restyles it when it renders (plan item O6).

use doze_hcl::diag::{Diagnostic, Diagnostics, Range};
use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

/// A range in a named file (Go's `hcl.Range`, which carries its file name).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct At {
    pub file: Arc<str>,
    pub range: Range,
}

impl At {
    pub fn new(file: &str, range: Range) -> At {
        At {
            file: Arc::from(file),
            range,
        }
    }
}

/// Where it starts, `file:line:col`: one form for errors and warnings, and the one an editor opens (Go wrote a warning's
/// as its range, `file:line,col-col`).
impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&doze_hcl::check::place(&self.file, self.range))
    }
}

/// What kind of failure a load is (Go's `fault` kinds, as far as a load reaches).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// The config as written does not load (`config_invalid`).
    Invalid,
    /// The files could not be found or read (Go returns that error as it is: `failed`).
    Failed,
}

/// A load that failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Error {
    pub fault: Fault,
    /// The diagnostics Go would render, in its order (empty for a refusal without a position).
    pub diags: Diagnostics,
    /// The message, for a refusal without diagnostics; the rendered diagnostics otherwise.
    pub text: String,
    /// What to do about a refusal without a position, when the refusal knows (`add names = true …`); not part of
    /// [`Error::text`], which is Go's word for word. A caller with none says its own generic fix.
    pub fix: Option<String>,
    /// The block or argument a refusal without diagnostics is about, when it is known: where the CLI draws it. Not part
    /// of [`Error::text`].
    pub at: Option<At>,
}

impl Error {
    /// A refusal without a position (Go's `fmt.Errorf` errors, marked invalid).
    pub fn msg(text: impl Into<String>) -> Error {
        Error {
            fault: Fault::Invalid,
            diags: Diagnostics::default(),
            text: text.into(),
            fix: None,
            at: None,
        }
    }

    /// The same refusal, about what is `at` (nowhere, when that is not known).
    #[must_use]
    pub fn about(mut self, at: Option<At>) -> Error {
        self.at = at;
        self
    }

    /// The same refusal, with what to do about it.
    #[must_use]
    pub fn with_fix(mut self, fix: impl Into<String>) -> Error {
        self.fix = Some(fix.into());
        self
    }

    pub fn failed(text: impl Into<String>) -> Error {
        Error {
            fault: Fault::Failed,
            ..Error::msg(text)
        }
    }

    pub fn is_invalid(&self) -> bool {
        self.fault == Fault::Invalid
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// The sources diagnostics are rendered against: file name to text.
pub trait Sources {
    fn source(&self, file: &str) -> Option<&str>;
}

/// Go's `posErr`: one error diagnostic at `at`.
pub fn pos_err(
    src: &dyn Sources,
    at: &At,
    summary: impl Into<String>,
    detail: impl Into<String>,
) -> Error {
    diag_error(
        src,
        Diagnostics::from(Diagnostic::error(summary, detail, at.range).in_file(&at.file)),
    )
}

/// How the text of a refusal that is a mistake in the file starts, and what a stack whose module cannot be had says of it:
/// what a daemon that did not start leaves in its log, by which `doze up` tells the two apart from any other failure.
pub const MISTAKE: &str = "the stack's config has a mistake —";
pub const UNREACHED: &str = " module could not be downloaded: ";

impl Error {
    /// The module `ty`, which a block uses, was not downloaded as nothing answered (`why`): no mistake of the file's.
    pub(crate) fn unreached(src: &dyn Sources, at: &At, ty: &str, why: &str) -> Error {
        Error {
            fault: Fault::Failed,
            text: format!("the {ty}{UNREACHED}{why}"),
            ..pos_err(src, at, why, "")
        }
    }
}

/// Go's `diagError`: deduplicated, with the fix hints, rendered as hcl's text writer does.
pub fn diag_error(src: &dyn Sources, diags: Diagnostics) -> Error {
    let diags = add_fix_hints(open_quote(dedupe(diags)));
    let mut body = String::new();
    for d in diags.iter() {
        let file = d.file.as_deref().unwrap_or("");
        let text = src.source(file).unwrap_or("");
        body.push_str(&d.render(file, text));
        body.push('\n');
    }
    Error {
        fault: Fault::Invalid,
        text: format!("{MISTAKE}\n\n{}", body.trim_end_matches(['\n', ' ', '\t'])),
        diags,
        fix: None,
        at: None,
    }
}

/// Go's `dedupeDiags`: the same summary, detail and subject (file included) once.
fn dedupe(diags: Diagnostics) -> Diagnostics {
    let mut seen = HashSet::new();
    Diagnostics(
        diags
            .0
            .into_iter()
            .filter(|d| {
                seen.insert((
                    d.summary.clone(),
                    d.detail.clone(),
                    d.file.clone(),
                    d.subject,
                ))
            })
            .collect(),
    )
}

/// A `"` that is not closed makes every line after it a mistake of its own, and one more of the text that ends nowhere: only
/// the first is one that a person can mend.
fn open_quote(mut diags: Diagnostics) -> Diagnostics {
    let first = diags.0.iter().position(|d| d.summary == SPLIT_TEXT);
    let Some(first) = first else {
        return diags;
    };
    let byte = |d: &Diagnostic| d.subject.map_or(0, |at| at.start.byte);
    let Some((file, at)) = diags.0.get(first).map(|d| (d.file.clone(), byte(d))) else {
        return diags;
    };
    let mut open = false;
    diags.0.retain(|d| {
        let it = d.summary == SPLIT_TEXT && d.file == file && !open;
        open |= it;
        it || d.file != file || byte(d) < at
    });
    if let Some(d) = diags.0.iter_mut().find(|d| d.summary == SPLIT_TEXT) {
        d.summary = "A text is not closed".to_owned();
        d.detail = "There is no \" at the end of the text on this line. A text of several lines is written with \\n, or as <<EOT … EOT.".to_owned();
    }
    diags
}

const SPLIT_TEXT: &str = "Invalid multi-line string";

const SINGLE_LINE_HINT: &str = "\n\nHCL single-line blocks take exactly one argument; put each on its own line instead:\n    restart {\n      policy      = \"on_failure\"\n      max_retries = 5\n    }";

/// Go's `addFixHints` for the single-line block mistake. (The "Unsupported attribute" hint needs the
/// expression and its context, and is added where the expression is evaluated: `crate::eval`.)
fn add_fix_hints(mut diags: Diagnostics) -> Diagnostics {
    for d in &mut diags.0 {
        if d.summary.contains("single-argument block") && !d.detail.contains("own line") {
            d.detail.push_str(SINGLE_LINE_HINT);
        }
    }
    diags
}

/// Go's `nearest`: the closest candidate within an edit distance of 3, the first of equals.
pub fn nearest(s: &str, candidates: &[String]) -> Option<String> {
    let mut best: Option<(&String, usize)> = None;
    for c in candidates {
        let d = levenshtein(s, c);
        if best.is_none_or(|(_, bd)| d < bd) {
            best = Some((c, d));
        }
    }
    best.filter(|(_, d)| *d <= 3).map(|(c, _)| c.clone())
}

pub use doze_hcl::near::distance as levenshtein;
