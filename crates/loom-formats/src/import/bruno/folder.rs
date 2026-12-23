use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value, json};

use super::lang;
use crate::import::fields::text;
use crate::import::notes::Notes;
use crate::import::tree::MAX_DEPTH;

const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const SKIPPED: [&str; 2] = ["node_modules", ".git"];

/// The `.bru` files and `bruno.json` under `root`, by their path in it.
pub(super) fn read(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let mut files = BTreeMap::new();
    let mut left = MAX_BYTES;
    collect(root, "", 0, &mut left, &mut files)?;
    Ok(files)
}

fn collect(
    folder: &Path,
    prefix: &str,
    depth: usize,
    left: &mut u64,
    files: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let failed = |path: &Path, e: std::io::Error| format!("cannot read {}: {e}", path.display());
    for entry in std::fs::read_dir(folder).map_err(|e| failed(folder, e))? {
        let entry = entry.map_err(|e| failed(folder, e))?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let metadata = entry.metadata().map_err(|e| failed(&path, e))?;
        if metadata.is_dir() {
            if depth <= MAX_DEPTH && !SKIPPED.contains(&name.as_str()) {
                collect(&path, &format!("{prefix}{name}/"), depth + 1, left, files)?;
            }
        } else if metadata.is_file() && is_wanted(prefix, &name) {
            *left = left
                .checked_sub(metadata.len())
                .filter(|_| files.len() < MAX_FILES)
                .ok_or("the folder holds too much for one collection")?;
            let source = std::fs::read_to_string(&path).map_err(|e| failed(&path, e))?;
            files.insert(format!("{prefix}{name}"), source);
        }
    }
    Ok(())
}

fn is_wanted(prefix: &str, name: &str) -> bool {
    let is_bru = Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("bru"));
    is_bru || (prefix.is_empty() && name == "bruno.json")
}

/// The files of a collection folder in the shape of Bruno's JSON export. A
/// `.bru` file that can't be read is left out and named in `notes`.
pub(super) fn exported(
    files: &BTreeMap<String, String>,
    notes: &mut Notes,
) -> Result<Value, String> {
    let config = files.get("bruno.json").ok_or("it has no bruno.json")?;
    let config: Value =
        serde_json::from_str(config).map_err(|e| format!("bruno.json isn't valid JSON: {e}"))?;
    let mut top = Directory::default();
    let mut root = Value::Null;
    let mut environments = Vec::new();
    for (path, source) in files.iter().filter(|(path, _)| *path != "bruno.json") {
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let mut item = match lang::item(source) {
            Ok(item) => item,
            Err(e) => {
                notes.add(path, format!("left out, because {e}"));
                continue;
            }
        };
        if path == "collection.bru" {
            root = item;
        } else if let Some(name) = path.strip_prefix("environments/") {
            environments.push(environment(stem(name), &item));
        } else {
            let mut names: Vec<&str> = path.split('/').collect();
            let file = names.pop().unwrap_or_default();
            let directory = names.into_iter().fold(&mut top, |directory, name| {
                directory.inside.entry(name.to_owned()).or_default()
            });
            if file == "folder.bru" {
                directory.root = item;
            } else {
                if text(&item, "name").is_empty() {
                    item["name"] = json!(stem(file));
                }
                directory.requests.push(item);
            }
        }
    }
    Ok(json!({
        "name": text(&config, "name"),
        "items": top.into_items(),
        "root": root,
        "environments": environments,
    }))
}

#[derive(Default)]
struct Directory {
    root: Value,
    inside: BTreeMap<String, Directory>,
    requests: Vec<Value>,
}

impl Directory {
    fn into_items(self) -> Vec<Value> {
        let folders = self.inside.into_iter().map(|(name, directory)| {
            let title = match text(&directory.root, "name") {
                title if title.is_empty() => name,
                title => title,
            };
            json!({
                "type": "folder",
                "name": title,
                "seq": directory.root.get("seq"),
                "root": directory.root.clone(),
                "items": directory.into_items(),
            })
        });
        folders.chain(self.requests).collect()
    }
}

fn environment(name: &str, item: &Value) -> Value {
    let mut variables: Vec<Value> = item
        .get("variables")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let secrets = item.get("secrets").and_then(Value::as_array);
    for secret in secrets.into_iter().flatten() {
        let mut row: Map<String, Value> = secret.as_object().cloned().unwrap_or_default();
        row.insert("secret".to_owned(), Value::Bool(true));
        variables.push(row.into());
    }
    json!({ "name": name, "variables": variables })
}

fn stem(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}
