mod captures;
mod clash;
mod history;

#[cfg(test)]
pub(in crate::app::update) use captures::write as write_captures;

use std::fmt::Write as _;

use iced::Task;
use loom_formats::import::swagger::Syntax;

use crate::app::AppState;
use crate::message::{AppMsg, ImportMsg, Message};
use crate::services::import::{ImportOutcome, ImportedSpec, bruno, bruno_folder};
use crate::state::export::{HarExport, PendingExport};
use crate::state::sidebar::Added;

#[expect(
    clippy::too_many_lines,
    reason = "one exhaustive match, a line or two for each message"
)]
pub(super) fn handle(state: &mut AppState, msg: ImportMsg) -> Task<Message> {
    match msg {
        ImportMsg::ImportCollectionFile => {
            state.import_dialog_open = false;
            pick_collection_file(state.har_options, state.keeps_imported_spec)
        }
        ImportMsg::OpenExportDialog(col_id) => {
            state.export_dialog_collection = Some(col_id);
            state.sidebar.export_include_secrets = false;
            state.sidebar.context_menu = None;
            Task::none()
        }
        ImportMsg::ExportIncludeSecretsToggled => {
            state.sidebar.export_include_secrets = !state.sidebar.export_include_secrets;
            Task::none()
        }
        ImportMsg::CloseExportDialog => {
            state.export_dialog_collection = None;
            Task::none()
        }
        ImportMsg::ExportCollectionJson(col_id) => export_collection(state, &col_id, Format::Loom),
        ImportMsg::ExportCollection(col_id) => export_collection(state, &col_id, Format::Postman),
        ImportMsg::ExportOpenApi(col_id, syntax) => export_openapi(state, &col_id, syntax),
        ImportMsg::ExportAllCollections => export_all_collections(state),
        ImportMsg::AttachSpec(collection_id) => {
            state.sidebar.context_menu = None;
            pick_spec_file(collection_id)
        }
        ImportMsg::SpecPicked {
            collection_id,
            name,
            source,
        } => spec_picked(state, &collection_id, &name, source),
        ImportMsg::DetachSpec(collection_id) => detach_spec(state, &collection_id),
        ImportMsg::CollectionsImported(outcome) => {
            clash::add(state, outcome, Added::default());
            Task::none()
        }
        ImportMsg::EnvironmentImported(imported) => {
            import_environment(state, imported);
            Task::none()
        }
        ImportMsg::GlobalsImported(imported) => {
            import_globals(state, imported);
            Task::none()
        }
        ImportMsg::ExportEnvironment(id, include_secrets) => {
            export_environment(state, &id, include_secrets)
        }
        ImportMsg::HarRepeatsToggled => {
            state.har_options.skip_repeats = !state.har_options.skip_repeats;
            Task::none()
        }
        ImportMsg::HarStaticFilesToggled => {
            state.har_options.skip_static = !state.har_options.skip_static;
            Task::none()
        }
        ImportMsg::KeepSpecToggled => {
            state.keeps_imported_spec = !state.keeps_imported_spec;
            Task::none()
        }
        ImportMsg::HarExportOpened => {
            state.har_export = Some(HarExport::default());
            Task::none()
        }
        ImportMsg::HarExportSecretsToggled => {
            if let Some(export) = &mut state.har_export {
                export.include_secrets = !export.include_secrets;
            }
            Task::none()
        }
        ImportMsg::HarExportClosed => {
            state.har_export = None;
            Task::none()
        }
        ImportMsg::HarExportConfirmed => match state.har_export.take() {
            Some(HarExport {
                include_secrets,
                captures: Some(captures),
            }) => captures::write(captures, include_secrets),
            Some(export) => history::read(state, export.include_secrets),
            None => Task::none(),
        },
        ImportMsg::CapturesExported {
            text,
            include_secrets,
        } => captures::save(state, text, include_secrets),
        ImportMsg::HistoryExportRead {
            entries,
            include_secrets,
        } => history::save(state, entries, include_secrets),
        ImportMsg::HeldExportConfirmed => match state.pending_export.take() {
            Some(held) => save_text(held.file_name, held.title, held.text),
            None => Task::none(),
        },
        ImportMsg::HeldExportCancelled => {
            state.pending_export = None;
            Task::none()
        }
        ImportMsg::ClashResolved(choice) => {
            clash::resolve(state, choice);
            Task::none()
        }
        ImportMsg::ExportDone(path) => {
            state.status_message = Some(format!("Exported to {path}"));
            Task::none()
        }
        ImportMsg::ExportFailed(e) => {
            state.status_message = Some(format!("Export failed: {e}"));
            Task::none()
        }
        ImportMsg::Error(e) => {
            state.status_message = Some(format!("Import error: {e}"));
            Task::none()
        }
    }
}

