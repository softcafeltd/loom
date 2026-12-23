const NAMES_SHOWN: usize = 3;

/// What an import couldn't carry over. Items with the same problem share one
/// line, so a large collection doesn't bury the user in them.
#[derive(Default)]
pub(super) struct Notes {
    problems: Vec<(String, Vec<String>)>,
}

impl Notes {
    pub(super) fn add(&mut self, name: &str, problem: impl Into<String>) {
        let problem = problem.into();
        match self
            .problems
            .iter_mut()
            .find(|(known, _)| *known == problem)
        {
            Some((_, names)) => names.push(name.to_owned()),
            None => self.problems.push((problem, vec![name.to_owned()])),
        }
    }

    pub(super) fn into_warnings(self) -> Vec<String> {
        self.problems
            .into_iter()
            .map(|(problem, names)| format!("{}: {problem}", listed(&names)))
            .collect()
    }
}

fn listed(names: &[String]) -> String {
    let shown: Vec<String> = names
        .iter()
        .take(NAMES_SHOWN)
        .map(|name| format!("\"{name}\""))
        .collect();
    match names.len().saturating_sub(NAMES_SHOWN) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_problem_is_told_once_for_all_its_items() {
        let mut notes = Notes::default();
        for name in ["a", "b", "c", "d", "e"] {
            notes.add(name, "no match in Loom");
        }
        notes.add("a", "left out");
        assert_eq!(
            notes.into_warnings(),
            [
                "\"a\", \"b\", \"c\" and 2 more: no match in Loom",
                "\"a\": left out"
            ]
        );
    }
}
