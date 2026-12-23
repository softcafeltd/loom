//! Bruno's `.bru` text, read into the shape of its JSON export.

use serde_json::{Map, Value, json};

const METHODS: [&str; 9] = [
    "get", "post", "put", "patch", "delete", "options", "head", "connect", "trace",
];
const LONG_TEXT: &str = "'''";

struct Block<'a> {
    name: &'a str,
    lines: Vec<&'a str>,
}

struct Pair {
    key: String,
    value: String,
    enabled: bool,
}

/// A request, folder or collection file. The error is for the user.
pub(super) fn item(source: &str) -> Result<Value, String> {
    let mut item = Map::new();
    let mut request = Map::new();
    let mut body = Map::new();
    let mut auth = Map::new();
    let mut script = Map::new();
    let mut params = Vec::new();
    for block in blocks(source)? {
        let pairs = || pairs(&block.lines);
        match block.name {
            "meta" => item.extend(fields(pairs())),
            "http" => request.extend(fields(pairs())),
            name if METHODS.contains(&name) => {
                request.insert("method".to_owned(), json!(name.to_uppercase()));
                request.extend(fields(pairs()));
            }
            "query" | "params:query" => params.extend(rows(pairs(), Some("query"))),
            "params:path" => params.extend(rows(pairs(), Some("path"))),
            "headers" => {
                request.insert("headers".to_owned(), rows(pairs(), None).into());
            }
            "auth" => auth.extend(fields(pairs())),
            "body" | "body:json" => {
                body.insert("json".to_owned(), json!(content(&block.lines)));
            }
            "body:text" | "body:xml" | "body:sparql" => {
                let kind = block.name.trim_start_matches("body:");
                body.insert(kind.to_owned(), json!(content(&block.lines)));
            }
            "body:graphql" => {
                body.insert("query".to_owned(), json!(content(&block.lines)));
            }
            "body:graphql:vars" => {
                body.insert("variables".to_owned(), json!(content(&block.lines)));
            }
            "body:form-urlencoded" => {
                body.insert("formUrlEncoded".to_owned(), rows(pairs(), None).into());
            }
            "body:multipart-form" => {
                body.insert("multipartForm".to_owned(), rows(pairs(), None).into());
            }
            "body:file" => {
                body.insert("file".to_owned(), rows(pairs(), None).into());
            }
            "vars" | "vars:pre-request" => {
                item.insert("variables".to_owned(), rows(pairs(), None).into());
            }
            "vars:post-response" => {
                item.insert("extracted".to_owned(), rows(pairs(), None).into());
            }
            "vars:secret" => {
                let names: Vec<Value> = block
                    .lines
                    .iter()
                    .map(|line| line.trim().trim_end_matches(','))
                    .filter(|name| !name.is_empty() && !name.starts_with('@'))
                    .map(|name| json!({ "name": name.trim_start_matches('~'), "enabled": !name.starts_with('~') }))
                    .collect();
                item.insert("secrets".to_owned(), names.into());
            }
            "assert" => {
                request.insert("assertions".to_owned(), rows(pairs(), None).into());
            }
            "script:pre-request" => {
                script.insert("req".to_owned(), json!(content(&block.lines)));
            }
            "script:post-response" => {
                script.insert("res".to_owned(), json!(content(&block.lines)));
            }
            "tests" => {
                request.insert("tests".to_owned(), json!(content(&block.lines)));
            }
            "settings" => {
                item.insert("settings".to_owned(), fields(pairs()).into());
            }
            name => {
                if let Some(kind) = name.strip_prefix("auth:") {
                    auth.insert(kind.to_owned(), fields(pairs()).into());
                }
            }
        }
    }
    let graphql = json!({ "query": body.remove("query"), "variables": body.remove("variables") });
    body.insert("graphql".to_owned(), graphql);
    let modes = |value: Option<Value>| value.and_then(|v| v.as_str().map(str::to_owned));
    let body_mode = modes(request.remove("body")).unwrap_or_else(|| "none".to_owned());
    body.insert("mode".to_owned(), json!(body_mode));
    if let Some(mode) = modes(request.remove("auth")) {
        auth.insert("mode".to_owned(), json!(mode));
    }
    request.insert("body".to_owned(), body.into());
    request.insert("auth".to_owned(), auth.into());
    request.insert("params".to_owned(), params.into());
    request.insert("script".to_owned(), script.into());
    item.insert("request".to_owned(), request.into());
    Ok(item.into())
}

fn blocks(source: &str) -> Result<Vec<Block<'_>>, String> {
    let mut blocks = Vec::new();
    let mut open: Option<(Block<'_>, &str, usize)> = None;
    for (number, line) in source.lines().enumerate() {
        let trimmed = line.trim_end();
        match &mut open {
            Some((block, close, _)) if trimmed != *close => block.lines.push(line),
            Some(_) => blocks.extend(open.take().map(|(block, ..)| block)),
            None if trimmed.trim().is_empty() || trimmed.starts_with('@') => {}
            None => {
                let (name, close) = match (trimmed.strip_suffix('{'), trimmed.strip_suffix('[')) {
                    (Some(name), _) => (name, "}"),
                    (_, Some(name)) => (name, "]"),
                    _ => return Err(format!("line {} isn't the start of a block", number + 1)),
                };
                let block = Block {
                    name: name.trim(),
                    lines: Vec::new(),
                };
                open = Some((block, close, number + 1));
            }
        }
    }
    match open {
        Some((block, close, line)) => Err(format!(
            "the block \"{}\" on line {line} has no closing \"{close}\"",
            block.name
        )),
        None => Ok(blocks),
    }
}