fn export_all_collections(state: &mut AppState) -> Task<Message> {
    let all: Vec<crate::domain::group::ImportedCollection> = state
        .collections
        .iter()
        .map(|c| crate::app::tree::collection_from_state(state, c))
        .collect();
    if all.is_empty() {
        state.status_message =
            Some("Nothing to export yet. Create or import a collection first.".to_owned());
        return Task::none();
    }
    let json = match crate::services::import::native_export_all(
        &all,
        crate::services::import::ExportOptions::default(),
    ) {
        Ok(json) => json,
        Err(e) => return export_failed(state, &e),
    };
    let file_name = "loom-collections.json".to_owned();
    save_without_secrets(state, &all, file_name, "Export All Collections", json)
}

fn spec_picked(
    state: &mut AppState,
    collection_id: &str,
    name: &str,
    source: String,
) -> Task<Message> {
    state.status_message = Some(
        match state.attach_spec(collection_id, name.to_owned(), source) {
            Ok(_) => format!("Responses of this collection are now checked against {name}"),
            Err(e) => format!("Couldn't use {name} as an API spec: {e}"),
        },
    );
    Task::none()
}

fn detach_spec(state: &mut AppState, collection_id: &str) -> Task<Message> {
    state.sidebar.context_menu = None;
    if state.detach_spec(collection_id) {
        state.status_message =
            Some("API spec detached: responses are no longer checked against it".to_owned());
    }
    Task::none()
}

fn export_environment(state: &mut AppState, id: &str, include_secrets: bool) -> Task<Message> {
    state.sidebar.context_menu = None;
    let Some(environment) = state.environments.iter().find(|e| e.id == id) else {
        return Task::none();
    };
    let json = crate::services::import::postman_environment::export(environment, include_secrets);
    let file_name = format!("{}.postman_environment.json", environment.name);
    let title = "Export Postman Environment";
    if include_secrets {
        return save_text(file_name, title, json);
    }
    save_without_secrets(state, &[], file_name, title, json)
}

#[derive(Debug, Clone, Copy)]
enum Format {
    Postman,
    Loom,
}

/// What a Postman file can't hold of a collection with `flows` flows and
/// `sockets` requests made for another protocol than HTTP.
fn lost_in_postman(flows: usize, sockets: usize) -> Option<String> {
    let flows = match flows {
        0 => None,
        1 => Some("1 flow isn't in the Postman file".to_owned()),
        n => Some(format!("{n} flows aren't in the Postman file")),
    };
    let sockets = match sockets {
        0 => None,
        1 => Some("1 request that isn't HTTP is a plain GET in the Postman file".to_owned()),
        n => Some(format!(
            "{n} requests that aren't HTTP are plain GETs in the Postman file"
        )),
    };
    let lost: Vec<String> = flows.into_iter().chain(sockets).collect();
    (!lost.is_empty()).then(|| {
        format!(
            "{}. Export as Loom JSON to keep everything.",
            lost.join("; ")
        )
    })
}

