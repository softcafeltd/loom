use iced::Task;

use crate::app::AppState;
use crate::message::{Message, SettingsMsg, TlsOption};
use crate::services::http::TlsPin;
use crate::state::about::CompanyLink;
use crate::state::vault::RecoveryText;

const MIN_ZOOM: f64 = 0.5;
const MAX_ZOOM: f64 = 2.0;

/// Ten years.
const MAX_HISTORY_DAYS: u16 = 3650;

fn apply_theme(state: &mut AppState, idx: usize) {
    state.theme_idx = idx;
    crate::ui::theme::Palette::set_theme_idx(idx);
    for tab in &mut state.tabs.tabs {
        tab.sync_editor_themes();
    }
    let mut editors = vec![
        &mut state.curl_modal_editor,
        &mut state.global_pre_request_editor,
        &mut state.global_test_editor,
    ];
    if let Some(dialog) = state.sidebar.scripts_dialog.as_mut() {
        editors.extend([&mut dialog.pre_request, &mut dialog.test]);
    }
    if let Some(flow) = state.flow_editor.as_mut() {
        editors.push(&mut flow.script);
    }
    let style = crate::ui::theme::Palette::code_editor_style();
    for editor in editors {
        editor.set_theme(style);
    }
}

fn theme_for_mode(mode: iced::theme::Mode) -> usize {
    match mode {
        iced::theme::Mode::Dark => crate::ui::theme::LOOM_DARK,
        iced::theme::Mode::Light | iced::theme::Mode::None => crate::ui::theme::LOOM_LIGHT,
    }
}

fn open_company_link(link: CompanyLink) -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || open::that_detached(link.target()))
                .await
                .is_ok_and(|opened| opened.is_ok())
        },
        move |opened| Message::Settings(SettingsMsg::CompanyLinkOpened(link, opened)),
    )
}

