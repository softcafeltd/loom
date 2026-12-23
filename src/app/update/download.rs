use std::path::PathBuf;
use std::time::Duration;

use iced::Task;
use loom_http::Progress;
use tokio::sync::watch;

use super::request::ask_or_send;
use super::response::suggested_file_name;
use crate::app::AppState;
use crate::jobs::JobKind;
use crate::message::{AppMsg, Message, ResponseMsg};
use crate::state::download::Download;
use crate::state::tabs::RequestTabState;

const PROGRESS_PAUSE: Duration = Duration::from_millis(100);

pub(super) fn pick_file(state: &AppState) -> Task<Message> {
    let tab = state.tabs.active_tab();
    let Some(response) = tab.response.as_ref() else {
        return Task::none();
    };
    let tab_id = tab.id.clone();
    let name = suggested_file_name(response);
    Task::perform(
        async move {
            let file = rfd::AsyncFileDialog::new()
                .set_file_name(&name)
                .set_title("Send again and save the whole response")
                .save_file()
                .await?;
            Some(file.path().to_path_buf())
        },
        move |picked| match picked {
            Some(path) => Message::Response(ResponseMsg::SaveWholeTo {
                tab_id: tab_id.clone(),
                path,
            }),
            None => Message::App(AppMsg::Noop),
        },
    )
}

pub(super) fn start(state: &mut AppState, tab_id: &str, path: PathBuf) -> Task<Message> {
    let Some(index) = state.tabs.tabs.iter().position(|tab| tab.id == tab_id) else {
        return Task::none();
    };
    if state.tabs.active != index {
        state.tabs.switch_to(index);
    }
    state.protection.forget_confirmation(tab_id);
    state.tabs.active_tab_mut().download = Some(Download::to(path));
    ask_or_send(state)
}

pub(crate) fn follow(
    received: watch::Receiver<Progress>,
    generation: u64,
    tab_id: String,
) -> Task<Message> {
    let updates = futures_util::stream::unfold(
        (received, Duration::ZERO),
        |(mut received, pause)| async move {
            tokio::time::sleep(pause).await;
            received.changed().await.ok()?;
            let progress = *received.borrow_and_update();
            Some((progress, (received, PROGRESS_PAUSE)))
        },
    );
    Task::run(updates, move |progress| {
        Message::App(AppMsg::DownloadProgress {
            generation,
            tab_id: tab_id.clone(),
            progress,
        })
    })
}

pub(super) fn progressed(state: &mut AppState, generation: u64, tab_id: &str, progress: Progress) {
    if let Some(tab) = state.tabs.get_mut(tab_id)
        && tab.jobs.is_current(JobKind::Request, generation)
        && let Some(download) = &mut tab.download
    {
        download.progress = progress;
    }
}

/// What to tell the user once `tab` has its response, when that response
/// went to a file.
pub(super) fn finished(tab: &mut RequestTabState) -> Option<String> {
    let download = tab.download.take()?;
    let response = tab.response.as_ref()?;
    response
        .error
        .is_none()
        .then(|| format!("Response saved to {}", download.path.display()))
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader, Write as _};
    use std::net::TcpListener;

    use super::*;
    use crate::message::RequestMsg;
    use crate::test_support::{TempDir, complete, outputs};

    const LARGE: usize = 12_000_000;

    fn serve(length: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/users", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                while lines
                    .next()
                    .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
                {}
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\n\r\n"
                );
                let _ = stream.write_all(&vec![b'x'; length]);
            }
        });
        url
    }

    fn app(folder: &TempDir, url: String) -> AppState {
        let mut state = crate::app::boot::load(folder.path().join("data"));
        state.tabs.active_tab_mut().set_url(url);
        state
    }

    fn handle(state: &mut AppState, message: Message) -> Task<Message> {
        crate::app::update::update(state, message)
    }

    #[test]
    fn a_cut_response_can_be_sent_again_into_a_file_whole() {
        let folder = TempDir::new("app-download");
        let mut state = app(&folder, serve(LARGE));
        let task = handle(&mut state, Message::Request(RequestMsg::Send));
        complete(&mut state, task);
        let tab = state.tabs.active_tab();
        assert!(tab.response.as_ref().unwrap().body_stored);
        let tab_id = tab.id.clone();
        let path = folder.path().join("users.txt");
        let task = handle(
            &mut state,
            Message::Response(ResponseMsg::SaveWholeTo {
                tab_id,
                path: path.clone(),
            }),
        );
        assert!(state.tabs.active_tab().is_loading);
        complete(&mut state, task);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), LARGE as u64);
        let tab = state.tabs.active_tab();
        let response = tab.response.as_ref().unwrap();
        assert!(response.body_stored && response.body.len() < LARGE);
        assert_eq!(response.body_size, LARGE);
        assert!(!tab.is_loading && tab.download.is_none());
        assert_eq!(
            state.status_message,
            Some(format!("Response saved to {}", path.display()))
        );
    }

    #[test]
    fn progress_counts_only_for_the_send_it_belongs_to() {
        let folder = TempDir::new("app-download-progress");
        let mut state = app(&folder, "http://127.0.0.1:9/".to_owned());
        let tab = state.tabs.active_tab_mut();
        let tab_id = tab.id.clone();
        let (generation, _) = tab.jobs.start(JobKind::Request);
        tab.download = Some(Download::to(folder.path().join("a")));
        let arrived = Progress {
            written: 5,
            expected: Some(9),
        };
        let shown = |state: &AppState| state.tabs.active_tab().download.as_ref().unwrap().progress;
        progressed(&mut state, generation + 1, &tab_id, arrived);
        assert_eq!(shown(&state), Progress::default());
        progressed(&mut state, generation, &tab_id, arrived);
        assert_eq!(shown(&state), arrived);
    }

    #[test]
    fn cancelling_or_sending_normally_forgets_the_file() {
        let folder = TempDir::new("app-download-cancel");
        let mut state = app(&folder, "http://127.0.0.1:9/".to_owned());
        let tab_id = state.tabs.active_tab().id.clone();
        for forgetting in [RequestMsg::Abort, RequestMsg::Send] {
            let task = start(&mut state, &tab_id, folder.path().join("a"));
            assert!(state.tabs.active_tab().download.is_some());
            let after = handle(&mut state, Message::Request(forgetting));
            assert!(state.tabs.active_tab().download.is_none());
            drop((outputs(task), after));
        }
        assert!(!folder.path().join("a").exists());
    }

    #[test]
    fn a_failed_save_is_shown_as_a_failure_and_not_as_saved() {
        let folder = TempDir::new("app-download-failed");
        let mut state = app(&folder, serve(10));
        let tab_id = state.tabs.active_tab().id.clone();
        let task = start(&mut state, &tab_id, folder.path().join("missing").join("a"));
        complete(&mut state, task);
        let error = state
            .tabs
            .active_tab()
            .response
            .as_ref()
            .unwrap()
            .error
            .clone();
        assert!(error.unwrap().starts_with("Can't save the response to"));
        assert_ne!(
            state
                .status_message
                .as_deref()
                .map(|m| m.starts_with("Response saved")),
            Some(true)
        );
    }
}