/// Closes the Export dialog and saves the collection in `format`, with
/// secrets only when the dialog's switch was on.
fn export_collection(state: &mut AppState, col_id: &str, format: Format) -> Task<Message> {
    state.export_dialog_collection = None;
    let (collection, json) = match exported(state, col_id, format) {
        Some(Ok(exported)) => exported,
        Some(Err(e)) => return export_failed(state, &e),
        None => return Task::none(),
    };
    if matches!(format, Format::Postman)
        && let Some(lost) = lost_in_postman(
            collection.flows.len(),
            state.requests.get(col_id).map_or(0, |requests| {
                requests.iter().filter(|r| !r.protocol.is_http()).count()
            }),
        )
    {
        state.status_message = Some(lost);
    }
    let name = &collection.collection.name;
    let (file_name, title) = match format {
        Format::Postman => (
            format!("{name}.postman_collection.json"),
            "Export Postman Collection",
        ),
        Format::Loom => (format!("{name}.loom.json"), "Export Loom Collection"),
    };
    if state.sidebar.export_include_secrets {
        return save_text(file_name, title, json);
    }
    save_without_secrets(state, &[collection], file_name, title, json)
}

fn export_failed(state: &mut AppState, error: &serde_json::Error) -> Task<Message> {
    state.status_message = Some(format!("Export failed: {error}"));
    Task::none()
}

/// Saves an export meant to hold no secrets. One that still has the value of
/// a secret variable or of a credential in `exported`, say typed into a body
/// or a param, waits for the user to confirm it.
fn save_without_secrets(
    state: &mut AppState,
    exported: &[crate::domain::group::ImportedCollection],
    file_name: String,
    title: &'static str,
    json: String,
) -> Task<Message> {
    let secrets = known_secrets(state, exported).names_in(&json);
    save_or_ask(
        state,
        PendingExport {
            file_name,
            title,
            text: json,
            secrets,
            lost: Vec::new(),
        },
    )
}

/// Saves `export`, after a question when it holds secrets or leaves
/// something out.
fn save_or_ask(state: &mut AppState, export: PendingExport) -> Task<Message> {
    if export.secrets.is_empty() && export.lost.is_empty() {
        return save_text(export.file_name, export.title, export.text);
    }
    state.pending_export = Some(export);
    Task::none()
}

fn export_openapi(state: &mut AppState, col_id: &str, syntax: Syntax) -> Task<Message> {
    state.export_dialog_collection = None;
    let Some(collection) = state.collections.iter().find(|c| c.id == col_id) else {
        return Task::none();
    };
    let collection = crate::app::tree::collection_from_state(state, collection);
    let file = match loom_formats::import::swagger::export(&collection, syntax) {
        Ok(file) => file,
        Err(e) => {
            state.status_message = Some(format!("Export failed: {e}"));
            return Task::none();
        }
    };
    let extension = match syntax {
        Syntax::Json => "json",
        Syntax::Yaml => "yaml",
    };
    let secrets = known_secrets(state, std::slice::from_ref(&collection)).names_in(&file.text);
    save_or_ask(
        state,
        PendingExport {
            file_name: format!("{}.openapi.{extension}", collection.collection.name),
            title: "Export OpenAPI",
            text: file.text,
            secrets,
            lost: file.lost,
        },
    )
}

fn known_secrets(
    state: &AppState,
    exported: &[crate::domain::group::ImportedCollection],
) -> loom_core::leaks::KnownSecrets {
    let mut secrets = loom_core::leaks::KnownSecrets::default();
    for environment in &state.environments {
        secrets.add_environment(environment);
    }
    secrets.add_variables(&state.globals);
    for collection in &state.collections {
        secrets.add_variables(&collection.variables);
    }
    for collection in exported {
        secrets.add_collection(collection);
    }
    secrets
}

fn import_environment(
    state: &mut AppState,
    imported: crate::services::import::postman_environment::ImportedEnvironment,
) {
    let environment = imported.environment;
    let mut summary = format!(
        "Imported environment \"{}\" with {} variable{}",
        environment.name,
        environment.variables.len(),
        if environment.variables.len() == 1 {
            ""
        } else {
            "s"
        }
    );
    for warning in &imported.warnings {
        let _ = write!(summary, ". {warning}");
    }
    add_environment(state, environment);
    state.status_message = Some(summary);
}

/// Adds an imported environment, active only when it is the first.
fn add_environment(
    state: &mut AppState,
    mut environment: crate::domain::environment::AppEnvironment,
) {
    environment.is_active = state.environments.is_empty();
    state.write(vec![loom_core::store::Change::PutEnvironment(
        environment.clone(),
    )]);
    state.environments.push(environment);
}

