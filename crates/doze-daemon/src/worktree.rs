//! Two folders that are one project: git worktrees of one repository. Both have the same doze.hcl, and so the same stack
//! name; who starts the second is told that, and how to give it a name of its own that stays out of git.

use std::path::{Path, PathBuf};

/// A project's place in git.
#[derive(Debug, PartialEq, Eq)]
struct Place {
    /// What the worktrees of a repository have in common: its git folder.
    repository: PathBuf,
    /// The top folder of this worktree.
    top: PathBuf,
    /// The project's folder under it.
    under: PathBuf,
}

/// Where `folder` is in git; `None` when it is in no repository, or what is there does not read.
fn place(folder: &Path) -> Option<Place> {
    let folder = std::fs::canonicalize(folder).ok()?;
    let top = folder.ancestors().find(|f| f.join(".git").exists())?;
    let dot = top.join(".git");
    let its = if dot.is_dir() {
        dot
    } else {
        // A worktree's is a file that names its own folder, and that one names the common one.
        let text = std::fs::read_to_string(&dot).ok()?;
        let its = top.join(text.strip_prefix("gitdir:")?.trim());
        match std::fs::read_to_string(its.join("commondir")) {
            Ok(common) => its.join(common.trim()),
            Err(_) => its,
        }
    };
    Some(Place {
        repository: std::fs::canonicalize(its).ok()?,
        under: folder.strip_prefix(top).ok()?.to_owned(),
        top: top.to_owned(),
    })
}

/// The variable that a doze.hcl takes its stack's name from: `stack = env("DOZE_STACK", "shop")`.
fn named_by(hcl: &str) -> Option<&str> {
    let value = hcl.lines().find_map(|l| {
        let rest = l.trim_start().strip_prefix("stack")?;
        rest.trim_start().strip_prefix('=')
    })?;
    let name = value.trim_start().strip_prefix("env(")?.trim_start();
    Some(name.strip_prefix('"')?.split_once('"')?.0).filter(|n| !n.is_empty())
}

/// A name for the stack `stack` in the worktree at `top`: after its folder.
fn suggested(stack: &str, top: &Path) -> String {
    let folder = top.file_name().unwrap_or_default().to_string_lossy();
    let words: Vec<String> = folder
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let folder = words.join("-");
    match folder.strip_prefix(stack) {
        Some(rest) if rest.starts_with('-') => folder,
        // The first worktree is often called as the project is.
        Some("") => format!("{stack}-2"),
        _ if folder.is_empty() => format!("{stack}-2"),
        _ => format!("{stack}-{folder}"),
    }
}

/// How the project in `here` gets a name of its own, when the one in `there`, which has the stack name `stack` too, is
/// the same project in another worktree. `None`: it is another project.
pub(crate) fn own_name(stack: &str, here: &Path, there: &Path) -> Option<String> {
    let (ours, theirs) = (place(here)?, place(there)?);
    if ours.repository != theirs.repository || ours.top == theirs.top || ours.under != theirs.under
    {
        return None;
    }
    let hcl = std::fs::read_to_string(here.join("doze.hcl")).unwrap_or_default();
    let named = named_by(&hcl);
    let write = match named {
        Some(_) => String::new(),
        None => format!("write `stack = env(\"DOZE_STACK\", {stack:?})` in doze.hcl, and "),
    };
    Some(format!(
        "The two are git worktrees of one project. To run both, give this one a name of its own: {write}put `{}={}` in {}",
        named.unwrap_or("DOZE_STACK"),
        suggested(stack, &ours.top),
        here.join(".env").display()
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A folder with a repository in `shop`, its worktree in `shop-returns`, and a project of another in `else`.
    struct Repos(PathBuf);

    impl Repos {
        fn new(tag: &str) -> Repos {
            let root = std::env::temp_dir().join(format!("doze-wt-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let its = root.join("shop/.git/worktrees/shop-returns");
            for dir in [&its, &root.join("shop-returns/web"), &root.join("shop/web")] {
                std::fs::create_dir_all(dir).unwrap();
            }
            std::fs::create_dir_all(root.join("else/.git")).unwrap();
            std::fs::write(its.join("commondir"), "../..\n").unwrap();
            let file = format!("gitdir: {}\n", its.display());
            std::fs::write(root.join("shop-returns/.git"), file).unwrap();
            Repos(root)
        }

        fn said(&self, here: &str, there: &str) -> Option<String> {
            own_name("shop", &self.0.join(here), &self.0.join(there))
        }
    }

    impl Drop for Repos {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_worktree_is_told_the_two_lines_that_name_it() {
        let r = Repos::new("told");
        let said = r.said("shop-returns", "shop").unwrap();
        let env = Path::new("shop-returns").join(".env");
        for want in [
            "git worktrees of one project",
            "`stack = env(\"DOZE_STACK\", \"shop\")` in doze.hcl",
            "`DOZE_STACK=shop-returns` in ",
            env.to_str().unwrap(),
        ] {
            assert!(said.contains(want), "{said}");
        }
        // One whose name comes from outside needs the second alone, with its own variable.
        let hcl = "# ours\nstack = env( \"STACK\", \"shop\")\n";
        std::fs::write(r.0.join("shop-returns/doze.hcl"), hcl).unwrap();
        let said = r.said("shop-returns", "shop").unwrap();
        assert!(said.contains("own: put `STACK=shop-returns` in "), "{said}");
        // Either may be the second, and a project may be further down.
        assert!(r.said("shop", "shop-returns").unwrap().contains("=shop-2`"));
        assert!(r.said("shop/web", "shop-returns/web").is_some());
    }

    #[test]
    fn another_project_is_not_a_worktree() {
        let r = Repos::new("other");
        for (here, there) in [
            ("else", "shop"),
            ("shop", "else"),
            ("shop", "shop/web"),
            ("shop-returns/web", "shop"),
            ("shop", "gone"),
        ] {
            assert_eq!(r.said(here, there), None, "{here} {there}");
        }
    }

    #[test]
    fn a_name_is_made_of_the_folders() {
        for (folder, want) in [
            ("/c/shop-returns", "shop-returns"),
            ("/c/Fix_Checkout", "shop-fix-checkout"),
            ("/c/shop", "shop-2"),
            ("/c/shopping", "shop-shopping"),
            ("/c/é", "shop-2"),
        ] {
            assert_eq!(suggested("shop", Path::new(folder)), want, "{folder}");
        }
    }
}