fn content(lines: &[&str]) -> String {
    indented_by(lines, 2)
}

fn indented_by(lines: &[&str], indent: usize) -> String {
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| {
            let spaces = line.len() - line.trim_start_matches(' ').len();
            line.get(spaces.min(indent)..).unwrap_or_default()
        })
        .collect();
    lines.join("\n")
}

fn pairs(lines: &[&str]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut at = 0;
    while let Some(line) = lines.get(at).map(|line| line.trim()) {
        at += 1;
        if line.is_empty() {
            continue;
        }
        if is_annotation(line) {
            if line.matches(LONG_TEXT).count() == 1 {
                at = after_long_text(lines, at);
            }
            continue;
        }
        let Some((key, value, enabled)) = key_and_value(line) else {
            continue;
        };
        let value = match value {
            "[" => {
                let rest = lines.get(at..).unwrap_or_default();
                let length = rest.iter().position(|line| line.trim() == "]");
                at += length.map_or(rest.len(), |length| length + 1);
                continue;
            }
            LONG_TEXT => {
                let end = after_long_text(lines, at);
                let inside = lines.get(at..end.saturating_sub(1)).unwrap_or_default();
                let suffix = lines
                    .get(end.saturating_sub(1))
                    .and_then(|line| line.trim().strip_prefix(LONG_TEXT))
                    .unwrap_or_default();
                at = end;
                indented_by(inside, 4) + suffix
            }
            value => value.to_owned(),
        };
        pairs.push(Pair {
            key,
            value,
            enabled,
        });
    }
    pairs
}

fn after_long_text(lines: &[&str], from: usize) -> usize {
    let rest = lines.get(from..).unwrap_or_default();
    let end = rest.iter().position(|line| line.contains(LONG_TEXT));
    from + end.map_or(rest.len(), |end| end + 1)
}

fn is_annotation(line: &str) -> bool {
    line.strip_prefix('@').is_some_and(|rest| {
        let name = rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
        name.is_empty() || name.starts_with('(')
    })
}

fn key_and_value(line: &str) -> Option<(String, &str, bool)> {
    let (line, enabled) = match line.strip_prefix('~') {
        Some(line) => (line, false),
        None => (line, true),
    };
    let line = line.strip_prefix('@').unwrap_or(line);
    if let Some(quoted) = line.strip_prefix('"') {
        let mut is_escaped = false;
        let end = quoted.find(|c: char| {
            let ends = c == '"' && !is_escaped;
            is_escaped = c == '\\' && !is_escaped;
            ends
        })?;
        let (key, rest) = quoted.split_at(end);
        let value = rest.strip_prefix('"')?.trim_start().strip_prefix(':')?;
        return Some((key.replace("\\\"", "\""), value.trim(), enabled));
    }
    let (key, value) = line.split_once(':')?;
    Some((key.trim().to_owned(), value.trim(), enabled))
}

fn fields(pairs: Vec<Pair>) -> Map<String, Value> {
    pairs
        .into_iter()
        .filter(|pair| pair.enabled)
        .map(|pair| (pair.key, Value::String(pair.value)))
        .collect()
}

fn rows(pairs: Vec<Pair>, kind: Option<&str>) -> Vec<Value> {
    pairs
        .into_iter()
        .map(|pair| {
            let mut row = Map::new();
            row.insert("name".to_owned(), json!(pair.key));
            row.insert("value".to_owned(), json!(pair.value));
            row.insert("enabled".to_owned(), json!(pair.enabled));
            if let Some(kind) = kind {
                row.insert("type".to_owned(), json!(kind));
            }
            Value::Object(row)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annotations_quotes_long_values_and_lists_are_read() {
        let source = "meta {\n  name: A: b\n  tags: [\n    x\n  ]\n  seq: 2\n}\n\npost {\n  url: https://x.io/a?b=1\n  body: json\n  auth: none\n}\n\nheaders {\n  @description('''\n    one: two\n  ''')\n  @description('a: b')\n  a: 1\n  ~\"b: \\\"c\\\"\": 2\n  long: '''\n    first\n      second\n  '''\n}\n\nbody:json {\n  {\n    \"a\": {}\n  }\n}\n";
        let item = item(source).unwrap();
        assert_eq!(item["name"], "A: b");
        assert_eq!(item["seq"], "2");
        let request = &item["request"];
        assert_eq!(request["method"], "POST");
        assert_eq!(request["body"]["json"], "{\n  \"a\": {}\n}");
        assert_eq!(
            request["headers"],
            json!([
                { "name": "a", "value": "1", "enabled": true },
                { "name": "b: \"c\"", "value": "2", "enabled": false },
                { "name": "long", "value": "first\n  second", "enabled": true },
            ])
        );
    }

    #[test]
    fn a_broken_file_says_where() {
        assert_eq!(
            item("meta {\n  name: a\n").unwrap_err(),
            "the block \"meta\" on line 1 has no closing \"}\""
        );
        assert_eq!(
            item("\nhello").unwrap_err(),
            "line 2 isn't the start of a block"
        );
    }
}