/// Merges imported globals into the workspace's: a name already there takes
/// the imported row, new names are added at the end.
fn import_globals(
    state: &mut AppState,
    imported: crate::services::import::postman_environment::ImportedGlobals,
) {
    let count = imported.variables.len();
    for variable in imported.variables {
        match state.globals.iter_mut().find(|g| g.key == variable.key) {
            Some(existing) => *existing = variable,
            None => state.globals.push(variable),
        }
    }
    state.write(vec![loom_core::store::Change::PutGlobals(
        state.globals.clone(),
    )]);
    let mut summary = format!(
        "Imported {count} global variable{}",
        if count == 1 { "" } else { "s" }
    );
    for warning in &imported.warnings {
        let _ = write!(summary, ". {warning}");
    }
    state.status_message = Some(summary);
}

pub(in crate::app::update) fn export_requests(
    state: &mut AppState,
    ids: &[String],
) -> Task<Message> {
    let collection = crate::domain::collection::Collection::new("Selected requests".to_owned());
    let requests: Vec<crate::domain::collection::SavedRequest> = ids
        .iter()
        .filter_map(|id| {
            state
                .requests
                .values()
                .flatten()
                .find(|request| &request.id == id)
        })
        .enumerate()
        .map(|(order, request)| {
            let mut copy = request.clone();
            copy.collection_id.clone_from(&collection.id);
            copy.group_id = None;
            copy.sort_order = i64::try_from(order).unwrap_or(i64::MAX);
            copy
        })
        .collect();
    if requests.is_empty() {
        return Task::none();
    }
    let imported = crate::domain::group::ImportedCollection {
        collection,
        requests,
        groups: Vec::new(),
        flows: Vec::new(),
    };
    let json = match crate::services::import::native_export(
        &imported,
        crate::services::import::ExportOptions::default(),
    ) {
        Ok(json) => json,
        Err(e) => return export_failed(state, &e),
    };
    save_without_secrets(
        state,
        &[imported],
        "selected-requests.loom.json".to_owned(),
        "Export Selected Requests",
        json,
    )
}

/// What a picked file turned out to be.
enum Picked {
    Collections(crate::services::import::ImportOutcome),
    Environment(crate::services::import::postman_environment::ImportedEnvironment),
    Globals(crate::services::import::postman_environment::ImportedGlobals),
}

fn read_picked(text: &str, har: loom_formats::har::HarOptions) -> Result<Picked, String> {
    use crate::services::import::postman_environment as environment;
    if environment::looks_like_globals(text) {
        return environment::import_globals(text).map(Picked::Globals);
    }
    if environment::looks_like_environment(text) {
        return environment::import(text).map(Picked::Environment);
    }
    crate::services::import::FormatRegistry::with_har_options(har)
        .import(text)
        .map(Picked::Collections)
}

/// `outcome` with `source` as the spec of its collection, if it is one.
fn with_spec(outcome: ImportOutcome, name: String, source: String) -> ImportOutcome {
    let is_spec = loom_formats::import::swagger::read_spec(&source).is_ok();
    ImportOutcome {
        spec: is_spec.then_some(ImportedSpec { name, source }),
        ..outcome
    }
}

/// The collection and its export as JSON.
fn exported(
    state: &AppState,
    col_id: &str,
    format: Format,
) -> Option<serde_json::Result<(crate::domain::group::ImportedCollection, String)>> {
    let collection = state.collections.iter().find(|c| c.id == col_id)?;
    let imported = crate::app::tree::collection_from_state(state, collection);
    let options = crate::services::import::ExportOptions {
        include_secrets: state.sidebar.export_include_secrets,
    };
    let json = match format {
        Format::Postman => Ok(crate::services::import::postman::export(&imported, options)),
        Format::Loom => crate::services::import::native_export(&imported, options),
    };
    Some(json.map(|json| (imported, json)))
}

