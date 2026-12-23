use crate::message::{Message, RunnerMsg};
use crate::state::runner::{DataFile, MAX_DATA_ROWS};
use iced::Task;

const MAX_DATA_FILE_BYTES: u64 = 16 * 1024 * 1024;

pub(super) fn pick_data_file() -> Task<Message> {
    Task::perform(
        async {
            let file = rfd::AsyncFileDialog::new()
                .add_filter("Data", &["csv", "json"])
                .set_title("Choose a data file")
                .pick_file()
                .await?;
            let path = file.path().to_path_buf();
            Some(
                tokio::task::spawn_blocking(move || read_data_file(&path))
                    .await
                    .unwrap_or_else(|e| Err(format!("Could not read the data file: {e}"))),
            )
        },
        |picked| match picked {
            Some(result) => Message::Runner(RunnerMsg::DataLoaded(result)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

fn read_data_file(path: &std::path::Path) -> Result<DataFile, String> {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let size = std::fs::metadata(path)
        .map_err(|e| format!("Could not read {name}: {e}"))?
        .len();
    if size > MAX_DATA_FILE_BYTES {
        return Err(format!("{name} is larger than 16 MB"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read {name}: {e}"))?;
    data_file(&name, &text)
}

pub(super) fn data_file(name: &str, text: &str) -> Result<DataFile, String> {
    let rows = loom_core::iteration::parse(name, text).map_err(|e| format!("{name}: {e}"))?;
    if rows.len() > MAX_DATA_ROWS {
        return Err(format!(
            "{name} has {} rows; the runner lists at most {MAX_DATA_ROWS}. Use loom-cli run --data for more",
            rows.len()
        ));
    }
    Ok(DataFile {
        name: name.to_owned(),
        rows,
    })
}
