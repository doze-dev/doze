//! The containers whose `env_file` was saved with other variables: a container gets its variables when it is made, so the
//! save waits for `doze up`. The names are said, never a value, nor a line that may be part of a secret (`doze_os::dotenv::said`).

use super::Drift;

impl Drift {
    /// With the containers whose `env_file` was saved with other variables. Every build notes those alike.
    pub(super) fn with_env_files(
        mut self,
        cfg: &doze_config::Config,
        of: std::collections::BTreeMap<String, Vec<String>>,
    ) -> Drift {
        for (name, variables) in of {
            let Some(file) = cfg.instance(&name).and_then(|i| i.container_env_file()) else {
                continue;
            };
            let file = std::path::Path::new(file);
            let near = file.strip_prefix(&cfg.dir).unwrap_or(file);
            let printed = self.changes.iter().any(|(n, ..)| *n == name);
            if !printed {
                self.unchanged = self.unchanged.saturating_sub(1);
            } else if self.same_text && self.variables.is_empty() {
                // The print of a shared container has the file's variables in it: nothing else of it changed.
                self.changes.retain(|(n, ..)| *n != name);
            }
            // It is there, for it was read just now; and only what is a file is opened.
            let text = doze_os::fs::read_regular(file).unwrap_or_default();
            // Each name was looked at when it was noted, with its value. What stands for another is found in the text.
            let there = doze_os::dotenv::parse(&text);
            let named = |noted: &String| {
                let of = |name: &&String| doze_config::inputs::unnamed(name) == *noted;
                there.keys().find(of).unwrap_or(noted).clone()
            };
            let names: Vec<String> = variables.iter().map(named).collect();
            let said = doze_os::dotenv::said(names.iter().map(|n| (n.as_str(), "set")), &text);
            let near = near.display().to_string();
            self.env_files.push((name, near, said));
        }
        self
    }

    /// The containers whose `env_file` gives them other variables: nothing when none does.
    pub(super) fn env_files_human(&self, p: crate::paint::Paint) -> String {
        if self.env_files.is_empty() {
            return String::new();
        }
        let mut out = String::from(
            "an env_file has other variables than the running daemon started with:\n\n",
        );
        for (name, file, variables) in &self.env_files {
            out.push_str(&format!(
                "  {} {name:<14} {file}  {}\n",
                p.warn("~"),
                p.dim(variables)
            ));
        }
        out.push_str(&format!(
            "\n{}{}{}\n\n",
            p.dim("  a container gets its variables when it is made: "),
            p.cmd("doze up"),
            p.dim(" makes it again (data is kept)")
        ));
        out
    }
}
