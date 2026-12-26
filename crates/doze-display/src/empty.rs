//! The screen of a folder with no doze.hcl yet: three ways to start, in the order they are offered.

/// One way to start: its title and a line on what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice {
    /// The title.
    pub title: &'static str,
    /// What it does.
    pub what: &'static str,
}

/// The three ways to start, in order: from what the project says, a recipe from the website, or an empty file.
pub const EMPTY_CHOICES: [Choice; 3] = [
    Choice {
        title: "Set it up from this repo",
        what: "reads go.mod, package.json, compose files and writes a doze.hcl",
    },
    Choice {
        title: "Add one thing",
        what: "opens the recipes in your browser: blocks to copy into doze.hcl",
    },
    Choice {
        title: "Start with an empty file",
        what: "writes a short doze.hcl, with comments, to fill in",
    },
];

/// What the first choice says instead when the project has nothing doze recognises.
pub const EMPTY_NOTHING_FOUND: &str = "nothing here it recognises; pick another way";

/// What "start with an empty file" writes: the kinds of block and what each is for, with nothing declared.
pub const STARTER_FILE: &str = r#"# doze.hcl: what this project runs, and what it needs.
#
#   app       "name" { run = "..." }        your code
#   container "name" { image = "..." }      a database, or any other image
#   module    kafka "name" { }              from the doze registry
#   service   "name" { run = "..." }        anything else
#   task      "name" { run = "..." }        runs once, then gets out of the way
#
# Whole blocks to copy: https://doze-dev.com/recipes/
# Then: doze up

stack = "my-project"
"#;
