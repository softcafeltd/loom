use crate::app::AppState;
use crate::message::{Message, ReportFormat, RunnerMsg};
use iced::Task;

pub(super) fn render_report(state: &AppState, format: ReportFormat) -> Option<String> {
    let runner = state.runner.as_ref()?;
    let suite = state
        .collections
        .iter()
        .find(|c| c.id == runner.collection_id)
        .map_or_else(|| runner.title.clone(), |c| c.name.clone());
    let outcomes: Vec<_> = runner
        .items
        .iter()
        .filter_map(|i| i.result.as_ref().map(|r| r.outcome.clone()))
        .collect();
    let entries: Vec<loom_formats::report::Entry<'_>> = outcomes
        .iter()
        .map(|outcome| loom_formats::report::Entry {
            suite: &suite,
            outcome,
        })
        .collect();
    Some(match format {
        ReportFormat::Json => loom_formats::report::json(&entries),
        ReportFormat::Junit => loom_formats::report::junit(&entries),
        ReportFormat::Har => loom_formats::har::run(&entries, runner.started_at),
        ReportFormat::Html => {
            loom_formats::report::html(&format!("Run of {}", runner.title), &entries)
        }
    })
}

pub(super) fn export(state: &AppState, format: ReportFormat) -> Task<Message> {
    let (Some(runner), Some(report)) = (state.runner.as_ref(), render_report(state, format)) else {
        return Task::none();
    };
    let file_name = format!(
        "{}.{}",
        runner.title.replace(['/', '\\'], "-"),
        format.extension()
    );
    let extension = if format == ReportFormat::Json {
        "json"
    } else {
        format.extension()
    };
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .add_filter(format.filter_name(), &[extension])
                .set_file_name(file_name)
                .set_title("Save the run's report")
                .save_file()
                .await?;
            Some(
                std::fs::write(file.path(), report)
                    .map(|()| file.path().display().to_string())
                    .map_err(|e| e.to_string()),
            )
        },
        |saved| match saved {
            Some(result) => Message::Runner(RunnerMsg::Exported(result)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}