pub(super) fn handle(state: &mut AppState, msg: SettingsMsg) -> Task<Message> {
    match msg {
        SettingsMsg::PageSelected(page) => {
            state.settings_page = Some(page);
            state.about = Default::default();
        }
        SettingsMsg::Closed => state.settings_page = None,
        SettingsMsg::ThemeChanged(idx) => {
            state.appearance_auto = false;
            apply_theme(state, idx);
        }
        SettingsMsg::AppearanceAutomatic => {
            state.appearance_auto = true;
            return iced::system::theme()
                .map(|mode| Message::Settings(SettingsMsg::SystemThemeChanged(mode)));
        }
        SettingsMsg::SystemThemeChanged(mode) => {
            if state.appearance_auto {
                apply_theme(state, theme_for_mode(mode));
            }
        }
        SettingsMsg::LayoutDirectionToggled => state.horizontal_layout = !state.horizontal_layout,
        SettingsMsg::ReduceMotionToggled => {
            state.reduce_motion = !state.reduce_motion;
            crate::ui::animation::set_reduced(state.reduce_motion);
        }
        SettingsMsg::ZoomSelected(scale) => state.ui_scale = scale.clamp(MIN_ZOOM, MAX_ZOOM),
        SettingsMsg::DefaultTimeoutChanged(v) => {
            state.default_timeout_ms = v.trim().parse().unwrap_or(0);
            state.default_timeout_text = v;
        }
        SettingsMsg::GitNameChanged(name) => state.git_user_name = name,
        SettingsMsg::GitEmailChanged(email) => state.git_user_email = email,
        SettingsMsg::GlobalPreRequestScriptEdited(action) => {
            return state
                .global_pre_request_editor
                .update(&action)
                .map(|m| Message::Settings(SettingsMsg::GlobalPreRequestScriptEdited(m)));
        }
        SettingsMsg::GlobalTestScriptEdited(action) => {
            return state
                .global_test_editor
                .update(&action)
                .map(|m| Message::Settings(SettingsMsg::GlobalTestScriptEdited(m)));
        }
        SettingsMsg::TlsOptionToggled(option) => toggle_tls(state, option),
        SettingsMsg::NetworkEdited(field, text) => {
            *state.network_draft.field_mut(field) = text;
            state.network_error = None;
        }
        SettingsMsg::NetworkBrowse(field) => return browse(field),
        SettingsMsg::NetworkApplied => apply_network(state),
        SettingsMsg::NetworkReverted => {
            state.network_draft = state.network.clone();
            state.network_error = None;
        }
        SettingsMsg::VaultRecoveryShown => return show_recovery_key(state),
        SettingsMsg::VaultRecoveryLoaded(loaded) => recovery_key_loaded(state, loaded),
        SettingsMsg::VaultRecoveryHidden => state.vault.recovery_shown = None,
        SettingsMsg::VaultRecoveryCopied => {
            if let Some(text) = &state.vault.recovery_shown {
                return iced::clipboard::write::<Message>(text.0.as_str().to_owned());
            }
        }
        SettingsMsg::VaultImportEdited(text) => {
            *state.vault.import_text = text;
            state.vault.outcome = None;
        }
        SettingsMsg::VaultImported => return import_recovery_key(state),
        SettingsMsg::VaultImportDone(done) => vault_import_done(state, done),
        SettingsMsg::VaultRequireToggled => toggle_required_encryption(state),
        SettingsMsg::HistoryToggled => state.history_off = !state.history_off,
        SettingsMsg::HistoryDaysEdited(text) => set_history_days(state, &text),
        SettingsMsg::HistoryMaskToggled => {
            state.history_keeps_secrets = !state.history_keeps_secrets;
        }
        SettingsMsg::CompanyLinkPressed(link) => {
            state.about.unopened_link = None;
            return open_company_link(link);
        }
        SettingsMsg::CompanyLinkOpened(link, opened) => {
            state.about.unopened_link = (!opened).then_some(link);
        }
        SettingsMsg::CompanyLinkCopied(link) => {
            return iced::clipboard::write(link.address().to_owned());
        }
        SettingsMsg::LicencesToggled => toggle_licences(state),
        SettingsMsg::LicenceOpened(index) => state.about.open_licence = Some(index),
        SettingsMsg::LicenceClosed => state.about.open_licence = None,
        SettingsMsg::ProxyCaExportAsked => return super::capture_ca::export(state),
        SettingsMsg::ProxyCaReadyToExport(result) => {
            return super::capture_ca::ready_to_export(state, result);
        }
        SettingsMsg::ProxyCaReplaceAsked => return super::capture_ca::replace(state),
        SettingsMsg::ProxyCaReplaced(result) => {
            super::capture_ca::finish_replacing(state, result);
            return super::capture::authority_changed(state);
        }
    }
    Task::none()
}

fn toggle_required_encryption(state: &mut AppState) {
    if state.policy.require_encryption {
        return;
    }
    state.vault.require = !state.vault.require;
    if let Some(store) = &state.store {
        store.require_encryption(state.vault.require);
    }
}

fn set_history_days(state: &mut AppState, text: &str) {
    let digits: String = text.chars().filter(char::is_ascii_digit).collect();
    state.history_days = digits
        .parse()
        .map_or(0, |days: u32| u16::try_from(days).unwrap_or(u16::MAX))
        .min(MAX_HISTORY_DAYS);
}

fn toggle_licences(state: &mut AppState) {
    state.about.licences_shown = !state.about.licences_shown;
    state.about.open_licence = None;
}

fn vault_import_done(state: &mut AppState, done: Result<(), String>) {
    state.vault.importing = false;
    if done.is_ok() {
        state.vault.import_text.clear();
    }
    state.vault.outcome =
        Some(done.map(|()| "Recovery key imported. Restart Loom to unlock your data.".to_owned()));
}

fn recovery_key_loaded(state: &mut AppState, loaded: Result<Option<RecoveryText>, String>) {
    match loaded {
        Ok(Some(text)) => state.vault.recovery_shown = Some(text),
        Ok(None) => {
            state.vault.outcome = Some(Err(
                "There is no vault key yet, so there is nothing to recover.".to_owned(),
            ));
        }
        Err(e) => state.vault.outcome = Some(Err(e)),
    }
}

