use loom_core::checks::{Check, Extractor, Op, Subject, VariableScope};

const NUMBER_OPS: [(&str, Op); 2] = [("gt", Op::GreaterThan), ("lt", Op::LessThan)];
const VALUE_OPS: [(&str, Op); 4] = [
    ("eq", Op::Equals),
    ("neq", Op::NotEquals),
    ("contains", Op::Contains),
    ("notContains", Op::NotContains),
];
const OTHER_OPS: [&str; 20] = [
    "gte",
    "lte",
    "in",
    "notIn",
    "length",
    "matches",
    "notMatches",
    "startsWith",
    "endsWith",
    "between",
    "isEmpty",
    "isNotEmpty",
    "isNull",
    "isTruthy",
    "isFalsy",
    "isJson",
    "isNumber",
    "isString",
    "isBoolean",
    "isArray",
];

/// One line of an `assert` block as a check, or `None` when Loom has no
/// check like it.
pub(super) fn check(expression: &str, condition: &str, enabled: bool) -> Option<Check> {
    let subject = subject(expression)?;
    let condition = condition.trim();
    let (word, rest) = condition.split_once(' ').unwrap_or((condition, ""));
    let value = unquoted(rest.trim());
    let (op, expected) = if let Some((_, op)) = VALUE_OPS
        .iter()
        .chain(&NUMBER_OPS)
        .find(|(name, _)| *name == word)
    {
        (*op, value)
    } else if word == "isDefined" {
        (Op::Exists, "")
    } else if word == "isUndefined" {
        (Op::NotExists, "")
    } else if OTHER_OPS.contains(&word) {
        return None;
    } else {
        (Op::Equals, unquoted(condition))
    };
    let mut check = Check::new(subject, op, expected);
    check.enabled = enabled;
    Some(check)
}

/// One line of a `vars:post-response` block, or `None` when its expression
/// is more than a plain path into the response.
pub(super) fn extractor(name: &str, expression: &str, enabled: bool) -> Option<Extractor> {
    let mut extractor = Extractor::new(subject(expression)?, VariableScope::Collection, name);
    extractor.enabled = enabled;
    Some(extractor)
}

fn subject(expression: &str) -> Option<Subject> {
    let expression = expression.trim();
    let expression = expression.strip_prefix('$').unwrap_or(expression);
    let path = expression.strip_prefix("res.")?;
    match path {
        "status" => return Some(Subject::Status),
        "responseTime" => return Some(Subject::Time),
        "body" => return Some(Subject::Body),
        _ => {}
    }
    if let Some(name) = path.strip_prefix("headers") {
        let name = name
            .strip_prefix('.')
            .or_else(|| name.strip_prefix('[')?.strip_suffix(']').map(unquoted))?;
        return is_word(name).then(|| Subject::Header(name.to_owned()));
    }
    let inside = path.strip_prefix("body")?;
    let is_plain = inside.starts_with(['.', '['])
        && inside
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '[' | ']' | '_' | '-'));
    is_plain.then(|| Subject::Json(format!("${inside}")))
}

fn is_word(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

fn unquoted(text: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|quote| text.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_assertions_become_checks_and_others_are_reported() {
        let read = |expression, condition| {
            check(expression, condition, true).map(|c| (c.subject, c.op, c.expected))
        };
        let json = |path: &str| Subject::Json(path.to_owned());
        for (expression, condition, expected) in [
            (
                "res.status",
                "eq 200",
                Some((Subject::Status, Op::Equals, "200")),
            ),
            (
                "$res.status",
                "200",
                Some((Subject::Status, Op::Equals, "200")),
            ),
            (
                "res.body.a[0].b",
                "neq 'x y'",
                Some((json("$.a[0].b"), Op::NotEquals, "x y")),
            ),
            (
                "res.body.message",
                "All is well",
                Some((json("$.message"), Op::Equals, "All is well")),
            ),
            (
                "res.body.id",
                "isDefined",
                Some((json("$.id"), Op::Exists, "")),
            ),
            (
                "res.headers['content-type']",
                "contains json",
                Some((
                    Subject::Header("content-type".to_owned()),
                    Op::Contains,
                    "json",
                )),
            ),
            ("res.body.items", "length 3", None),
            ("res('order.id')", "eq 1", None),
            ("res.body.a.map(x => x)", "eq 1", None),
        ] {
            let expected = expected.map(|(s, op, value)| (s, op, value.to_owned()));
            assert_eq!(
                read(expression, condition),
                expected,
                "{expression} {condition}"
            );
        }
    }
}
