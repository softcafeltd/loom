use std::collections::{BTreeSet, HashMap};

use loom_core::domain::{environment::AppEnvironment, variable::Variable};
use loom_core::template::substitute;

const MAX_ROUNDS: usize = 8;
const MAX_VALUE_BYTES: usize = 8 * 1024;

/// One set of variables as a file lists it. A value may name other variables.
#[derive(Default)]
pub(super) struct Scope {
    pub name: String,
    pub values: Vec<(String, String)>,
    pub disabled: Vec<(String, String)>,
    pub secret: BTreeSet<String>,
}

/// `base` as collection variables and each of `scopes` as an environment.
///
/// Loom replaces variables once, so values that name other variables are
/// written out here. An environment then also gets each base value that
/// comes out differently under it.
pub(super) fn split(base: &Scope, scopes: Vec<Scope>) -> (Vec<Variable>, Vec<AppEnvironment>) {
    let shared = written_out(base.values.iter().cloned().collect());
    let variables = base
        .values
        .iter()
        .map(|(key, value)| (key, shared.get(key).unwrap_or(value), true))
        .chain(base.disabled.iter().map(|(key, value)| (key, value, false)))
        .map(|(key, value, enabled)| Variable {
            key: key.clone(),
            value: value.clone(),
            enabled,
            ..Variable::new_empty()
        })
        .collect();
    let environments = scopes
        .into_iter()
        .map(|scope| environment(base, &shared, scope))
        .collect();
    (variables, environments)
}

fn environment(base: &Scope, shared: &HashMap<String, String>, scope: Scope) -> AppEnvironment {
    let own: BTreeSet<&String> = scope.values.iter().map(|(key, _)| key).collect();
    let merged = base.values.iter().chain(&scope.values).cloned().collect();
    let variables = written_out(merged)
        .into_iter()
        .filter(|(key, value)| own.contains(key) || shared.get(key) != Some(value))
        .collect();
    AppEnvironment {
        id: uuid::Uuid::new_v4().to_string(),
        name: scope.name,
        variables,
        disabled: scope.disabled.into_iter().collect(),
        secret: scope.secret,
        is_active: false,
        protected: false,
        color: None,
        allowed_hosts: String::new(),
    }
}

fn written_out(values: HashMap<String, String>) -> HashMap<String, String> {
    let mut lookup = AppEnvironment {
        id: String::new(),
        name: String::new(),
        variables: values,
        disabled: HashMap::new(),
        secret: BTreeSet::new(),
        is_active: false,
        protected: false,
        color: None,
        allowed_hosts: String::new(),
    };
    for _ in 0..MAX_ROUNDS {
        let next: HashMap<String, String> = lookup
            .variables
            .iter()
            .map(|(key, value)| {
                let is_plain = !value.contains("{{") || value.contains("{{$");
                let written = if is_plain || value.contains(&format!("{{{{{key}}}}}")) {
                    value.clone()
                } else {
                    substitute(value, Some(&lookup))
                };
                let fits = written.len() <= MAX_VALUE_BYTES;
                (key.clone(), if fits { written } else { value.clone() })
            })
            .collect();
        if next == lookup.variables {
            break;
        }
        lookup.variables = next;
    }
    lookup.variables
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(name: &str, values: &[(&str, &str)]) -> Scope {
        Scope {
            name: name.to_owned(),
            values: values
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            ..Scope::default()
        }
    }

    #[test]
    fn values_that_name_others_are_written_out_for_each_environment() {
        let base = scope(
            "",
            &[
                ("url", "{{scheme}}://{{host}}"),
                ("scheme", "https"),
                ("page", "1"),
            ],
        );
        let (variables, environments) =
            split(&base, vec![scope("Local", &[("host", "localhost")])]);
        assert_eq!(variables[0].value, "https://{{host}}");
        let local = &environments[0].variables;
        assert_eq!(local["url"], "https://localhost");
        assert_eq!(local["host"], "localhost");
        assert_eq!(local.len(), 2);
    }

    #[test]
    fn values_that_name_each_other_end_and_stay_small() {
        let base = scope(
            "",
            &[("a", "{{b}}{{b}}"), ("b", "{{a}}{{a}}"), ("c", "{{c}}")],
        );
        let (variables, _) = split(&base, Vec::new());
        assert!(variables.iter().all(|v| v.value.len() <= MAX_VALUE_BYTES));
        assert_eq!(variables[2].value, "{{c}}");
    }
}