fn show_recovery_key(state: &mut AppState) -> Task<Message> {
    state.vault.outcome = None;
    let keys = state.vault.keys.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                crate::services::storage::vault::export_recovery_key(keys.as_ref())
                    .map(|key| key.map(|text| RecoveryText(std::sync::Arc::new(text))))
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        |loaded| Message::Settings(SettingsMsg::VaultRecoveryLoaded(loaded)),
    )
}

fn import_recovery_key(state: &mut AppState) -> Task<Message> {
    if state.vault.importing || state.vault.import_text.trim().is_empty() {
        return Task::none();
    }
    state.vault.importing = true;
    state.vault.outcome = None;
    let keys = state.vault.keys.clone();
    let data_dir = state.data_dir.clone();
    let text = state.vault.import_text.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                let conn = crate::services::storage::open(&data_dir).map_err(|e| e.to_string())?;
                crate::services::storage::vault::import_recovery_key(&conn, keys.as_ref(), &text)
                    .map_err(|e| e.to_string())
            })
            .await
            .unwrap_or_else(|e| Err(e.to_string()))
        },
        |done| Message::Settings(SettingsMsg::VaultImportDone(done)),
    )
}

/// Uses the edited network settings once a client builds with them; a
/// refusal keeps the settings and client in use and says why.
fn apply_network(state: &mut AppState) {
    match state.build_http_client(&state.network_draft) {
        Ok(client) => {
            state.network = state.network_draft.clone();
            state.network_error = None;
            state.invalidate_http_client();
            state.http_client = std::cell::OnceCell::from(client);
        }
        Err(error) => state.network_error = Some(error),
    }
}

fn browse(field: crate::state::network::NetworkField) -> Task<Message> {
    Task::perform(
        async {
            rfd::AsyncFileDialog::new()
                .add_filter("PEM", &["pem", "crt", "cer", "key"])
                .add_filter("All files", &["*"])
                .set_title("Choose a PEM file")
                .pick_file()
                .await
                .map(|file| file.path().display().to_string())
        },
        move |picked| match picked {
            Some(path) => Message::Settings(SettingsMsg::NetworkEdited(field, path)),
            None => Message::App(crate::message::AppMsg::Noop),
        },
    )
}

fn toggle_tls(state: &mut AppState, option: TlsOption) {
    let tls = &mut state.tls_options;
    match option {
        TlsOption::AcceptInvalidCerts => tls.accept_invalid_certs = !tls.accept_invalid_certs,
        TlsOption::Http1Only => tls.http1_only = !tls.http1_only,
        TlsOption::ForceTls12 => tls.pin = toggled_pin(tls.pin, TlsPin::Tls12),
        TlsOption::ForceTls13 => tls.pin = toggled_pin(tls.pin, TlsPin::Tls13),
    }
    // The client owns its TLS config and pool, so a change needs a new one.
    state.invalidate_http_client();
}