fn pick_spec_file(collection_id: String) -> Task<Message> {
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("OpenAPI or Swagger", &["json", "yml", "yaml"])
                .set_title("Attach an OpenAPI or Swagger file to check responses against")
                .pick_file()
                .await?;
            let limit = crate::consts::IMPORT_FILE_LIMIT;
            let name = file.file_name();
            Some(
                match crate::services::files::read_capped(file.path(), limit).await {
                    Ok(bytes) => Ok((
                        collection_id,
                        name,
                        String::from_utf8_lossy(&bytes).into_owned(),
                    )),
                    Err(e) => Err(e.describe(&name, limit)),
                },
            )
        },
        |outcome| match outcome {
            Some(Ok((collection_id, name, source))) => Message::Import(ImportMsg::SpecPicked {
                collection_id,
                name,
                source,
            }),
            Some(Err(e)) => Message::Import(ImportMsg::Error(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

fn pick_collection_file(har: loom_formats::har::HarOptions, keeps_spec: bool) -> Task<Message> {
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("JSON | YAML | HAR", &["json", "yml", "yaml", "har"])
                .set_title("Import a collection or environment")
                .pick_file()
                .await?;
            if let Some(folder) = bruno_folder(file.path()) {
                return Some(read_bruno_folder(folder.to_path_buf()).await);
            }
            let limit = crate::consts::IMPORT_FILE_LIMIT;
            Some(
                match crate::services::files::read_capped(file.path(), limit).await {
                    Ok(bytes) => {
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        read_picked(&text, har).map(|picked| match picked {
                            Picked::Collections(outcome) if keeps_spec => {
                                Picked::Collections(with_spec(outcome, file.file_name(), text))
                            }
                            picked => picked,
                        })
                    }
                    Err(e) => Err(e.describe(&file.file_name(), limit)),
                },
            )
        },
        |outcome| match outcome {
            Some(Ok(Picked::Collections(outcome))) => {
                Message::Import(ImportMsg::CollectionsImported(outcome))
            }
            Some(Ok(Picked::Environment(imported))) => {
                Message::Import(ImportMsg::EnvironmentImported(imported))
            }
            Some(Ok(Picked::Globals(imported))) => {
                Message::Import(ImportMsg::GlobalsImported(imported))
            }
            Some(Err(e)) => Message::Import(ImportMsg::Error(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

/// The whole Bruno collection its `bruno.json` was picked from.
async fn read_bruno_folder(folder: std::path::PathBuf) -> Result<Picked, String> {
    tokio::task::spawn_blocking(move || bruno::import_folder(&folder))
        .await
        .map_err(|e| e.to_string())?
        .map(Picked::Collections)
}

/// Warnings listed in the import summary; the rest are counted.
const WARNINGS_LISTED: usize = 3;

/// "Imported 12 requests, 2 warnings: …", naming what didn't carry over.
fn import_summary(added: Added, warnings: &[String]) -> String {
    let counted = |count: usize, what: &str| {
        let s = if count == 1 { "" } else { "s" };
        format!("{count} {what}{s}")
    };
    let mut summary = format!("Imported {}", counted(added.requests, "request"));
    if added.environments > 0 {
        let _ = write!(
            summary,
            " and {}",
            counted(added.environments, "environment")
        );
    }
    if warnings.is_empty() {
        return summary;
    }
    let s = if warnings.len() == 1 { "" } else { "s" };
    let _ = write!(summary, ", {} warning{s}: ", warnings.len());
    summary.push_str(
        &warnings
            .iter()
            .take(WARNINGS_LISTED)
            .cloned()
            .collect::<Vec<_>>()
            .join("; "),
    );
    if warnings.len() > WARNINGS_LISTED {
        let _ = write!(summary, "; and {} more", warnings.len() - WARNINGS_LISTED);
    }
    summary
}

/// Ask where to save `text`, write it, and report the outcome. Cancelling
/// the dialog is silent; a failed write is reported, never shown as success.
pub(in crate::app::update) fn save_text(
    file_name: String,
    title: &'static str,
    text: String,
) -> Task<Message> {
    let kind = std::path::Path::new(&file_name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("json")
        .to_owned();
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .set_file_name(&file_name)
                .add_filter(kind.to_ascii_uppercase(), &[&kind])
                .set_title(title)
                .save_file()
                .await?;
            let path = file.path().to_path_buf();
            let written = tokio::task::spawn_blocking({
                let path = path.clone();
                move || write_atomically(&path, text.as_bytes())
            })
            .await
            .map_err(std::io::Error::other)
            .and_then(|r| r);
            Some(
                written
                    .map(|()| path.display().to_string())
                    .map_err(|e| format!("{}: {e}", path.display())),
            )
        },
        |outcome| match outcome {
            Some(Ok(path)) => Message::Import(ImportMsg::ExportDone(path)),
            Some(Err(e)) => Message::Import(ImportMsg::ExportFailed(e)),
            None => Message::App(AppMsg::Noop),
        },
    )
}

/// Writes beside `path`, then renames over it, so a failed write never
/// destroys the file being replaced.
fn write_atomically(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let result = std::fs::write(&tmp, bytes).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        // Best effort: the write error is the one worth reporting.
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{Added, import_summary, write_atomically};
    use crate::services::import::ImportOutcome;
    use crate::test_support::TempDir;

    #[test]
    fn a_postman_export_says_what_it_loses() {
        use super::lost_in_postman;
        assert_eq!(lost_in_postman(0, 0), None);
        let both = lost_in_postman(2, 1).unwrap();
        assert!(
            both.starts_with("2 flows aren't in the Postman file; 1 request"),
            "{both}"
        );
        assert!(lost_in_postman(0, 3).unwrap().starts_with("3 requests"));
    }

    #[test]
    fn the_import_summary_names_what_did_not_carry_over() {
        let clean: ImportOutcome = vec![crate::test_support::sample_collection()].into();
        let requests = clean.collections[0].all_requests().len();
        let added = Added {
            requests,
            environments: 0,
        };
        assert_eq!(
            import_summary(added, &[]),
            format!("Imported {requests} requests")
        );
        let one_each = Added {
            requests: 1,
            environments: 1,
        };
        assert_eq!(
            import_summary(one_each, &[]),
            "Imported 1 request and 1 environment"
        );
        let warnings = [
            "PROPFIND imported as GET".to_owned(),
            "Digest auth isn't supported".to_owned(),
        ];
        assert_eq!(
            import_summary(added, &warnings),
            format!(
                "Imported {requests} requests, 2 warnings: PROPFIND imported as GET; Digest auth isn't supported"
            )
        );
        let many: Vec<String> = (1..=5).map(|i| format!("w{i}")).collect();
        assert!(import_summary(added, &many).ends_with("w1; w2; w3; and 2 more"));
    }

    #[test]
    fn environments_of_an_import_are_added_and_kept() {
        let dir = TempDir::new("import-environments");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut outcome: ImportOutcome = vec![crate::test_support::sample_collection()].into();
        outcome.environments = crate::test_support::environments();
        let (names, requests) = (
            outcome
                .environments
                .iter()
                .map(|env| env.name.clone())
                .collect::<Vec<_>>(),
            outcome.collections[0].all_requests().len(),
        );
        let before = state.environments.len();
        let message =
            crate::message::Message::Import(super::ImportMsg::CollectionsImported(outcome));
        let _ = crate::app::update::update(&mut state, message);
        let summary = state.status_message.clone().unwrap();
        let expected = format!("Imported {requests} requests and {} env", names.len());
        assert!(summary.starts_with(&expected), "{summary}");
        assert!(state.environments.iter().filter(|e| e.is_active).count() <= 1);
        drop(state);

        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        let kept: Vec<_> = reloaded.environments[before..]
            .iter()
            .map(|env| env.name.clone())
            .collect();
        assert_eq!(kept, names);
    }

    #[test]
    fn an_openapi_export_says_what_it_leaves_out_and_holds_no_secret() {
        use loom_formats::import::swagger::Syntax;
        let dir = TempDir::new("export-openapi");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut collection = crate::test_support::sample_collection();
        collection.requests[0].auth_type = crate::domain::request::AuthType::Bearer;
        collection.requests[0].bearer_token = "s3cret-token".into();
        collection.requests[0].pre_request_script = "pm.environment.set('a', 1)".into();
        let id = collection.collection.id.clone();
        crate::app::tree::insert_collection(&mut state, &collection);
        for (syntax, extension) in [(Syntax::Json, ".json"), (Syntax::Yaml, ".yaml")] {
            let message = crate::message::Message::Import(super::ImportMsg::ExportOpenApi(
                id.clone(),
                syntax,
            ));
            let _ = crate::app::update::update(&mut state, message);
            let held = state.pending_export.as_ref().expect("scripts are left out");
            assert!(held.file_name.ends_with(extension), "{}", held.file_name);
            assert!(!held.lost.is_empty() && held.secrets.is_empty());
            assert!(!held.text.contains("s3cret-token"));
            assert!(loom_formats::import::swagger::read_spec(&held.text).is_ok());
            std::hint::black_box(crate::ui::layout::view(&state));
            let cancelled = super::ImportMsg::HeldExportCancelled;
            let _ =
                crate::app::update::update(&mut state, crate::message::Message::Import(cancelled));
            assert!(state.pending_export.is_none());
        }
    }

    #[test]
    fn secrets_leave_with_an_export_only_when_the_switch_is_on() {
        let dir = TempDir::new("export-secrets");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut collection = crate::test_support::sample_collection();
        collection.requests[0].auth_type = crate::domain::request::AuthType::Bearer;
        collection.requests[0].bearer_token = "s3cret-token".into();
        let id = collection.collection.id.clone();
        crate::app::tree::insert_collection(&mut state, &collection);
        let send = |state: &mut crate::app::AppState, msg| {
            let _ = crate::app::update::update(state, crate::message::Message::Import(msg));
        };
        send(&mut state, super::ImportMsg::OpenExportDialog(id.clone()));
        for format in [super::Format::Postman, super::Format::Loom] {
            assert!(
                !super::exported(&state, &id, format)
                    .unwrap()
                    .unwrap()
                    .1
                    .contains("s3cret-token"),
                "{format:?} strips by default"
            );
        }
        send(&mut state, super::ImportMsg::ExportIncludeSecretsToggled);
        for format in [super::Format::Postman, super::Format::Loom] {
            assert!(
                super::exported(&state, &id, format)
                    .unwrap()
                    .unwrap()
                    .1
                    .contains("s3cret-token"),
                "{format:?} keeps them when asked"
            );
        }
        send(&mut state, super::ImportMsg::OpenExportDialog(id));
        assert!(
            !state.sidebar.export_include_secrets,
            "every export starts with secrets left out"
        );
    }

    #[test]
    fn a_picked_globals_file_merges_into_the_globals_and_is_saved() {
        let dir = TempDir::new("globals-import");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let mut existing = crate::domain::variable::Variable::new_empty();
        existing.key = "tenant".into();
        existing.value = "old".into();
        state.globals = vec![existing];
        let file = r#"{"_postman_variable_scope": "globals", "values": [
            {"key": "tenant", "value": "acme", "enabled": true},
            {"key": "region", "value": "eu", "enabled": true}
        ]}"#;
        let super::Picked::Globals(imported) =
            super::read_picked(file, Default::default()).expect("reads")
        else {
            panic!("a globals file is neither a collection nor an environment")
        };
        let _ = crate::app::update::update(
            &mut state,
            crate::message::Message::Import(super::ImportMsg::GlobalsImported(imported)),
        );

        let rows: Vec<(&str, &str)> = state
            .globals
            .iter()
            .map(|g| (g.key.as_str(), g.value.as_str()))
            .collect();
        assert_eq!(rows, [("tenant", "acme"), ("region", "eu")]);
        assert!(state.environments.is_empty());
        assert_eq!(
            state.status_message.as_deref(),
            Some("Imported 2 global variables")
        );

        drop(state);
        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(reloaded.globals.len(), 2, "the globals were saved");
    }

    #[test]
    fn a_picked_environment_file_is_added_and_the_first_one_is_active() {
        let dir = TempDir::new("env-import");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let file = r#"{"name": "Staging", "values": [{"key": "base_url", "value": "https://s.test", "enabled": true}]}"#;
        for _ in 0..2 {
            let picked = super::read_picked(file, Default::default()).expect("reads");
            let super::Picked::Environment(imported) = picked else {
                panic!("an environment file is not a collection")
            };
            let _ = crate::app::update::update(
                &mut state,
                crate::message::Message::Import(super::ImportMsg::EnvironmentImported(imported)),
            );
        }
        assert_eq!(state.environments.len(), 2);
        assert!(state.environments[0].is_active && !state.environments[1].is_active);
        assert_ne!(state.environments[0].id, state.environments[1].id);
        assert_eq!(
            state.environments[0].variables["base_url"],
            "https://s.test"
        );
        assert_eq!(
            state.status_message.as_deref(),
            Some("Imported environment \"Staging\" with 1 variable")
        );

        drop(state);
        let reloaded = crate::app::boot::load(dir.path().to_path_buf());
        assert_eq!(reloaded.environments.len(), 2, "saved to the database");
    }

    #[test]
    fn a_collection_file_is_still_read_as_a_collection() {
        let file = r#"{"info": {"name": "c"}, "item": []}"#;
        assert!(matches!(
            super::read_picked(file, Default::default()),
            Ok(super::Picked::Collections(_))
        ));
    }

    #[test]
    fn importing_a_postman_file_reports_its_warnings() {
        let postman = r#"{"info":{"name":"Dav","schema":"https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
            "item":[{"name":"Find","request":{"method":"PROPFIND","url":"https://dav.example/files"}}]}"#;
        let outcome =
            crate::services::import::import_collection(postman).expect("valid Postman file");
        assert!(!outcome.warnings.is_empty(), "PROPFIND has no Loom method");
        let dir = TempDir::new("postman-warnings");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        let _ = crate::app::update::update(
            &mut state,
            crate::message::Message::Import(super::ImportMsg::CollectionsImported(outcome)),
        );
        assert!(
            state
                .status_message
                .as_deref()
                .is_some_and(|m| m.contains("1 warning"))
        );
    }

    #[test]
    fn an_export_replaces_the_file_whole() {
        let dir = TempDir::new("export");
        let path = dir.path().join("out.json");
        std::fs::write(&path, b"old").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(!dir.path().join("out.json.tmp").exists());
    }

    #[test]
    fn a_failed_export_leaves_the_target_alone() {
        let dir = TempDir::new("export-fail");
        let target = dir.path().join("taken");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("keep"), b"data").unwrap();
        assert!(
            write_atomically(&target, b"new").is_err(),
            "a file can't replace a directory"
        );
        assert_eq!(std::fs::read(target.join("keep")).unwrap(), b"data");
        assert!(
            !dir.path().join("taken.tmp").exists(),
            "the temp file is cleaned up"
        );
    }

    #[test]
    fn an_export_that_still_holds_a_secret_waits_for_confirmation() {
        let dir = TempDir::new("export-scan");
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        state.environments = vec![crate::domain::environment::AppEnvironment {
            id: "e".into(),
            name: "Prod".into(),
            variables: [("token".to_owned(), "s3cret \"value\"".to_owned())].into(),
            secret: ["token".to_owned()].into(),
            ..Default::default()
        }];
        let collection = crate::domain::collection::Collection::new("Shop".into());
        let id = collection.id.clone();
        let mut request =
            crate::domain::collection::SavedRequest::new_in(id.clone(), "Orders".into());
        request.body_type = crate::domain::request::BodyType::Text;
        request.body = "typed s3cret \"value\" here".into();
        state.collections = vec![collection];
        state.requests.insert(id.clone(), vec![request]);
        let send = |state: &mut crate::app::AppState, msg| {
            let _ = crate::app::update::update(state, crate::message::Message::Import(msg));
        };
        for export in [
            super::ImportMsg::ExportCollection(id.clone()),
            super::ImportMsg::ExportCollectionJson(id.clone()),
            super::ImportMsg::ExportAllCollections,
        ] {
            send(&mut state, export);
            let held = state.pending_export.as_ref().expect("the export is held");
            assert_eq!(held.secrets, ["token"]);
            std::hint::black_box(crate::ui::layout::view(&state));
            send(&mut state, super::ImportMsg::HeldExportCancelled);
            assert!(state.pending_export.is_none());
        }

        state.requests.get_mut(&id).unwrap()[0].body = "{{token}}".into();
        send(&mut state, super::ImportMsg::ExportCollection(id));
        assert!(state.pending_export.is_none());
    }
}
