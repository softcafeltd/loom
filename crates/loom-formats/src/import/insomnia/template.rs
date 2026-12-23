/// `text` with Insomnia's `{{ _.name }}` as Loom's `{{name}}`, and whether
/// it holds something Loom can't work out, such as a `{% response … %}` tag.
pub(super) fn convert(text: &str) -> (String, bool) {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut is_unsupported = false;
    while let Some(open) = rest.find("{{").into_iter().chain(rest.find("{%")).min() {
        let (before, from) = rest.split_at(open);
        out.push_str(before);
        let is_tag = from.starts_with("{%");
        let close = if is_tag { "%}" } else { "}}" };
        let Some(end) = from.find(close) else {
            rest = from;
            break;
        };
        let (whole, after) = from.split_at(end + close.len());
        let inside = from.get(2..end).unwrap_or_default().trim();
        let converted = if is_tag { tag(inside) } else { name(inside) };
        match converted {
            Some(name) => {
                out.push_str("{{");
                out.push_str(name);
                out.push_str("}}");
            }
            None => {
                is_unsupported = true;
                out.push_str(whole);
            }
        }
        rest = after;
    }
    out.push_str(rest);
    (out, is_unsupported)
}

fn name(inside: &str) -> Option<&str> {
    let is_plain = |name: &str| {
        !name.is_empty()
            && !name
                .contains(|c: char| c.is_whitespace() || matches!(c, '|' | '(' | '[' | '{' | '}'))
    };
    let name = inside
        .strip_prefix("_['")
        .and_then(|rest| rest.strip_suffix("']"))
        .or_else(|| {
            inside
                .strip_prefix("_[\"")
                .and_then(|rest| rest.strip_suffix("\"]"))
        })
        .unwrap_or_else(|| inside.strip_prefix("_.").unwrap_or(inside));
    is_plain(name).then_some(name)
}

fn tag(inside: &str) -> Option<&'static str> {
    let mut words = inside.split([' ', ',']).filter(|word| !word.is_empty());
    match (
        words.next()?,
        words.next().map(|word| word.trim_matches(['\'', '"'])),
    ) {
        ("uuid", _) => Some("$guid"),
        ("now", None | Some("iso-8601")) => Some("$isoTimestamp"),
        ("now", Some("unix")) => Some("$timestamp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_and_simple_tags_convert_and_the_rest_is_kept_and_reported() {
        for (from, to, is_unsupported) in [
            ("{{ _.base_url }}/a", "{{base_url}}/a", false),
            (
                "{{base}}{{ _['a-b'] }}{{_.a.b}}",
                "{{base}}{{a-b}}{{a.b}}",
                false,
            ),
            ("{% uuid 'v4' %}", "{{$guid}}", false),
            ("{% now 'unix', '' %}", "{{$timestamp}}", false),
            ("{% now %}", "{{$isoTimestamp}}", false),
            (
                "a {% response 'body', 'x' %}",
                "a {% response 'body', 'x' %}",
                true,
            ),
            ("{{ _.a | upper }}", "{{ _.a | upper }}", true),
            ("{{ open", "{{ open", false),
            ("plain", "plain", false),
        ] {
            assert_eq!(convert(from), (to.to_owned(), is_unsupported), "{from}");
        }
    }
}