/// Selecting the active pin clears it; selecting another replaces it.
fn toggled_pin(current: TlsPin, selected: TlsPin) -> TlsPin {
    if current == selected {
        TlsPin::Any
    } else {
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::settings::Page;

    fn app() -> (AppState, crate::test_support::TempDir) {
        let dir = crate::test_support::TempDir::new("settings");
        (crate::app::boot::load(dir.path().to_path_buf()), dir)
    }

    fn send(state: &mut AppState, msg: SettingsMsg) -> Task<Message> {
        crate::app::update::update(state, Message::Settings(msg))
    }

    #[test]
    fn automatic_appearance_follows_the_system_until_a_theme_is_picked() {
        use crate::ui::theme::{LOOM_DARK, LOOM_LIGHT};
        use iced::theme::Mode;
        let (mut state, dir) = app();
        assert!(state.appearance_auto, "a first launch follows the system");
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::Dark));
        assert_eq!(state.theme_idx, LOOM_DARK);
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::None));
        assert_eq!(state.theme_idx, LOOM_LIGHT, "no preference reads as light");

        crate::app::session::persist_session(&mut state);
        drop(state);
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(state.appearance_auto, "Automatic survives a restart");

        let _ = send(&mut state, SettingsMsg::ThemeChanged(2));
        assert!(!state.appearance_auto);
        let _ = send(&mut state, SettingsMsg::SystemThemeChanged(Mode::Dark));
        assert_eq!(state.theme_idx, 2, "a picked theme ignores the system");
        let _ = send(&mut state, SettingsMsg::AppearanceAutomatic);
        assert!(state.appearance_auto);
        crate::ui::theme::Palette::set_theme_idx(crate::ui::theme::DEFAULT_THEME);
    }

    #[test]
    fn reduced_motion_survives_a_restart() {
        let (mut state, dir) = app();
        assert!(!state.reduce_motion);
        let _ = send(&mut state, SettingsMsg::ReduceMotionToggled);
        assert!(crate::ui::animation::is_reduced());
        crate::app::session::persist_session(&mut state);
        drop(state);
        crate::ui::animation::set_reduced(false);
        let state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(state.reduce_motion && crate::ui::animation::is_reduced());
        crate::ui::animation::set_reduced(false);
    }

    #[test]
    fn require_encryption_survives_a_restart_and_imports_report_their_outcome() {
        let (mut state, dir) = app();
        let _ = send(&mut state, SettingsMsg::VaultRequireToggled);
        assert!(state.vault.require);
        let _ = send(&mut state, SettingsMsg::VaultImportEdited("abc".into()));
        let _ = send(
            &mut state,
            SettingsMsg::VaultImportDone(Err("This recovery key does not open this data.".into())),
        );
        assert_eq!(
            state.vault.import_text.as_str(),
            "abc",
            "a refused key stays to fix"
        );
        let _ = send(&mut state, SettingsMsg::VaultImportDone(Ok(())));
        assert!(state.vault.import_text.is_empty());
        assert!(matches!(&state.vault.outcome, Some(Ok(m)) if m.contains("Restart")));

        drop(state);
        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(state.vault.require);
        assert!(!state.store.as_ref().unwrap().writable());

        let _ = send(&mut state, SettingsMsg::VaultRequireToggled);
        drop(state);
        let state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(!state.vault.require, "it can be turned off again");
        assert!(state.store.as_ref().unwrap().writable());
    }

    #[test]
    fn history_can_be_off_or_deleted_by_age_and_both_survive_a_restart() {
        const DAY_MS: i64 = 86_400_000;
        let (mut state, dir) = app();
        let entry_of = |age: i64| {
            let request = crate::domain::collection::SavedRequest::new_in("c".into(), "r".into());
            let mut entry = crate::domain::history::HistoryEntry::new(request, 200, 1);
            entry.timestamp -= age * DAY_MS;
            entry
        };
        for age in [0, 6, 8, 40] {
            let entry = entry_of(age);
            state.history.push(entry.summary());
            crate::services::storage::add_history(&state.db(), entry).unwrap();
        }
        let stored = |state: &AppState| {
            crate::services::storage::history_summaries(&state.db(), 10)
                .unwrap()
                .len()
        };

        for typed in ["3", "30", "30 days"] {
            let _ = send(&mut state, SettingsMsg::HistoryDaysEdited(typed.into()));
        }
        assert_eq!(state.history_days, 30);
        assert_eq!(
            (state.history.len(), stored(&state)),
            (4, 4),
            "nothing goes while the number is typed"
        );
        let _ = send(&mut state, SettingsMsg::HistoryToggled);
        crate::app::session::persist_session(&mut state);
        drop(state);

        let mut state = crate::app::boot::load(dir.path().to_path_buf());
        assert!(state.history_off);
        assert_eq!((state.history.len(), stored(&state)), (3, 3));
        let _ = send(&mut state, SettingsMsg::HistoryDaysEdited(String::new()));
        assert_eq!(state.history_days, 0);
    }

    #[test]
    fn the_security_page_renders_for_every_vault_state() {
        use loom_store::vault::{Locked, VaultStatus};
        let (mut state, _dir) = app();
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::Security));
        for status in [
            VaultStatus::Sealed {
                keyring: "memory".into(),
                newly_sealed: false,
            },
            VaultStatus::Plaintext {
                reason: "no OS keyring is available.".into(),
            },
            VaultStatus::Locked(Locked::KeyMismatch),
        ] {
            state.vault.status = Some(status);
            state.vault.recovery_shown = Some(RecoveryText(std::sync::Arc::new(
                loom_store::vault::Zeroizing::new("key".into()),
            )));
            state.capture.ca = Some(crate::state::capture::CaInfo {
                name: "Loom Local Proxy CA 0123abcd".into(),
                fingerprint: "AA:BB".into(),
                cert_pem: String::new(),
                created_at: 0,
            });
            crate::test_window::TestWindow::new().save(&state, "settings_security");
        }
    }

    #[test]
    fn about_shows_the_licences_and_offers_an_address_that_did_not_open() {
        let (mut state, _dir) = app();
        let mut window = crate::test_window::TestWindow::new();
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::About));
        window.save(&state, "settings_about");

        let _ = send(
            &mut state,
            SettingsMsg::CompanyLinkOpened(CompanyLink::Email, false),
        );
        assert_eq!(state.about.unopened_link, Some(CompanyLink::Email));
        window.save(&state, "settings_about_unopened");
        let _ = send(
            &mut state,
            SettingsMsg::CompanyLinkOpened(CompanyLink::Email, true),
        );
        assert_eq!(state.about.unopened_link, None);

        let _ = send(&mut state, SettingsMsg::LicencesToggled);
        assert!(state.about.licences_shown);
        window.save(&state, "settings_licences");
        let _ = send(&mut state, SettingsMsg::LicenceOpened(0));
        window.save(&state, "settings_licence");
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::About));
        assert!(!state.about.licences_shown, "About opens on its overview");
    }

    #[test]
    fn settings_open_on_a_page_and_close() {
        let (mut state, _dir) = app();
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::General));
        assert_eq!(state.settings_page, Some(Page::General));
        assert!(
            state.any_visible_code_editor_focused(),
            "app undo stands down for the script editors"
        );
        let _ = send(&mut state, SettingsMsg::PageSelected(Page::Appearance));
        assert!(!state.any_visible_code_editor_focused());
        let _ = send(&mut state, SettingsMsg::Closed);
        assert_eq!(state.settings_page, None);
    }

    #[test]
    fn zoom_choices_are_clamped_like_the_shortcuts() {
        let (mut state, _dir) = app();
        let _ = send(&mut state, SettingsMsg::ZoomSelected(1.25));
        assert!((state.ui_scale - 1.25).abs() < f64::EPSILON);
        let _ = send(&mut state, SettingsMsg::ZoomSelected(9.0));
        assert!((state.ui_scale - MAX_ZOOM).abs() < f64::EPSILON);
    }

    #[test]
    fn the_identity_is_kept_in_settings_and_never_written_to_git_config() {
        let (mut state, _dir) = app();
        assert_eq!(
            send(&mut state, SettingsMsg::GitNameChanged("Ada".into())).units(),
            0
        );
        assert_eq!(
            send(
                &mut state,
                SettingsMsg::GitEmailChanged("ada@example.invalid".into())
            )
            .units(),
            0
        );
        assert_eq!(
            (state.git_user_name.as_str(), state.git_user_email.as_str()),
            ("Ada", "ada@example.invalid")
        );
    }

    #[test]
    fn the_tls_version_pins_exclude_each_other() {
        let (mut state, _dir) = app();
        let _ = send(
            &mut state,
            SettingsMsg::TlsOptionToggled(TlsOption::ForceTls12),
        );
        let _ = send(
            &mut state,
            SettingsMsg::TlsOptionToggled(TlsOption::ForceTls13),
        );
        assert_eq!(state.tls_options.pin, TlsPin::Tls13);
    }
}
