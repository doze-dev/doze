//! Rule 2, say it once: what is worth knowing but is not the answer (the registry is down and a cached copy was used;
//! a module this doze cannot run yet) is collected for the run, deduplicated, and printed once, last, one line each.
//! Under `--json` the same lines are the envelope's `warnings`.

/// The run's notices, in the order they were first raised.
#[derive(Debug, Default)]
pub struct Notices {
    lines: Vec<String>,
    /// Those of them that are of data which something starts without.
    data: Vec<String>,
}

impl Notices {
    /// Raises a notice; the same words twice are said once.
    pub fn add(&mut self, line: impl Into<String>) {
        let line = line.into();
        if !self.lines.contains(&line) {
            self.lines.push(line);
        }
    }

    /// Raises a notice of data that something starts without: a program shows it until a person has read it.
    pub fn add_data(&mut self, line: impl Into<String>) {
        let line = line.into();
        self.add(line.clone());
        if !self.data.contains(&line) {
            self.data.push(line);
        }
    }

    /// What was foreseen (`was`) is said as it came to be (`is`).
    pub fn instead(&mut self, was: &[String], is: &[String]) {
        self.lines.retain(|l| !was.contains(l) || is.contains(l));
        for line in is {
            self.add(line);
        }
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn data(&self) -> &[String] {
        &self.data
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F2: the Go CLI printed one registry failure three to five times per command.
    #[test]
    fn the_same_notice_is_said_once() {
        let mut n = Notices::default();
        n.add("the module registry can't be reached");
        n.add("using cached viewdb 0.2.1");
        n.add("the module registry can't be reached");
        assert_eq!(n.lines().len(), 2);
    }
}
