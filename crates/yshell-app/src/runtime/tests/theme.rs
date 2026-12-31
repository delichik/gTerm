//! N5 终端主题：外观解析、Settings 外观、Folder/Session 三态覆盖；
//! 命名主题库（内置只读 / 用户可克隆）；以及 D17（只对新开终端生效）。

#![allow(clippy::field_reassign_with_default, clippy::useless_conversion)]

use tempfile::tempdir;
use yshell_config::{
    ConfigDocument, ConfigStore, FolderProfile, LoggingProfile, SessionProfile, TerminalProfile,
};
use yshell_terminal::{TerminalCell, TerminalColor, TerminalPalette};

use crate::runtime::ThemeFieldAction;

use super::*;

fn builtin_palette(catalog: &yshell_config::ThemeCatalog, id: &str) -> TerminalPalette {
    crate::runtime::theme::palette_from_color_theme(
        catalog
            .get_builtin(id)
            .unwrap_or_else(|| panic!("missing shipped theme {id}")),
    )
}

fn store_with_prod_folder(config_dir: &Path) -> ConfigStore {
    let store = ConfigStore::new(config_dir);
    let mut document = ConfigDocument::default();
    let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    root.sessions
        .push(SessionProfile::new("saved-one", "One", "one.example.test"));
    let mut prod = FolderProfile::new("folder-prod", "Prod");
    prod.terminal = Some(TerminalProfile {
        color_scheme: Some("nord".to_owned()),
        ..TerminalProfile::default()
    });
    prod.sessions.push(SessionProfile::new(
        "saved-prod",
        "Prod Box",
        "prod.example.test",
    ));
    root.folders.push(prod);
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    store
}

#[test]
fn palette_resolution_uses_named_theme_and_legacy_overrides() {
    let catalog = yshell_config::ThemeCatalog::default();
    let profile = TerminalProfile {
        color_scheme: Some("dracula".to_owned()),
        foreground: Some("#112233".to_owned()),
        font_family: Some("/tmp/does-not-exist-font.ttf".to_owned()),
        font_size: Some(18),
        backup_font: Some("/tmp/missing-fallback.ttf".to_owned()),
        ..TerminalProfile::default()
    };
    let appearance = crate::runtime::theme::terminal_appearance(&profile, &catalog);
    let dracula = builtin_palette(&catalog, "dracula");
    assert_eq!(
        appearance.palette.foreground,
        TerminalColor::rgb(0x11, 0x22, 0x33)
    );
    assert_eq!(appearance.palette.background, dracula.background);
    assert_eq!(appearance.palette.ansi(1), dracula.ansi(1));
    assert_eq!(appearance.font_size, 18.0);
    assert!(
        !appearance.rejected_fonts.is_empty(),
        "the missing font files must be reported"
    );

    let unknown = TerminalProfile {
        color_scheme: Some("not-a-scheme".to_owned()),
        ..TerminalProfile::default()
    };
    assert_eq!(
        crate::runtime::theme::resolve_palette(&unknown, &catalog),
        yshell_terminal::TerminalPalette::DEFAULT
    );
}

#[test]
fn cold_restart_initial_settings_draft_matches_persisted_terminal_font() {
    // BUG-B4-1: on a cold restart the first Settings Appearance open showed
    // the default draft (DejaVu Sans Mono / 16) even though config + terminals
    // were persisted Consolas/18; only closing/reopening Settings corrected it.
    // The runtime must initialize its Appearance draft from persisted config.
    let temp = tempdir().expect("tempdir");
    let family = {
        let mut runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        runtime.open_settings_appearance();
        let family = runtime
            .settings_appearance
            .font_options()
            .into_iter()
            .find(|label| !label.eq_ignore_ascii_case("DejaVu Sans Mono"))
            .expect("a selectable non-default font family");
        runtime.update_settings_appearance_font_family(&family);
        runtime.update_settings_appearance_font_size("18");
        let saved = runtime.save_settings_all().expect("save settings");
        assert!(!saved.settings_appearance_visible);
        assert_eq!(saved.settings_appearance_font_size_text, "18");
        assert_eq!(saved.settings_appearance_font_family_text, family);
        family
    };

    let mut fresh = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("cold restart runtime");
    let projection = fresh.projection();
    assert_eq!(projection.settings_appearance_font_size_text, "18");
    assert_eq!(projection.settings_appearance_font_family_text, family);
    let index = projection.settings_appearance_font_index;
    assert!(
        index >= 0,
        "cold draft must select the persisted family index"
    );
    assert_eq!(
        projection
            .settings_appearance_font_options
            .get(index as usize)
            .map(String::as_str),
        Some(family.as_str())
    );
    assert!(!projection.settings_appearance_visible);
    // The very first open (no close/reopen cycle) must keep the persisted
    // values and a plain Save must not overwrite them with defaults.
    let opened = fresh.open_settings_appearance();
    assert_eq!(opened.settings_appearance_font_size_text, "18");
    assert_eq!(opened.settings_appearance_font_family_text, family);
    let saved_again = fresh.save_settings_all().expect("save unchanged settings");
    assert_eq!(saved_again.settings_appearance_font_size_text, "18");
    assert_eq!(saved_again.settings_appearance_font_family_text, family);
    assert_eq!(
        fresh.config_document.terminal.font_family.as_deref(),
        Some(family.as_str())
    );
    assert_eq!(fresh.config_document.terminal.font_size, Some(18));
}

#[test]
fn migrate_inline_overrides_creates_user_theme() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    document.terminal = TerminalProfile {
        color_scheme: Some("dracula".to_owned()),
        foreground: Some("#112233".to_owned()),
        ..TerminalProfile::default()
    };
    store.save_all(&document).expect("save");

    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let scheme = runtime
        .config_document
        .terminal
        .color_scheme
        .clone()
        .expect("migrated scheme id");
    assert!(scheme.starts_with("user-"));
    assert!(runtime.config_document.terminal.foreground.is_none());
    assert!(runtime.theme_catalog.contains_user(&scheme));
    let palette = crate::runtime::theme::resolve_palette(
        &runtime.config_document.terminal,
        &runtime.theme_catalog,
    );
    assert_eq!(palette.foreground, TerminalColor::rgb(0x11, 0x22, 0x33));
}

#[test]
fn the_preview_surface_follows_the_previewed_palette() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_settings_appearance();

    // 预览表面底色 = 预览配色的背景（否则浅色配色会露出主题黑底）。
    let palette = runtime.settings_appearance_palette();
    let expected = [
        palette.background.red,
        palette.background.green,
        palette.background.blue,
    ];
    assert_eq!(
        runtime.projection().settings_appearance_preview_background,
        expected
    );

    // 换配色方案后，表面底色跟着换。
    runtime.select_settings_appearance_scheme("nord");
    let palette = runtime.settings_appearance_palette();
    assert_eq!(
        runtime.projection().settings_appearance_preview_background,
        [
            palette.background.red,
            palette.background.green,
            palette.background.blue,
        ]
    );
}

#[test]
fn settings_appearance_form_validates_and_persists() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let opened = runtime.open_settings_appearance();
    assert!(opened.settings_appearance_visible);
    assert_eq!(
        opened.settings_appearance_color_scheme_name_text,
        "gTerm Default"
    );
    assert!(opened.settings_appearance_color_scheme_builtin);
    assert!(opened.settings_appearance_preview.is_some());
    let font_options = &opened.settings_appearance_font_options;
    assert!(
        font_options
            .last()
            .is_some_and(|label| label == "DejaVu Sans Mono"),
        "bundled DejaVu must remain a preset: {font_options:?}"
    );
    // 默认主字体随平台字体集而定；只要求索引落在选项范围内。
    let font_index = opened.settings_appearance_font_index;
    assert!(
        (0..font_options.len() as i32).contains(&font_index),
        "font index {font_index} out of range: {font_options:?}"
    );

    let selected = runtime.select_settings_appearance_scheme("nord");
    assert_eq!(runtime.settings_appearance.color_scheme, "nord");
    // The summary always reflects the *global default*, not the unsaved draft.
    assert_eq!(
        selected.settings_appearance_color_scheme_name_text,
        "gTerm Default"
    );

    runtime.update_settings_appearance_font_size("18");
    let saved = runtime.save_settings_appearance().expect("save appearance");
    assert!(saved
        .settings_appearance_status_text
        .contains("Saved the terminal appearance"));
    assert!(
        !saved.settings_appearance_visible,
        "Save closes the Settings dialog"
    );
    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document
        .terminal;
    assert_eq!(persisted.color_scheme.as_deref(), Some("nord"));
    assert!(persisted.foreground.is_none());
    assert_eq!(persisted.font_size, Some(18));
    assert_eq!(
        persisted.scrollback_lines,
        TerminalProfile::default().scrollback_lines
    );

    runtime.open_settings_appearance();
    runtime.update_settings_appearance_font_size("0");
    let rejected = runtime.save_settings_appearance().expect("save rejected");
    assert!(rejected
        .settings_appearance_status_text
        .contains("appearance.font_size"));
    assert!(
        rejected.settings_appearance_visible,
        "validation failure keeps Settings open"
    );

    runtime.update_settings_appearance_font_size("16");
    runtime.reset_settings_appearance_defaults();
    let reset = runtime.save_settings_appearance().expect("save reset");
    assert!(!reset.settings_appearance_visible);
    assert_eq!(
        reset.settings_appearance_color_scheme_name_text,
        "gTerm Default"
    );
}

#[test]
fn settings_appearance_backup_font_is_single_value() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let first = temp.path().join("first-fallback.ttf");
    let second = temp.path().join("second-fallback.ttf");
    std::fs::write(&first, b"not a real font").expect("write first");
    std::fs::write(&second, b"not a real font").expect("write second");
    let first_text = first.display().to_string();
    let second_text = second.display().to_string();

    // A pasted multi-line value collapses to the first font at the save boundary.
    runtime.update_settings_appearance_backup_font(&format!("{first_text}\n{second_text}"));
    let saved = runtime.save_settings_appearance().expect("save appearance");
    assert_eq!(saved.settings_appearance_backup_font_text, first_text);

    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document
        .terminal;
    assert_eq!(persisted.backup_font.as_deref(), Some(first_text.as_str()));
    let toml = std::fs::read_to_string(ConfigStore::new(temp.path()).config_file()).expect("read");
    assert!(toml.contains("backup_font ="));
    assert!(!toml.contains("fallback_fonts"));

    // The picker replaces the previous value; Clear empties the field.
    runtime.set_settings_appearance_backup_font(&second_text);
    assert_eq!(runtime.settings_appearance.backup_font_text, second_text);
    let cleared = runtime.clear_settings_appearance_backup_font();
    assert_eq!(cleared.settings_appearance_backup_font_text, "");
}

#[test]
fn legacy_fallback_fonts_load_as_one_backup_font() {
    let temp = tempdir().expect("tempdir");
    let config = r#"
schema_version = 2

[terminal]
font_family = "JetBrains Mono"
font_size = 15
fallback_fonts = ["/tmp/first.ttf", "/tmp/second.ttf"]
"#;
    std::fs::write(temp.path().join("config.toml"), config).expect("write config");

    let runtime = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    assert_eq!(
        runtime.config_document.terminal.font_family.as_deref(),
        Some("JetBrains Mono")
    );
    assert_eq!(runtime.config_document.terminal.font_size, Some(15));
    assert_eq!(
        runtime.config_document.terminal.backup_font.as_deref(),
        Some("/tmp/first.ttf")
    );
    // Startup persists the migrated single-value form (one-shot warning).
    let toml = std::fs::read_to_string(temp.path().join("config.toml")).expect("read config");
    assert!(toml.contains("backup_font = \"/tmp/first.ttf\""));
    assert!(!toml.contains("fallback_fonts"));
}

#[test]
fn clone_edit_and_delete_user_theme() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let cloned = runtime
        .clone_color_theme("dracula")
        .expect("clone built-in");
    let user_id = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.selected)
        .expect("selected clone")
        .id
        .clone();
    assert!(user_id.starts_with("user-"));
    assert!(cloned.theme_editor_open);
    assert!(!cloned.theme_editor_builtin);
    assert!(cloned
        .theme_manager_rows
        .iter()
        .any(|row| row.id == user_id && row.selected && !row.builtin));

    runtime.update_theme_editor_role_color("foreground", "#112233");
    let saved_editor = runtime.save_theme_editor().expect("save theme");
    assert!(
        !saved_editor.theme_editor_open,
        "Save Theme closes the theme editor"
    );
    let theme = runtime
        .theme_catalog
        .get_user(&user_id)
        .expect("user theme");
    assert_eq!(theme.foreground, "#112233");

    let listed = runtime.projection();
    assert!(listed
        .theme_manager_rows
        .iter()
        .any(|row: &crate::runtime::ThemeManagerRowData| {
            row.id == user_id && !row.builtin && row.selected
        }));

    runtime.delete_color_theme(&user_id).expect("delete");
    assert!(!runtime.theme_catalog.contains_user(&user_id));
    assert_eq!(runtime.settings_appearance.color_scheme, "yshell-default");
    let after = runtime.projection();
    assert!(after
        .theme_manager_rows
        .iter()
        .any(|row| row.id == "yshell-default" && row.current && row.selected));
}

#[test]
fn theme_manager_lists_builtin_and_user_themes_with_the_default_flagged() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let opened = runtime.open_theme_manager();
    assert!(opened.theme_manager_visible);
    let builtin_count = runtime.theme_catalog.builtin_count();
    assert!(
        builtin_count >= 28,
        "expected shipped themes, got {builtin_count}"
    );
    assert_eq!(
        opened.theme_manager_builtin_count,
        i32::try_from(builtin_count).expect("builtin count")
    );
    assert_eq!(opened.theme_manager_user_count, 0);
    assert_eq!(opened.theme_manager_rows.len(), builtin_count);
    let current = opened
        .theme_manager_rows
        .iter()
        .find(|row| row.current)
        .expect("current default row");
    assert_eq!(current.id, "yshell-default");
    assert!(current.builtin);
    assert!(current.selected);
    assert_eq!(
        opened.theme_manager_selected_index,
        i32::try_from(
            opened
                .theme_manager_rows
                .iter()
                .position(|row| row.id == "yshell-default")
                .expect("default row index")
        )
        .expect("index")
    );
    assert_eq!(opened.theme_manager_default_name_text, "gTerm Default");
    assert!(opened.theme_manager_preview.is_some());

    let cloned = runtime.clone_color_theme("nord").expect("clone built-in");
    let user_id = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.selected)
        .expect("selected clone")
        .id
        .clone();
    assert!(user_id.starts_with("user-"));
    assert_eq!(cloned.theme_manager_user_count, 1);
    assert_eq!(
        cloned.theme_manager_rows.len(),
        opened.theme_manager_rows.len() + 1
    );
    let cloned_row = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.id == user_id)
        .expect("cloned row");
    assert!(!cloned_row.builtin);
    assert!(cloned_row.selected);
    assert!(!cloned_row.current, "cloning must not change the default");
    assert!(cloned.theme_editor_open);
    assert!(!cloned.theme_editor_builtin);
}

#[test]
fn theme_manager_row_selection_updates_preview_and_apply_sets_default() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);
    let opened = runtime.open_theme_manager();
    let dracula_index = opened
        .theme_manager_rows
        .iter()
        .position(|row| row.id == "dracula")
        .expect("dracula row");
    let dracula_index = i32::try_from(dracula_index).expect("index");

    let selected = runtime.select_theme_manager_row(dracula_index);
    assert_eq!(selected.theme_manager_selected_index, dracula_index);
    assert!(!selected.theme_manager_selected_is_default);
    assert!(selected
        .theme_manager_rows
        .iter()
        .any(|row| row.id == "dracula" && row.selected && !row.current));

    let dracula = builtin_palette(&runtime.theme_catalog, "dracula");
    let frame = selected
        .theme_manager_preview
        .as_ref()
        .expect("manager preview frame");
    let columns = u16::try_from(frame.width / frame.cell_width).expect("columns");
    let rows = u16::try_from(frame.height / frame.cell_height).expect("rows");
    assert_eq!(
        frame_cell_pixel(frame, columns - 1, rows - 1),
        color_rgba(dracula.background),
        "row click must preview the selected theme without saving"
    );

    let applied = runtime
        .apply_theme_manager_selection()
        .expect("apply default theme");
    assert_eq!(
        runtime.config_document.terminal.color_scheme.as_deref(),
        Some("dracula")
    );
    assert!(applied.theme_manager_selected_is_default);
    assert_eq!(applied.theme_manager_default_name_text, "Dracula");
    assert!(applied
        .theme_manager_rows
        .iter()
        .any(|row| row.id == "dracula" && row.current && row.selected));

    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document
        .terminal;
    assert_eq!(persisted.color_scheme.as_deref(), Some("dracula"));
}

#[test]
fn theme_manager_clone_edit_and_delete_require_confirmation() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);
    runtime.open_theme_manager();
    let cloned = runtime.clone_color_theme("dracula").expect("clone");
    let user_id = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.selected)
        .expect("selected clone")
        .id
        .clone();
    assert!(cloned.theme_editor_open);

    // Editing the draft re-renders the preview on the same projection.
    let edited = runtime.update_theme_editor_role_color("background", "#112233");
    let frame = edited
        .theme_manager_preview
        .as_ref()
        .expect("preview while editing");
    let columns = u16::try_from(frame.width / frame.cell_width).expect("columns");
    let rows = u16::try_from(frame.height / frame.cell_height).expect("rows");
    assert_eq!(
        frame_cell_pixel(frame, columns - 1, rows - 1),
        color_rgba(TerminalColor::rgb(0x11, 0x22, 0x33)),
        "preview must follow the editor draft"
    );
    let saved = runtime.save_theme_editor().expect("save theme");
    assert!(!saved.theme_editor_open);
    assert!(saved
        .theme_manager_rows
        .iter()
        .any(|row| row.id == user_id && row.name == "Dracula Copy" && !row.builtin));

    // Built-ins never enter the delete-confirmation path.
    let builtin = runtime.request_delete_color_theme("dracula");
    assert!(!builtin.theme_manager_remove_confirm_visible);
    assert!(runtime.delete_color_theme("dracula").is_err());

    // User themes ask first; Cancel keeps the catalog untouched.
    let requested = runtime.request_delete_color_theme(&user_id);
    assert!(requested.theme_manager_remove_confirm_visible);
    assert_eq!(requested.theme_manager_remove_name_text, "Dracula Copy");
    assert_eq!(requested.theme_manager_remove_reference_count, 0);
    let canceled = runtime.cancel_delete_color_theme();
    assert!(!canceled.theme_manager_remove_confirm_visible);
    assert!(runtime.theme_catalog.contains_user(&user_id));

    runtime.request_delete_color_theme(&user_id);
    let deleted = runtime
        .confirm_delete_color_theme()
        .expect("delete confirmed");
    assert!(!runtime.theme_catalog.contains_user(&user_id));
    assert!(!deleted
        .theme_manager_rows
        .iter()
        .any(|row| row.id == user_id));
    assert!(deleted.theme_manager_visible);
    assert_eq!(deleted.theme_manager_user_count, 0);
    assert!(!deleted.theme_manager_remove_confirm_visible);
}

#[test]
fn theme_manager_delete_retargets_references_to_the_default() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_theme_manager();
    runtime.clone_color_theme("nord").expect("clone");
    let user_id = runtime.theme_manager_selection_id();
    runtime
        .apply_theme_manager_selection()
        .expect("apply cloned default");
    // A folder and a saved session also reference the user theme.
    let folder = runtime
        .config_document
        .find_folder_mut("folder-prod")
        .expect("prod folder");
    folder
        .terminal
        .get_or_insert_with(TerminalProfile::default)
        .color_scheme = Some(user_id.clone());
    let session = runtime
        .config_document
        .find_session_mut("saved-prod")
        .expect("prod session");
    session
        .terminal
        .get_or_insert_with(TerminalProfile::default)
        .color_scheme = Some(user_id.clone());
    assert_eq!(
        crate::runtime::theme::theme_reference_count(&runtime.config_document, &user_id),
        3,
        "global default + folder + session references"
    );

    let requested = runtime.request_delete_color_theme(&user_id);
    assert_eq!(requested.theme_manager_remove_reference_count, 3);
    let deleted = runtime
        .confirm_delete_color_theme()
        .expect("delete and retarget");
    assert!(!runtime.theme_catalog.contains_user(&user_id));
    assert_eq!(
        crate::runtime::theme::theme_reference_count(&runtime.config_document, &user_id),
        0,
        "no orphaned theme references may remain"
    );
    assert_eq!(
        runtime.config_document.terminal.color_scheme.as_deref(),
        Some("yshell-default")
    );
    assert_eq!(
        runtime
            .config_document
            .find_folder("folder-prod")
            .expect("folder")
            .terminal
            .as_ref()
            .expect("folder terminal")
            .color_scheme
            .as_deref(),
        Some("yshell-default")
    );
    assert_eq!(
        runtime
            .config_document
            .find_session("saved-prod")
            .expect("session")
            .terminal
            .as_ref()
            .expect("session terminal")
            .color_scheme
            .as_deref(),
        Some("yshell-default")
    );
    assert_eq!(
        deleted.theme_manager_default_name_text, "gTerm Default",
        "the manager falls back to the built-in default after deletion"
    );
    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document;
    assert_eq!(
        persisted.terminal.color_scheme.as_deref(),
        Some("yshell-default")
    );
    assert_eq!(
        crate::runtime::theme::theme_reference_count(&persisted, &user_id),
        0
    );
}

#[test]
fn theme_manager_opens_from_settings_and_closes_back_to_it() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let settings = runtime.open_settings_appearance();
    assert!(settings.settings_appearance_visible);
    let manager = runtime.open_theme_manager();
    assert!(manager.theme_manager_visible);
    assert!(manager.settings_appearance_visible, "Settings stays behind");
    assert_eq!(manager.theme_manager_default_name_text, "gTerm Default");

    // Applying a theme from the manager updates the Settings summary.
    let dracula_index = manager
        .theme_manager_rows
        .iter()
        .position(|row| row.id == "dracula")
        .expect("dracula row");
    runtime.select_theme_manager_row(i32::try_from(dracula_index).expect("index"));
    runtime
        .apply_theme_manager_selection()
        .expect("apply default theme");

    let closed = runtime.close_theme_manager();
    assert!(!closed.theme_manager_visible);
    assert!(!closed.theme_editor_open);
    assert!(closed.settings_appearance_visible);
    assert_eq!(
        closed.settings_appearance_color_scheme_name_text, "Dracula",
        "Settings keeps showing the current global theme"
    );
    assert!(
        closed.settings_appearance_preview.is_some(),
        "Settings must keep its preview after the manager closes"
    );
    let settings_closed = runtime.close_settings_appearance();
    assert!(!settings_closed.settings_appearance_visible);
    assert!(settings_closed.settings_appearance_preview.is_none());
}

#[test]
fn folder_editor_three_state_round_trip() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let opened = runtime
        .open_folder_editor("folder-prod")
        .expect("open editor");
    assert!(opened.folder_editor_visible);
    assert_eq!(opened.folder_editor_name_text, "Prod");
    let scheme_row = opened
        .folder_editor_appearance_fields
        .iter()
        .find(|field| field.key == "appearance.color_scheme")
        .expect("scheme row");
    assert_eq!(scheme_row.state, "explicit");
    assert!(opened
        .folder_editor_appearance_fields
        .iter()
        .all(|field| field.key != "appearance.foreground" && field.key != "appearance.background"));
    let lines_row = opened
        .folder_editor_terminal_fields
        .iter()
        .find(|field| field.key == "terminal.scrollback_lines")
        .expect("lines row");
    // `folder-prod` stores the default scrollback, which equals the resolved
    // parent value, so value-difference inference keeps the row inherited.
    assert_eq!(lines_row.state, "inherit");
    assert_eq!(
        lines_row.value,
        TerminalProfile::default().scrollback_lines.to_string()
    );

    runtime.folder_editor_field_action("logging.enabled", ThemeFieldAction::SetExplicit);
    runtime.toggle_folder_editor_logging();
    runtime.update_folder_editor_field("logging.directory", "/var/log/prod");
    let saved = runtime.save_folder_editor().expect("save folder defaults");
    assert_eq!(
        saved.folder_editor_status_kind_text,
        "folder-defaults-saved-detail"
    );
    assert_eq!(saved.folder_editor_status_param_1_text, "Prod");
    assert!(saved
        .folder_editor_status_text
        .contains("Saved folder defaults"));
    assert!(
        !saved.folder_editor_visible,
        "Save closes the folder editor"
    );

    let folder = runtime
        .config_document
        .find_folder("folder-prod")
        .expect("folder");
    let terminal = folder.terminal.as_ref().expect("terminal override");
    assert_eq!(terminal.color_scheme.as_deref(), Some("nord"));
    assert!(terminal.foreground.is_none());
    assert_eq!(
        terminal.scrollback_lines,
        TerminalProfile::default().scrollback_lines
    );
    let logging = folder.logging.as_ref().expect("logging override");
    assert!(logging.enabled);
    assert_eq!(logging.directory.as_deref(), Some("/var/log/prod"));

    runtime
        .open_folder_editor("folder-prod")
        .expect("reopen editor");
    runtime.reset_all_folder_editor();
    let reset = runtime.save_folder_editor().expect("save reset");
    assert!(!reset.folder_editor_visible);
    let folder = runtime
        .config_document
        .find_folder("folder-prod")
        .expect("folder");
    assert!(folder.terminal.is_none());
    assert!(folder.logging.is_none());
}

#[test]
fn folder_editor_validation_reports_translatable_status_kind() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime
        .open_folder_editor("folder-prod")
        .expect("open editor");
    runtime.folder_editor_field_action("terminal.scrollback_lines", ThemeFieldAction::SetExplicit);

    runtime.update_folder_editor_field("terminal.scrollback_lines", "not-a-number");
    let rejected = runtime
        .save_folder_editor()
        .expect("save returns a projection");
    assert!(
        rejected.folder_editor_visible,
        "validation keeps editor open"
    );
    assert_eq!(
        rejected.folder_editor_status_kind_text,
        "folder-defaults-not-number"
    );
    assert_eq!(
        rejected.folder_editor_status_param_1_text,
        "terminal.scrollback_lines"
    );

    runtime.update_folder_editor_field("terminal.scrollback_lines", "999999999");
    let rejected = runtime
        .save_folder_editor()
        .expect("save returns a projection");
    assert!(rejected.folder_editor_visible);
    assert_eq!(
        rejected.folder_editor_status_kind_text,
        "folder-defaults-out-of-range"
    );
    assert_eq!(
        rejected.folder_editor_status_param_1_text,
        "terminal.scrollback_lines"
    );
    assert!(!rejected.folder_editor_status_param_2_text.is_empty());
}

#[test]
fn folder_editor_reports_inherited_sources() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let opened = runtime
        .open_folder_editor("folder-prod")
        .expect("open editor");
    let font = opened
        .folder_editor_appearance_fields
        .iter()
        .find(|field| field.key == "appearance.font_family")
        .expect("font row");
    assert_eq!(font.state, "inherit");
    assert_eq!(font.source_kind, "builtin");

    let scheme_row = opened
        .folder_editor_appearance_fields
        .iter()
        .find(|field| field.key == "appearance.color_scheme")
        .expect("scheme row");
    assert_eq!(scheme_row.source_kind, "local-folder");
    assert!(scheme_row.options.iter().any(|option| option == "Nord"));
}

#[test]
fn new_folder_editor_creates_folder_with_overrides_and_persists() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let root_count = runtime.config_document.folders.len();

    let opened = runtime
        .open_new_folder_editor(None)
        .expect("open new folder editor");
    assert!(opened.folder_editor_visible);
    assert!(opened.folder_editor_is_new);
    assert!(opened.folder_editor_name_text.is_empty());
    assert!(opened.folder_editor_path_text.is_empty());
    let scheme_row = folder_editor_row(
        &opened.folder_editor_appearance_fields,
        "appearance.color_scheme",
    );
    assert_eq!(scheme_row.state, "inherit");
    assert_eq!(
        runtime.config_document.folders.len(),
        root_count,
        "opening the editor creates nothing"
    );

    // Empty name is rejected: the editor stays open and nothing is created.
    let rejected = runtime
        .save_new_folder_editor()
        .expect("save returns a projection");
    assert!(rejected.folder_editor_visible);
    assert_eq!(
        rejected.folder_editor_status_kind_text,
        "folder-defaults-new-name-required"
    );
    assert_eq!(runtime.config_document.folders.len(), root_count);

    // Forbidden characters are rejected with a translatable reason code.
    runtime.update_new_folder_editor_name("a/b");
    let rejected = runtime
        .save_new_folder_editor()
        .expect("save returns a projection");
    assert!(rejected.folder_editor_visible);
    assert_eq!(
        rejected.folder_editor_status_kind_text,
        "folder-defaults-new-name-invalid"
    );
    assert_eq!(rejected.folder_editor_status_param_1_text, "forbidden");
    assert_eq!(runtime.config_document.folders.len(), root_count);

    // Valid name + overrides: scheme, logging on, log directory.
    runtime.update_new_folder_editor_name("  Lab  ");
    let nord_index = choice_index(&scheme_row, "Nord");
    runtime.select_folder_editor_scheme_index(nord_index);
    runtime.folder_editor_field_action("logging.enabled", ThemeFieldAction::SetExplicit);
    runtime.toggle_folder_editor_logging();
    runtime.update_folder_editor_field("logging.directory", "D:\\logs\\lab");
    let created = runtime.save_new_folder_editor().expect("create folder");
    assert!(!created.folder_editor_visible);
    assert!(!created.folder_editor_is_new);
    assert_eq!(created.status_kind, "session-folder-created-root");
    assert!(created.status_text.contains("Created folder `Lab`"));
    assert_eq!(runtime.config_document.folders.len(), root_count + 1);
    let folder = runtime
        .config_document
        .folders
        .iter()
        .find(|folder| folder.name == "Lab")
        .expect("new root folder");
    let terminal = folder.terminal.as_ref().expect("terminal override");
    assert_eq!(terminal.color_scheme.as_deref(), Some("nord"));
    assert!(terminal.foreground.is_none());
    assert_eq!(
        terminal.scrollback_lines,
        TerminalProfile::default().scrollback_lines
    );
    let logging = folder.logging.as_ref().expect("logging override");
    assert!(logging.enabled);
    assert_eq!(logging.directory.as_deref(), Some("D:\\logs\\lab"));
    // Persisted: reloading the session tree from disk keeps the folder and
    // its overrides.
    let reloaded = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload");
    let on_disk = reloaded
        .document
        .folders
        .iter()
        .find(|folder| folder.name == "Lab")
        .expect("persisted folder");
    assert_eq!(on_disk.id, folder.id);
    assert_eq!(
        on_disk
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.color_scheme.as_deref()),
        Some("nord")
    );
    assert_eq!(
        on_disk
            .logging
            .as_ref()
            .and_then(|logging| logging.directory.as_deref()),
        Some("D:\\logs\\lab")
    );

    // Duplicate sibling name (case-insensitive) is rejected: the editor stays
    // open and the tree is unchanged.
    runtime
        .open_new_folder_editor(None)
        .expect("reopen new folder editor");
    runtime.update_new_folder_editor_name("lab");
    let duplicate = runtime
        .save_new_folder_editor()
        .expect("save returns a projection");
    assert!(duplicate.folder_editor_visible);
    assert_eq!(
        duplicate.folder_editor_status_kind_text,
        "folder-defaults-new-name-invalid"
    );
    assert_eq!(duplicate.folder_editor_status_param_1_text, "collision");
    assert_eq!(runtime.config_document.folders.len(), root_count + 1);
}

#[test]
fn new_folder_editor_inherits_parent_defaults_and_cancel_creates_nothing() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    // Cancel: opening then closing creates nothing.
    let opened = runtime
        .open_new_folder_editor(Some("folder-prod"))
        .expect("open new folder editor");
    assert!(opened.folder_editor_visible);
    assert!(opened.folder_editor_is_new);
    assert_eq!(opened.folder_editor_path_text, "Saved Sessions / Prod");
    let scheme_row = folder_editor_row(
        &opened.folder_editor_appearance_fields,
        "appearance.color_scheme",
    );
    assert_eq!(scheme_row.state, "inherit");
    assert_eq!(scheme_row.value, "Nord");
    let font_row = folder_editor_row(
        &opened.folder_editor_appearance_fields,
        "appearance.font_family",
    );
    assert_eq!(font_row.state, "inherit");
    assert_eq!(font_row.source_kind, "builtin");
    let closed = runtime.close_folder_editor();
    assert!(!closed.folder_editor_visible);
    assert!(runtime
        .config_document
        .find_folder("folder-prod")
        .expect("parent")
        .folders
        .is_empty());

    // Create a child: inherited appearance is not stored; only the logging
    // override is written, and the parent expands to show the new folder.
    runtime
        .open_new_folder_editor(Some("folder-prod"))
        .expect("reopen new folder editor");
    runtime.update_new_folder_editor_name("Child");
    runtime.folder_editor_field_action("logging.enabled", ThemeFieldAction::SetExplicit);
    runtime.toggle_folder_editor_logging();
    runtime
        .collapsed_saved_folders
        .insert("folder-prod".to_owned());
    let created = runtime
        .save_new_folder_editor()
        .expect("create child folder");
    assert!(!created.folder_editor_visible);
    assert_eq!(created.status_kind, "session-folder-created");
    assert!(
        !runtime.collapsed_saved_folders.contains("folder-prod"),
        "the parent expands to show the new folder"
    );
    let parent = runtime
        .config_document
        .find_folder("folder-prod")
        .expect("parent");
    let child = parent
        .folders
        .iter()
        .find(|folder| folder.name == "Child")
        .expect("child folder");
    assert!(
        child.terminal.is_none(),
        "inherited appearance is not stored as an override"
    );
    let logging = child.logging.as_ref().expect("logging override");
    assert!(logging.enabled);
    let resolved = runtime.terminal_profile_for_draft(Some(&child.id));
    assert_eq!(resolved.color_scheme.as_deref(), Some("nord"));

    // A missing parent is an error and creates nothing.
    assert!(runtime
        .open_new_folder_editor(Some("folder-missing"))
        .is_err());
}

fn read_folder_meta(config_dir: &Path, segments: &[&str]) -> String {
    let mut path = config_dir.join(yshell_config::SESSIONS_DIR_NAME);
    for segment in segments {
        path.push(segment);
    }
    std::fs::read_to_string(path.join(yshell_config::FOLDER_META_FILE_NAME))
        .expect("read .folder.toml")
}

const APPEARANCE_KEYS: [&str; 4] = [
    "appearance.color_scheme",
    "appearance.font_family",
    "appearance.font_size",
    "appearance.backup_font",
];
const TERMINAL_KEYS: [&str; 2] = ["terminal.scrollback_lines", "terminal.scrollback_max_cells"];
const LOGGING_KEYS: [&str; 3] = ["logging.enabled", "logging.format", "logging.directory"];

#[test]
fn folder_editor_new_folder_keeps_custom_sections_when_values_match_parent() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let parent_terminal = runtime.terminal_profile_for_draft(Some("folder-prod"));
    let catalog = yshell_config::ThemeCatalog::default();
    let parent_palette = crate::runtime::theme::resolve_palette(&parent_terminal, &catalog);

    runtime
        .open_new_folder_editor(Some("folder-prod"))
        .expect("open new folder editor");
    runtime.update_new_folder_editor_name("CustomSinceOff");
    // Switch Appearance and Terminal off Inherit without touching any value;
    // Logging stays inherited.
    runtime.set_folder_editor_inherit("appearance", false);
    runtime.set_folder_editor_inherit("terminal", false);
    let saved = runtime
        .save_new_folder_editor()
        .expect("create folder without changing any value");
    assert!(!saved.folder_editor_visible);

    let folder = runtime
        .config_document
        .find_folder("folder-prod")
        .expect("parent")
        .folders
        .iter()
        .find(|folder| folder.name == "CustomSinceOff")
        .expect("new child folder")
        .clone();
    assert!(folder.explicit_sections.appearance);
    assert!(folder.explicit_sections.terminal);
    assert!(
        !folder.explicit_sections.logging,
        "an inherited Logging page must not be marked Custom"
    );
    assert!(
        folder.terminal.is_some(),
        "Custom Appearance stores a terminal override"
    );
    assert!(folder.logging.is_none(), "inherited Logging stays absent");
    // Effective values are unchanged for the subtree.
    let resolved = runtime.terminal_profile_for_draft(Some(&folder.id));
    assert_eq!(resolved.scrollback_lines, parent_terminal.scrollback_lines);
    assert_eq!(
        resolved.scrollback_max_cells,
        parent_terminal.scrollback_max_cells
    );
    assert_eq!(
        crate::runtime::theme::resolve_palette(&resolved, &catalog),
        parent_palette
    );

    let meta = read_folder_meta(
        temp.path(),
        &[SAVED_SESSIONS_FOLDER_NAME, "Prod", "CustomSinceOff"],
    );
    assert!(meta.contains("[explicit_sections]"), "{meta}");
    assert!(meta.contains("appearance = true"), "{meta}");
    assert!(meta.contains("terminal = true"), "{meta}");
    assert!(meta.contains("logging = false"), "{meta}");

    // Reopen: the pages stay Custom even though their values equal the parent.
    let reopened = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen editor");
    assert!(!reopened.folder_editor_inherit_appearance);
    assert!(!reopened.folder_editor_inherit_terminal);
    assert!(reopened.folder_editor_inherit_logging);
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_appearance_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_terminal_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_logging_fields, key).state,
            "inherit",
            "{key} must stay inherited"
        );
    }

    // Saving the reopened draft again keeps the persisted markers.
    let resaved = runtime.save_folder_editor().expect("save reopened editor");
    assert!(!resaved.folder_editor_visible);
    let reloaded = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload");
    let on_disk = reloaded
        .document
        .find_folder(&folder.id)
        .expect("persisted folder");
    assert!(on_disk.explicit_sections.appearance);
    assert!(on_disk.explicit_sections.terminal);
    assert!(!on_disk.explicit_sections.logging);
    let reopened_again = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen again");
    assert!(!reopened_again.folder_editor_inherit_appearance);
    assert!(!reopened_again.folder_editor_inherit_terminal);
    assert!(reopened_again.folder_editor_inherit_logging);
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&reopened_again.folder_editor_appearance_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened_again.folder_editor_terminal_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
}

#[test]
fn folder_editor_edit_folder_keeps_custom_sections_when_values_match_parent() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    // No overrides at all: every editor field starts inherited.
    root.folders
        .push(FolderProfile::new("folder-plain", "Plain"));
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let parent_terminal = runtime.terminal_profile_for_draft(Some(SAVED_SESSIONS_FOLDER_ID));
    let catalog = yshell_config::ThemeCatalog::default();
    let parent_palette = crate::runtime::theme::resolve_palette(&parent_terminal, &catalog);

    let opened = runtime
        .open_folder_editor("folder-plain")
        .expect("open editor");
    assert!(opened.folder_editor_inherit_appearance);
    assert!(opened.folder_editor_inherit_terminal);
    assert!(opened.folder_editor_inherit_logging);

    // Edit mode: switch Appearance and Terminal off Inherit and save without
    // changing any value.
    runtime.set_folder_editor_inherit("appearance", false);
    runtime.set_folder_editor_inherit("terminal", false);
    let saved = runtime.save_folder_editor().expect("save folder defaults");
    assert!(!saved.folder_editor_visible);

    let folder = runtime
        .config_document
        .find_folder("folder-plain")
        .expect("folder")
        .clone();
    assert!(folder.explicit_sections.appearance);
    assert!(folder.explicit_sections.terminal);
    assert!(!folder.explicit_sections.logging);
    assert!(
        folder.terminal.is_some(),
        "Custom Appearance stores a terminal override"
    );
    assert!(folder.logging.is_none(), "inherited Logging stays absent");
    let resolved = runtime.terminal_profile_for_draft(Some(&folder.id));
    assert_eq!(resolved.scrollback_lines, parent_terminal.scrollback_lines);
    assert_eq!(
        resolved.scrollback_max_cells,
        parent_terminal.scrollback_max_cells
    );
    assert_eq!(
        crate::runtime::theme::resolve_palette(&resolved, &catalog),
        parent_palette
    );

    let meta = read_folder_meta(temp.path(), &[SAVED_SESSIONS_FOLDER_NAME, "Plain"]);
    assert!(meta.contains("[explicit_sections]"), "{meta}");
    assert!(meta.contains("appearance = true"), "{meta}");
    assert!(meta.contains("terminal = true"), "{meta}");
    assert!(meta.contains("logging = false"), "{meta}");

    // Reopen: the switches stay off, all fields of the Custom pages explicit.
    let reopened = runtime
        .open_folder_editor("folder-plain")
        .expect("reopen editor");
    assert!(!reopened.folder_editor_inherit_appearance);
    assert!(!reopened.folder_editor_inherit_terminal);
    assert!(reopened.folder_editor_inherit_logging);
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_appearance_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_terminal_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_logging_fields, key).state,
            "inherit",
            "{key} must stay inherited"
        );
    }

    // Save and reopen again: still Custom.
    runtime.save_folder_editor().expect("save reopened editor");
    let reopened_again = runtime
        .open_folder_editor("folder-plain")
        .expect("reopen again");
    assert!(!reopened_again.folder_editor_inherit_appearance);
    assert!(!reopened_again.folder_editor_inherit_terminal);
    assert!(reopened_again.folder_editor_inherit_logging);
    assert_eq!(
        folder_editor_row(
            &reopened_again.folder_editor_terminal_fields,
            "terminal.scrollback_lines"
        )
        .state,
        "explicit"
    );
}

#[test]
fn folder_editor_logging_custom_with_parent_equal_values_round_trips() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let parent_logging = runtime.resolved_logging_for_draft(Some(SAVED_SESSIONS_FOLDER_ID));

    runtime
        .open_new_folder_editor(None)
        .expect("open new folder editor");
    runtime.update_new_folder_editor_name("LogsSinceOff");
    // Logging values start equal to the parent (global) defaults; switch the
    // page off Inherit without editing anything.
    runtime.set_folder_editor_inherit("logging", false);
    runtime.save_new_folder_editor().expect("create folder");

    let folder = runtime
        .config_document
        .folders
        .iter()
        .find(|folder| folder.name == "LogsSinceOff")
        .expect("new root folder")
        .clone();
    assert!(!folder.explicit_sections.appearance);
    assert!(!folder.explicit_sections.terminal);
    assert!(folder.explicit_sections.logging);
    assert!(
        folder.terminal.is_none(),
        "an inherited Terminal page keeps no override"
    );
    let logging = folder.logging.as_ref().expect("logging override");
    assert_eq!(logging.enabled, parent_logging.enabled);
    assert_eq!(logging.format, parent_logging.format);
    assert_eq!(logging.directory, parent_logging.directory);
    let resolved_logging = runtime.resolved_logging_for_draft(Some(&folder.id));
    assert_eq!(resolved_logging, parent_logging);

    let meta = read_folder_meta(temp.path(), &["LogsSinceOff"]);
    assert!(meta.contains("appearance = false"), "{meta}");
    assert!(meta.contains("terminal = false"), "{meta}");
    assert!(meta.contains("logging = true"), "{meta}");

    let reopened = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen editor");
    assert!(reopened.folder_editor_inherit_appearance);
    assert!(reopened.folder_editor_inherit_terminal);
    assert!(!reopened.folder_editor_inherit_logging);
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_logging_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_appearance_fields, key).state,
            "inherit",
            "{key} must stay inherited"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_terminal_fields, key).state,
            "inherit",
            "{key} must stay inherited"
        );
    }

    runtime.save_folder_editor().expect("save reopened editor");
    let reopened_again = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen again");
    assert!(!reopened_again.folder_editor_inherit_logging);
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened_again.folder_editor_logging_fields, key).state,
            "explicit",
            "{key} must stay explicit"
        );
    }
}

#[test]
fn folder_editor_legacy_profiles_without_markers_infer_inherit_from_values() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let mut root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);

    // Legacy config: no `explicit_sections` marker, every override equals the
    // parent-resolved value -> every page stays inherited.
    let mut equal = FolderProfile::new("folder-equal", "Equal");
    equal.terminal = Some(TerminalProfile::default());
    equal.logging = Some(LoggingProfile::default());
    root.folders.push(equal);

    // Legacy config: values differ from the parent -> only the differing pages
    // are inferred Custom.
    let mut different = FolderProfile::new("folder-different", "Different");
    different.terminal = Some(TerminalProfile {
        color_scheme: Some("nord".to_owned()),
        scrollback_lines: 12_000,
        ..TerminalProfile::default()
    });
    different.logging = Some(LoggingProfile {
        enabled: true,
        directory: Some("/var/log/different".to_owned()),
        ..LoggingProfile::default()
    });
    root.folders.push(different);
    document.folders.push(root);
    store.save_all(&document).expect("save config");

    // Older serialization has no new noise when the marker is empty.
    let equal_meta = read_folder_meta(temp.path(), &[SAVED_SESSIONS_FOLDER_NAME, "Equal"]);
    assert!(
        !equal_meta.contains("explicit_sections"),
        "default markers must be omitted: {equal_meta}"
    );
    let different_meta = read_folder_meta(temp.path(), &[SAVED_SESSIONS_FOLDER_NAME, "Different"]);
    assert!(
        !different_meta.contains("explicit_sections"),
        "default markers must be omitted: {different_meta}"
    );

    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let equal_opened = runtime
        .open_folder_editor("folder-equal")
        .expect("open equal editor");
    assert!(equal_opened.folder_editor_inherit_appearance);
    assert!(equal_opened.folder_editor_inherit_terminal);
    assert!(equal_opened.folder_editor_inherit_logging);
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&equal_opened.folder_editor_appearance_fields, key).state,
            "inherit",
            "{key} must be inferred inherited"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&equal_opened.folder_editor_terminal_fields, key).state,
            "inherit",
            "{key} must be inferred inherited"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&equal_opened.folder_editor_logging_fields, key).state,
            "inherit",
            "{key} must be inferred inherited"
        );
    }

    let different_opened = runtime
        .open_folder_editor("folder-different")
        .expect("open different editor");
    assert!(!different_opened.folder_editor_inherit_appearance);
    assert!(!different_opened.folder_editor_inherit_terminal);
    assert!(!different_opened.folder_editor_inherit_logging);
    assert_eq!(
        folder_editor_row(
            &different_opened.folder_editor_appearance_fields,
            "appearance.color_scheme"
        )
        .state,
        "explicit"
    );
    assert_eq!(
        folder_editor_row(
            &different_opened.folder_editor_appearance_fields,
            "appearance.font_family"
        )
        .state,
        "inherit",
        "per-field legacy inference still applies inside a Custom page"
    );
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&different_opened.folder_editor_terminal_fields, key).state,
            "explicit",
            "{key} differs from the parent"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&different_opened.folder_editor_logging_fields, key).state,
            "explicit",
            "{key} must be explicit after the page became Custom"
        );
    }
}

#[test]
fn folder_editor_reset_and_per_field_inherit_clear_persisted_markers() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let mut document = ConfigDocument::default();
    let root = FolderProfile::new(SAVED_SESSIONS_FOLDER_ID, SAVED_SESSIONS_FOLDER_NAME);
    document.folders.push(root);
    store.save_all(&document).expect("save config");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    runtime
        .open_new_folder_editor(None)
        .expect("open new folder editor");
    runtime.update_new_folder_editor_name("ResetMe");
    runtime.set_folder_editor_inherit("appearance", false);
    runtime.set_folder_editor_inherit("terminal", false);
    runtime.set_folder_editor_inherit("logging", false);
    runtime
        .save_new_folder_editor()
        .expect("create all-custom folder");
    let folder = runtime
        .config_document
        .folders
        .iter()
        .find(|folder| folder.name == "ResetMe")
        .expect("new root folder")
        .clone();
    assert!(folder.explicit_sections.appearance);
    assert!(folder.explicit_sections.terminal);
    assert!(folder.explicit_sections.logging);
    assert!(folder.terminal.is_some());
    assert!(folder.logging.is_some());

    // Returning every field of Terminal to Inherit makes that page inherited
    // again; Appearance and Logging stay Custom.
    runtime
        .open_folder_editor(&folder.id)
        .expect("reopen editor");
    for (index, key) in TERMINAL_KEYS.into_iter().enumerate() {
        let projection = runtime.folder_editor_field_action(key, ThemeFieldAction::SetInherit);
        assert_eq!(
            projection.folder_editor_inherit_terminal,
            index == TERMINAL_KEYS.len() - 1,
            "the Terminal page stays Custom until its last explicit field is back to Inherit"
        );
    }
    runtime
        .save_folder_editor()
        .expect("save terminal inherited");
    let folder = runtime
        .config_document
        .find_folder(&folder.id)
        .expect("folder")
        .clone();
    assert!(folder.explicit_sections.appearance);
    assert!(
        !folder.explicit_sections.terminal,
        "the Terminal marker clears with its last explicit field"
    );
    assert!(folder.explicit_sections.logging);
    assert!(
        folder.terminal.is_some(),
        "Custom Appearance still stores a terminal override"
    );
    assert!(folder.logging.is_some());

    let reopened = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen after terminal inherit");
    assert!(!reopened.folder_editor_inherit_appearance);
    assert!(reopened.folder_editor_inherit_terminal);
    assert!(!reopened.folder_editor_inherit_logging);
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_terminal_fields, key).state,
            "inherit",
            "{key} was returned to Inherit"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_logging_fields, key).state,
            "explicit",
            "{key} stays explicit"
        );
    }

    // Reset all clears every override and every persisted marker.
    runtime.reset_all_folder_editor();
    runtime.save_folder_editor().expect("save reset");
    let folder = runtime
        .config_document
        .find_folder(&folder.id)
        .expect("folder")
        .clone();
    assert!(!folder.explicit_sections.appearance);
    assert!(!folder.explicit_sections.terminal);
    assert!(!folder.explicit_sections.logging);
    assert!(folder.terminal.is_none());
    assert!(folder.logging.is_none());
    let meta = read_folder_meta(temp.path(), &["ResetMe"]);
    assert!(
        !meta.contains("explicit_sections"),
        "reset must drop the marker table from .folder.toml: {meta}"
    );
    let reopened = runtime
        .open_folder_editor(&folder.id)
        .expect("reopen after reset");
    assert!(reopened.folder_editor_inherit_appearance);
    assert!(reopened.folder_editor_inherit_terminal);
    assert!(reopened.folder_editor_inherit_logging);
    for key in APPEARANCE_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_appearance_fields, key).state,
            "inherit"
        );
    }
    for key in TERMINAL_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_terminal_fields, key).state,
            "inherit"
        );
    }
    for key in LOGGING_KEYS {
        assert_eq!(
            folder_editor_row(&reopened.folder_editor_logging_fields, key).state,
            "inherit"
        );
    }
}

#[test]
fn new_folder_editor_ui_calls_route_through_runtime_dispatch() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let dispatch = crate::host::runtime_dispatch::dispatch;

    // Root: no parent argument.
    let opened = dispatch(
        &mut runtime,
        "open_new_folder_editor",
        serde_json::json!([]),
    )
    .expect("open_new_folder_editor dispatch");
    assert_eq!(opened["folder_editor_visible"], serde_json::json!(true));
    assert_eq!(opened["folder_editor_is_new"], serde_json::json!(true));
    assert_eq!(opened["folder_editor_name_text"], serde_json::json!(""));

    let named = dispatch(
        &mut runtime,
        "update_new_folder_editor_name",
        serde_json::json!(["Lab"]),
    )
    .expect("update_new_folder_editor_name dispatch");
    assert_eq!(named["folder_editor_name_text"], serde_json::json!("Lab"));

    let created = dispatch(
        &mut runtime,
        "save_new_folder_editor",
        serde_json::json!([]),
    )
    .expect("save_new_folder_editor dispatch");
    assert_eq!(created["folder_editor_visible"], serde_json::json!(false));
    assert!(created["session_tree_rows"]
        .as_array()
        .expect("tree rows")
        .iter()
        .any(|row| row["label"] == serde_json::json!("Lab")));

    // Nested: the optional parent id argument is forwarded.
    let nested = dispatch(
        &mut runtime,
        "open_new_folder_editor",
        serde_json::json!(["folder-prod"]),
    )
    .expect("open_new_folder_editor nested dispatch");
    assert_eq!(nested["folder_editor_is_new"], serde_json::json!(true));
    assert_eq!(
        nested["folder_editor_path_text"],
        serde_json::json!("Saved Sessions / Prod")
    );
    let closed = dispatch(&mut runtime, "close_folder_editor", serde_json::json!([]))
        .expect("close_folder_editor dispatch");
    assert_eq!(closed["folder_editor_visible"], serde_json::json!(false));
    assert!(runtime
        .config_document
        .find_folder("folder-prod")
        .expect("parent")
        .folders
        .is_empty());
}

#[test]
fn session_editor_theme_overrides_persist() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    runtime.select_saved_session_by_id("saved-one");
    runtime
        .load_selected_saved_session_into_editor()
        .expect("load editor");
    let loaded = runtime.projection();
    assert_eq!(loaded.editor_terminal_fields.len(), 2);
    assert_eq!(loaded.editor_appearance_fields.len(), 4);
    let scheme = loaded
        .editor_appearance_fields
        .iter()
        .find(|field| field.key == "appearance.color_scheme")
        .expect("scheme row");
    assert_eq!(scheme.state, "inherit");

    runtime.editor_theme_field_action("appearance.color_scheme", ThemeFieldAction::SetExplicit);
    let scheme_row = runtime
        .projection()
        .editor_appearance_fields
        .iter()
        .find(|field| field.key == "appearance.color_scheme")
        .cloned()
        .expect("scheme row");
    runtime.select_editor_scheme_index(choice_index(&scheme_row, "Dracula"));
    runtime.update_editor_theme_field("appearance.font_size", "21");
    runtime.editor_theme_field_action("appearance.font_size", ThemeFieldAction::SetExplicit);
    let saved = runtime.save_editor_to_saved_session().expect("save editor");
    assert!(saved.status_text.contains("Saved session editor changes"));

    let session = runtime
        .config_document
        .find_session("saved-one")
        .expect("session");
    let terminal = session.terminal.as_ref().expect("terminal override");
    assert_eq!(terminal.color_scheme.as_deref(), Some("dracula"));
    assert_eq!(terminal.font_size, Some(21));
    assert!(terminal.foreground.is_none());
    assert_eq!(
        terminal.scrollback_lines,
        TerminalProfile::default().scrollback_lines
    );

    let resolved = runtime
        .config_document
        .resolve_session("saved-one")
        .expect("resolve");
    assert_eq!(resolved.terminal.color_scheme.as_deref(), Some("dracula"));
    assert_eq!(resolved.terminal.font_size, Some(21));

    runtime
        .load_selected_saved_session_into_editor()
        .expect("reload");
    runtime.reset_all_editor_theme();
    runtime.save_editor_to_saved_session().expect("save reset");
    assert!(runtime
        .config_document
        .find_session("saved-one")
        .expect("session")
        .terminal
        .is_none());
}

#[test]
fn terminal_appearance_is_frozen_when_the_session_is_created() {
    let temp = tempdir().expect("tempdir");
    let store = tab_test_store(temp.path(), 2);
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let _ = store;

    let _ = open_saved_tab(&mut runtime, "saved-0");
    let first = runtime.active_session_id.clone().expect("active session");
    let first_appearance = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .palette;
    assert_eq!(first_appearance, yshell_terminal::TerminalPalette::DEFAULT);

    runtime.config_document.terminal.color_scheme = Some("dracula".to_owned());
    let first_after = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .palette;
    assert_eq!(first_after, first_appearance);

    let _ = open_saved_tab(&mut runtime, "saved-1");
    let second = runtime.active_session_id.clone().expect("active session");
    let dracula = builtin_palette(&runtime.theme_catalog, "dracula");
    assert_eq!(
        runtime
            .sessions
            .get(&second)
            .expect("session")
            .appearance()
            .palette,
        dracula
    );
}

#[test]
fn scheme_options_include_builtin_and_user_themes() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let options = crate::runtime::theme::scheme_options(&runtime.theme_catalog);
    assert_eq!(
        options.iter().filter(|option| option.builtin).count(),
        runtime.theme_catalog.builtin_count()
    );
    let dracula = options
        .iter()
        .find(|option| option.id == "dracula")
        .expect("dracula option");
    assert_eq!(dracula.name, "Dracula");
    assert!(dracula.builtin);
    assert_eq!(dracula.swatches.len(), 4);

    runtime.clone_color_theme("nord").expect("clone");
    let listed = crate::runtime::theme::scheme_options(&runtime.theme_catalog);
    assert!(listed.iter().any(|option| !option.builtin));
}

#[test]
fn folder_editor_menu_requires_a_selected_folder() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let initial = runtime.projection();
    assert!(!initial.saved_folder_selected);

    runtime.select_saved_session_by_id("folder-prod");
    let folder = runtime.projection();
    assert!(folder.saved_folder_selected);

    runtime.select_saved_session_by_id("saved-one");
    let session = runtime.projection();
    assert!(!session.saved_folder_selected);
}

/// Visible text of a preview line (wide continuations carry only a filler).
fn preview_line_text(line: &[TerminalCell]) -> String {
    line.iter()
        .filter(|cell| !cell.wide_continuation)
        .map(|cell| cell.grapheme.as_str())
        .collect()
}

fn preview_texts(lines: &[Vec<TerminalCell>]) -> Vec<String> {
    lines
        .iter()
        .map(|line| preview_line_text(line.as_slice()))
        .collect()
}

#[test]
fn preview_lines_include_current_language_and_a_fixed_cjk_sample() {
    let palette = TerminalPalette::DEFAULT;
    let english = crate::runtime::theme::preview_lines(palette, "en-US");
    let chinese = crate::runtime::theme::preview_lines(palette, "zh-CN");
    let english_text = preview_texts(&english);
    let chinese_text = preview_texts(&chinese);

    // English UI keeps its English sample and still gets the CJK fallback line.
    assert!(
        english_text
            .iter()
            .any(|line| line == "Hello, world · theme preview"),
        "missing English sample: {english_text:?}"
    );
    assert!(
        english_text
            .iter()
            .any(|line| line == "CJK fallback: 你好，世界"),
        "missing CJK fallback line: {english_text:?}"
    );
    // Chinese UI gets a Chinese sample; the CJK fallback line is shared.
    assert!(
        chinese_text
            .iter()
            .any(|line| line == "你好，世界 · 终端主题预览"),
        "missing Chinese sample: {chinese_text:?}"
    );
    assert!(
        chinese_text
            .iter()
            .any(|line| line == "CJK fallback: 你好，世界"),
        "missing CJK fallback line: {chinese_text:?}"
    );
    // Both languages keep the ASCII prompt/listing samples.
    for texts in [&english_text, &chinese_text] {
        assert!(
            texts
                .iter()
                .any(|line| line.contains("user@host:~$ ls --color")),
            "missing ASCII prompt: {texts:?}"
        );
    }
    assert_eq!(english.len(), chinese.len());
}

#[test]
fn preview_lines_keep_the_wide_cell_and_preview_width_conventions() {
    let palette = TerminalPalette::DEFAULT;
    let lines = crate::runtime::theme::preview_lines(palette, "zh-CN");
    let cjk = lines
        .iter()
        .find(|line| preview_line_text(line) == "CJK fallback: 你好，世界")
        .expect("CJK fallback line");

    let lead = cjk
        .iter()
        .position(|cell| cell.grapheme == "你")
        .expect("CJK lead cell");
    assert!(
        cjk[lead + 1].wide_continuation,
        "wide glyph must be followed by a continuation cell"
    );
    assert_eq!(cjk[lead + 1].grapheme, " ");
    assert_eq!(
        preview_line_text(cjk),
        "CJK fallback: 你好，世界",
        "continuation cells must not duplicate the glyph"
    );

    // The sample must stay within the preview surface at the default font/DPI:
    // 29 cells × 10 physical px = 290 px, well inside the shared 738 px bitmap
    // area (`PREVIEW_AREA_PX`); larger fonts shrink the rendered grid.
    let widest = lines.iter().map(Vec::len).max().unwrap_or(0);
    assert!(
        widest <= 29,
        "preview sample must keep the fixed preview width, got {widest} columns"
    );
}

#[test]
fn preview_lines_follow_explicit_language_values() {
    let palette = TerminalPalette::DEFAULT;
    for language in ["zh", "zh-CN", "zh-Hans", " ZH-cn "] {
        let texts = preview_texts(&crate::runtime::theme::preview_lines(palette, language));
        assert!(
            texts.iter().any(|line| line == "你好，世界 · 终端主题预览"),
            "language {language:?} must select the Chinese sample: {texts:?}"
        );
    }
    for language in ["en", "en-US", "EN-us"] {
        let texts = preview_texts(&crate::runtime::theme::preview_lines(palette, language));
        assert!(
            texts
                .iter()
                .any(|line| line == "Hello, world · theme preview"),
            "language {language:?} must select the English sample: {texts:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// TERM-2: Settings live preview vs. real terminal rendering
// ---------------------------------------------------------------------------

/// RGBA of one cell's centre pixel in a rendered frame.
fn frame_cell_pixel(frame: &yshell_terminal::TerminalFrame, column: u16, row: u16) -> [u8; 4] {
    let cell_width = frame.cell_width as usize;
    let cell_height = frame.cell_height as usize;
    let x = usize::from(column) * cell_width + cell_width / 2;
    let y = usize::from(row) * cell_height + cell_height / 2;
    let index = (y * frame.width as usize + x) * 4;
    [
        frame.rgba[index],
        frame.rgba[index + 1],
        frame.rgba[index + 2],
        frame.rgba[index + 3],
    ]
}

fn color_rgba(color: TerminalColor) -> [u8; 4] {
    [color.red, color.green, color.blue, 255]
}

fn preview_frame(runtime: &AppRuntime) -> yshell_terminal::TerminalFrame {
    runtime
        .projection()
        .settings_appearance_preview
        .expect("Settings preview frame")
}

#[test]
fn settings_preview_uses_the_window_scale_factor() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_settings_appearance();

    let default_frame = preview_frame(&runtime);
    let one_x = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    assert_eq!(
        (default_frame.cell_width, default_frame.cell_height),
        one_x,
        "default 1.0 DPR must use the live-terminal cell metrics"
    );

    // The same preview at 125% / 150% / 200% DPI must rasterize with the same
    // physical cell metrics as the live terminal (e.g. 12x24, 15x29, 19x38 for
    // DejaVu 16px), never an upscaled 1x bitmap or a resampled image.
    for scale in [1.25_f32, 1.5, 2.0] {
        runtime.note_ui_scale_factor(scale);
        assert_eq!(runtime.ui_scale_factor(), scale);
        let scaled = preview_frame(&runtime);
        let expected =
            yshell_terminal::TerminalRenderer::with_scale_factor(16.0, scale).cell_size();
        assert_eq!(
            (scaled.cell_width, scaled.cell_height),
            expected,
            "preview cell metrics must match the live terminal at {scale}x DPI"
        );
        assert_ne!(
            (scaled.cell_width, scaled.cell_height),
            (default_frame.cell_width, default_frame.cell_height),
            "high-DPI preview must not reuse the 1x cell size (scale {scale})"
        );

        // 1:1 physical-pixel contract: the bitmap is an exact multiple of the
        // physical cell and floors into the preview area (never stretched).
        let (columns, rows) = crate::runtime::theme::preview_grid_size(
            crate::runtime::theme::PREVIEW_AREA_PX,
            scale,
            expected,
        );
        assert_eq!(scaled.width, u32::from(columns) * u32::from(expected.0));
        assert_eq!(scaled.height, u32::from(rows) * u32::from(expected.1));
        assert!(
            scaled.width as f32 <= crate::runtime::theme::PREVIEW_AREA_PX.0 * scale,
            "preview bitmap must fit the surface at {scale}x DPI"
        );
        assert!(
            scaled.height as f32 <= crate::runtime::theme::PREVIEW_AREA_PX.1 * scale,
            "preview bitmap must fit the surface at {scale}x DPI"
        );
    }

    // Invalid DPRs fall back to 1.0 (same sanitizing as the terminal renderer).
    runtime.note_ui_scale_factor(f32::NAN);
    assert_eq!(runtime.ui_scale_factor(), 1.0);
    runtime.note_ui_scale_factor(0.0);
    assert_eq!(runtime.ui_scale_factor(), 1.0);
    runtime.note_ui_scale_factor(-2.0);
    assert_eq!(runtime.ui_scale_factor(), 1.0);
}

#[test]
fn settings_preview_uses_default_terminal_typography_regardless_of_profile_draft() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_settings_appearance();
    runtime.note_ui_scale_factor(1.0);
    let area = crate::runtime::theme::PREVIEW_AREA_PX;
    let default = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();

    let frame = preview_frame(&runtime);
    assert_eq!((frame.cell_width, frame.cell_height), default);
    let (columns, rows) = crate::runtime::theme::preview_grid_size(area, 1.0, default);
    assert_eq!(frame.width, u32::from(columns) * u32::from(default.0));
    assert_eq!(frame.height, u32::from(rows) * u32::from(default.1));
    assert!(frame.width as f32 <= area.0);
    assert!(frame.height as f32 <= area.1);

    // Huge and tiny profile drafts change only the real terminal; the preview
    // stays on the default font size so its sample remains readable.
    for size in ["40", "6"] {
        runtime.update_settings_appearance_font_size(size);
        let frame = preview_frame(&runtime);
        assert_eq!(
            (frame.cell_width, frame.cell_height),
            default,
            "preview must ignore the {size} px profile draft"
        );
    }

    // A custom (here non-existent) draft font file must not replace the
    // default preview face either; the frame stays alive at the default metrics.
    runtime.update_settings_appearance_font_family("C:\\missing\\preview-custom.ttf");
    let frame = preview_frame(&runtime);
    assert_eq!((frame.cell_width, frame.cell_height), default);
}

#[test]
fn theme_manager_preview_uses_default_terminal_typography() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);
    // Persisted font settings are small/custom, but the Theme Manager preview
    // (like the Settings and Session Editor previews) keeps the default font
    // family and default size so its palette sample stays readable.
    runtime.config_document.terminal.font_size = Some(6);
    runtime.config_document.terminal.font_family =
        Some("C:\\missing\\theme-manager-custom.ttf".to_owned());
    let opened = runtime.open_theme_manager();
    let frame = opened
        .theme_manager_preview
        .as_ref()
        .expect("Theme Manager preview frame");
    let default = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    assert_eq!((frame.cell_width, frame.cell_height), default);
}

#[test]
fn preview_content_keeps_language_cjk_rows_and_wide_pairs_when_trimmed() {
    let palette = TerminalPalette::DEFAULT;

    // Four rows cannot hold the eight-row sample; the localized line and the
    // fixed CJK fallback line (TERM-3) must survive the row reduction.
    let fitted = crate::runtime::theme::preview_content(palette, "zh-CN", 40, 4);
    assert_eq!(fitted.lines.len(), 4);
    let texts: Vec<String> = preview_texts(&fitted.lines)
        .into_iter()
        .map(|line| line.trim_end().to_owned())
        .collect();
    assert!(
        texts.iter().any(|line| line == "你好，世界 · 终端主题预览"),
        "localized sample row must survive row reduction: {texts:?}"
    );
    assert!(
        texts.iter().any(|line| line == "CJK fallback: 你好，世界"),
        "CJK fallback row must survive row reduction: {texts:?}"
    );
    // Prompt row is kept (0,1,6,7), the selection row is not.
    assert!(fitted.cursor.is_some());
    assert!(fitted.selection.is_none());
    assert!(fitted.lines.iter().all(|line| line.len() == 40));

    // Truncation never leaves half of a wide (CJK) pair at the right edge.
    let narrow = crate::runtime::theme::preview_content(palette, "zh-CN", 15, 40);
    for line in &narrow.lines {
        assert_eq!(line.len(), 15);
        for (index, cell) in line.iter().enumerate() {
            let wide_lead = !cell.wide_continuation
                && crate::runtime::theme::preview_char_width(
                    cell.grapheme.chars().next().unwrap_or(' '),
                ) >= 2;
            if wide_lead {
                assert!(
                    line.get(index + 1)
                        .is_some_and(|next| next.wide_continuation),
                    "wide lead at column {index} lost its continuation cell"
                );
            }
        }
    }
}

#[test]
fn settings_preview_paints_cursor_selection_and_palette_colors() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_settings_appearance();
    runtime.note_ui_scale_factor(1.0);
    let palette = runtime.settings_appearance_palette();
    let frame = preview_frame(&runtime);
    let columns = u16::try_from(frame.width / frame.cell_width).expect("columns");
    let rows = u16::try_from(frame.height / frame.cell_height).expect("rows");
    let content =
        crate::runtime::theme::preview_content(palette, runtime.ui_language(), columns, rows);

    // Bitmap background is the terminal palette background (the surface token
    // only shows in the padding/remainder gutter).
    assert_eq!(
        frame_cell_pixel(&frame, columns - 1, rows - 1),
        color_rgba(palette.background),
        "preview cell padding must use the palette background"
    );

    // Block cursor on the prompt's trailing cell uses the palette cursor color,
    // exactly like the live terminal renderer.
    assert_eq!(content.cursor, Some((23, 1)), "cursor on the prompt row");
    let (cursor_column, cursor_row) = content.cursor.expect("cursor");
    assert_eq!(
        frame_cell_pixel(&frame, cursor_column, cursor_row),
        color_rgba(palette.cursor)
    );

    // The sample's selection row is highlighted through the renderer's normal
    // selection path (solid palette.selection behind the glyphs). With the
    // compact 128px preview surface the middle sample rows may be dropped, so
    // selection is only asserted when the fitted viewport still keeps it.
    if let Some(selection) = content.selection {
        assert_eq!(
            frame_cell_pixel(&frame, 9, selection.start.row),
            color_rgba(palette.selection),
            "selection highlight must use palette.selection"
        );
    }

    // ANSI swatches keep their palette entries (background + foreground cell).
    assert_eq!(
        frame_cell_pixel(&frame, 5, 3),
        color_rgba(palette.ansi(0)),
        "ANSI swatch cell must use the palette ANSI entry"
    );
}

#[test]
fn settings_preview_updates_immediately_on_theme_change() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.open_settings_appearance();
    runtime.note_ui_scale_factor(1.0);

    runtime.select_settings_appearance_scheme("dracula");
    let palette = runtime.settings_appearance_palette();
    let dracula = builtin_palette(&runtime.theme_catalog, "dracula");
    assert_eq!(palette.background, dracula.background);
    assert_ne!(palette.background, TerminalPalette::DEFAULT.background);

    let frame = preview_frame(&runtime);
    let columns = u16::try_from(frame.width / frame.cell_width).expect("columns");
    let rows = u16::try_from(frame.height / frame.cell_height).expect("rows");
    // The last viewport row is padding, so the whole row is palette background.
    assert_eq!(
        frame_cell_pixel(&frame, columns - 1, rows - 1),
        color_rgba(dracula.background)
    );

    // Font/fallback-font drafts do not change the preview typography any more:
    // the sample always uses the default terminal font/size while the palette
    // (above) still follows the draft immediately.
    runtime.update_settings_appearance_font_size("22");
    let cell = preview_frame(&runtime);
    let default = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    assert_eq!(
        (cell.cell_width, cell.cell_height),
        default,
        "preview font size stays at the default 16 px despite the draft edit"
    );
    runtime.update_settings_appearance_backup_font("/nonexistent/preview-font.ttf");
    assert!(
        runtime.projection().settings_appearance_preview.is_some(),
        "invalid fallback fonts must not remove the preview"
    );
}

// ---------------------------------------------------------------------------
// TERM-4: Session Editor appearance - ComboBox rows + live preview
// ---------------------------------------------------------------------------

fn session_editor_preview(runtime: &AppRuntime) -> yshell_terminal::TerminalFrame {
    runtime
        .projection()
        .session_editor_preview
        .expect("Session Editor preview frame")
}

fn editor_appearance_row<'a>(
    projection: &'a AppProjection,
    key: &str,
) -> &'a crate::runtime::TriStateFieldData {
    projection
        .editor_appearance_fields
        .iter()
        .find(|field| field.key == key)
        .unwrap_or_else(|| panic!("Session Editor appearance row `{key}`"))
}

fn folder_editor_row(
    fields: &[crate::runtime::TriStateFieldData],
    key: &str,
) -> crate::runtime::TriStateFieldData {
    fields
        .iter()
        .find(|field| field.key == key)
        .unwrap_or_else(|| panic!("Folder Editor row `{key}`"))
        .clone()
}

/// Index of one option label; the WinComboBox model is exactly `options`, so
/// this is also the index the combo reports through `selected(index)`.
fn choice_index(field: &crate::runtime::TriStateFieldData, label: &str) -> i32 {
    let index = field
        .options
        .iter()
        .position(|option| option == label)
        .unwrap_or_else(|| panic!("option `{label}` missing from {:?}", field.options));
    i32::try_from(index).expect("option index fits i32")
}

#[test]
fn session_editor_preview_only_renders_while_appearance_is_active() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);

    let opened = runtime.start_new_saved_session_editor();
    assert!(opened.editor_modal_visible);
    assert_eq!(opened.editor_section_text, "general");
    assert!(
        opened.session_editor_preview.is_none(),
        "the editor preview must not render outside the Appearance section"
    );

    let appearance = runtime.select_session_editor_appearance();
    // 原 Appearance 分区按原型改名 Terminal Style（section id `terminal-style`）。
    assert_eq!(appearance.editor_section_text, "terminal-style");
    let frame = appearance
        .session_editor_preview
        .expect("Session Editor preview on the Appearance section");

    // Same physical cell metrics as the live terminal at the same DPR + font
    // (16 px default), i.e. no preview-only clamp.
    let expected = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    assert_eq!((frame.cell_width, frame.cell_height), expected);
    // 1:1 physical-pixel bitmap floored into the fixed surface area.
    let area = crate::runtime::theme::PREVIEW_AREA_PX;
    let (columns, rows) = crate::runtime::theme::preview_grid_size(area, 1.0, expected);
    assert_eq!(frame.width, u32::from(columns) * u32::from(expected.0));
    assert_eq!(frame.height, u32::from(rows) * u32::from(expected.1));
    assert!(frame.width as f32 <= area.0);
    assert!(frame.height as f32 <= area.1);

    // The editor preview follows the window DPR like Settings (125% / 200%).
    for scale in [1.25_f32, 2.0] {
        runtime.note_ui_scale_factor(scale);
        let scaled = session_editor_preview(&runtime);
        let expected =
            yshell_terminal::TerminalRenderer::with_scale_factor(16.0, scale).cell_size();
        assert_eq!(
            (scaled.cell_width, scaled.cell_height),
            expected,
            "editor preview cell metrics must match the live terminal at {scale}x DPI"
        );
        let (columns, rows) = crate::runtime::theme::preview_grid_size(area, scale, expected);
        assert_eq!(scaled.width, u32::from(columns) * u32::from(expected.0));
        assert_eq!(scaled.height, u32::from(rows) * u32::from(expected.1));
        assert!(scaled.width as f32 <= area.0 * scale);
        assert!(scaled.height as f32 <= area.1 * scale);
    }
    runtime.note_ui_scale_factor(1.0);

    // Moving to another section drops the frame (no rasterization while the
    // preview is not visible).
    let general = runtime.select_session_editor_general();
    assert!(general.session_editor_preview.is_none());

    // Closing the editor drops it as well.
    runtime.select_session_editor_appearance();
    let closed = runtime.request_close_session_editor_modal();
    assert!(!closed.editor_modal_visible);
    assert!(closed.session_editor_preview.is_none());
}

/// Settings → Appearance and Session Editor → Terminal Style must render the
/// same preview grid: one shared [`PREVIEW_AREA_PX`], therefore identical
/// bitmap dimensions, cell metrics and row/column counts for the same
/// font/DPI. Regression guard for the old 420×198 vs 480×98 split.
#[test]
fn settings_and_session_editor_previews_share_the_same_bitmap_size() {
    use crate::runtime::theme::PREVIEW_AREA_PX;

    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);

    let settings = runtime
        .open_settings_appearance()
        .settings_appearance_preview
        .expect("Settings preview frame");
    let session = runtime
        .start_new_saved_session_editor()
        .session_editor_preview;
    assert!(
        session.is_none(),
        "editor preview must not render outside the Appearance section"
    );
    let session = runtime
        .select_session_editor_appearance()
        .session_editor_preview
        .expect("Session Editor preview frame");

    assert_eq!(
        (settings.width, settings.height),
        (session.width, session.height),
        "both previews must rasterize the same shared bitmap area"
    );
    assert_eq!(
        (settings.cell_width, settings.cell_height),
        (session.cell_width, session.cell_height),
        "both previews must use the same live-terminal cell metrics"
    );
    assert!(settings.width as f32 <= PREVIEW_AREA_PX.0);
    assert!(settings.height as f32 <= PREVIEW_AREA_PX.1);

    let expected = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    let (columns, rows) = crate::runtime::theme::preview_grid_size(PREVIEW_AREA_PX, 1.0, expected);
    assert_eq!(settings.width, u32::from(columns) * u32::from(expected.0));
    assert_eq!(settings.height, u32::from(rows) * u32::from(expected.1));
}

#[test]
fn session_editor_choice_combo_updates_the_draft_and_preview() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);
    runtime.start_new_saved_session_editor();
    let opened = runtime.select_session_editor_appearance();

    // A new session inherits the resolved theme; the row exposes the resolved
    // display name plus a ComboBox model of every scheme.
    let scheme_row = editor_appearance_row(&opened, "appearance.color_scheme");
    assert_eq!(scheme_row.kind, "choice");
    assert_eq!(scheme_row.state, "inherit");
    let default_index = choice_index(scheme_row, "gTerm Default");
    assert_eq!(scheme_row.selected, default_index);
    assert_eq!(scheme_row.value, "gTerm Default");
    assert!(scheme_row
        .options
        .iter()
        .any(|option| option == "gTerm Default"));

    // Selecting an index (what WinComboBox reports) flips the field to explicit,
    // stores the scheme id in the draft and re-renders the preview immediately.
    let dracula_index = choice_index(scheme_row, "Dracula");
    let selected = runtime.select_editor_scheme_index(dracula_index);
    let row = editor_appearance_row(&selected, "appearance.color_scheme").clone();
    assert_eq!(row.state, "explicit");
    assert_eq!(row.selected, dracula_index);
    assert_eq!(row.value, "dracula");
    assert_eq!(runtime.editor.theme.theme.color_scheme.text, "dracula");
    assert!(runtime.editor.theme.theme.color_scheme.explicit);

    let dracula = builtin_palette(&runtime.theme_catalog, "dracula");
    let frame = session_editor_preview(&runtime);
    let columns = u16::try_from(frame.width / frame.cell_width).expect("columns");
    let rows = u16::try_from(frame.height / frame.cell_height).expect("rows");
    // The last viewport row is padding, so the whole row is palette background.
    assert_eq!(
        frame_cell_pixel(&frame, columns - 1, rows - 1),
        color_rgba(dracula.background),
        "the preview must show the selected scheme immediately"
    );

    // Font family is a choice too: picking an index stores that preset label in
    // the draft (what save resolves) and keeps the preview rendered.
    let font_row = editor_appearance_row(&selected, "appearance.font_family").clone();
    assert_eq!(font_row.kind, "choice");
    assert!(font_row.selected >= 0);
    let font_index = font_row.selected;
    let font_label = font_row.options[usize::try_from(font_index).expect("index")].clone();
    let font_selected = runtime.select_editor_font_index(font_index);
    let row = editor_appearance_row(&font_selected, "appearance.font_family").clone();
    assert_eq!(row.state, "explicit");
    assert_eq!(row.value, font_label);
    assert!(font_selected.session_editor_preview.is_some());

    // Font-size edits only change the real terminal; every preview keeps the
    // default terminal typography so a tiny draft size never shrinks the sample.
    let default = yshell_terminal::TerminalRenderer::with_scale_factor(16.0, 1.0).cell_size();
    let resized = runtime.update_editor_theme_field("appearance.font_size", "22");
    let frame = resized
        .session_editor_preview
        .expect("preview after a font-size edit");
    assert_eq!(
        (frame.cell_width, frame.cell_height),
        default,
        "the preview ignores the 22 px editor draft"
    );
    let huge = runtime.update_editor_theme_field("appearance.font_size", "40");
    let frame = huge.session_editor_preview.expect("preview at 40 px");
    assert_eq!(
        (frame.cell_width, frame.cell_height),
        default,
        "large draft sizes never enlarge the preview either"
    );

    // Invalid text keeps the inherited size and the preview alive (save still
    // reports the error later).
    runtime.update_editor_theme_field("appearance.font_size", "0");
    assert!(runtime.projection().session_editor_preview.is_some());
}

#[test]
fn session_editor_discard_restores_the_persisted_theme() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);

    runtime.select_saved_session_by_id("saved-one");
    runtime
        .load_selected_saved_session_into_editor()
        .expect("load editor");
    let opened = runtime.select_session_editor_appearance();
    let baseline = editor_appearance_row(&opened, "appearance.color_scheme").clone();
    assert_eq!(baseline.state, "inherit");
    let baseline_index = baseline.selected;

    let dracula_index = choice_index(&baseline, "Dracula");
    runtime.select_editor_scheme_index(dracula_index);
    let dirty = runtime.projection();
    assert!(dirty.editor_is_dirty);
    assert!(dirty.session_editor_preview.is_some());
    assert_eq!(
        editor_appearance_row(&dirty, "appearance.color_scheme").state,
        "explicit"
    );

    // Cancel -> Discard Changes: no save happens, the preview disappears and the
    // saved session keeps its inherited theme.
    runtime.request_close_session_editor_modal();
    let closed = runtime.confirm_discard_session_editor();
    assert!(!closed.editor_modal_visible);
    assert!(closed.session_editor_preview.is_none());
    assert!(
        runtime
            .config_document
            .find_session("saved-one")
            .expect("saved session")
            .terminal
            .is_none(),
        "discard must not write the draft theme"
    );

    // Reopening renders the persisted state again.
    runtime
        .load_selected_saved_session_into_editor()
        .expect("reload editor");
    let reopened = runtime.select_session_editor_appearance();
    let scheme = editor_appearance_row(&reopened, "appearance.color_scheme");
    assert_eq!(scheme.state, "inherit");
    assert_eq!(scheme.selected, baseline_index);
    assert!(reopened.session_editor_preview.is_some());
}

#[test]
fn folder_editor_choice_rows_feed_the_combo_box() {
    let temp = tempdir().expect("tempdir");
    store_with_prod_folder(temp.path());
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");

    let opened = runtime
        .open_folder_editor("folder-prod")
        .expect("open folder editor");
    let scheme_row = folder_editor_row(
        &opened.folder_editor_appearance_fields,
        "appearance.color_scheme",
    );
    assert_eq!(scheme_row.kind, "choice");
    assert_eq!(scheme_row.state, "explicit");
    assert_eq!(scheme_row.value, "nord");
    assert_eq!(scheme_row.selected, choice_index(&scheme_row, "Nord"));

    // Picking another option by index updates the folder draft (the same path
    // WinComboBox uses) and keeps the row's selected index in sync.
    let dracula_index = choice_index(&scheme_row, "Dracula");
    let selected = runtime.select_folder_editor_scheme_index(dracula_index);
    let row = folder_editor_row(
        &selected.folder_editor_appearance_fields,
        "appearance.color_scheme",
    );
    assert_eq!(row.selected, dracula_index);
    assert_eq!(row.value, "dracula");
    assert!(runtime.folder_editor.theme.color_scheme.explicit);

    // Logging format is the other Folder Editor choice row.
    let format_row = folder_editor_row(&opened.folder_editor_logging_fields, "logging.format");
    assert_eq!(format_row.kind, "choice");
    assert_eq!(
        format_row.options,
        vec!["raw".to_owned(), "sanitized".to_owned()]
    );
    let selected = runtime.select_folder_editor_log_format_index(1);
    let format_row = folder_editor_row(&selected.folder_editor_logging_fields, "logging.format");
    assert_eq!(format_row.selected, 1);
    assert_eq!(format_row.value, "sanitized");

    // Saving still works with the combo-driven draft.
    runtime.save_folder_editor().expect("save folder defaults");
    let folder = runtime
        .config_document
        .find_folder("folder-prod")
        .expect("folder");
    assert_eq!(
        folder
            .terminal
            .as_ref()
            .and_then(|terminal| terminal.color_scheme.as_deref()),
        Some("dracula")
    );
    assert_eq!(
        folder
            .logging
            .as_ref()
            .map(|logging| logging.format.as_str()),
        Some("sanitized")
    );
}

#[test]
fn saving_a_theme_with_an_empty_name_is_rejected_and_keeps_the_editor_open() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    runtime.note_ui_scale_factor(1.0);
    runtime.open_theme_manager();
    let cloned = runtime.clone_color_theme("dracula").expect("clone");
    let user_id = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.selected)
        .expect("selected clone")
        .id
        .clone();
    assert!(cloned.theme_editor_open);

    let _ = runtime.update_theme_editor_name("   ");
    let error = runtime
        .save_theme_editor()
        .expect_err("empty theme name must be rejected");
    assert!(
        error.to_string().contains("theme name"),
        "unexpected error: {error}"
    );
    let after = runtime.projection();
    assert!(
        after.theme_editor_open,
        "editor must stay open for correction"
    );
    assert!(after
        .theme_manager_rows
        .iter()
        .any(|row| { row.id == user_id && row.name == "Dracula Copy" && !row.builtin }));

    let _ = runtime.update_theme_editor_name("Valid Theme Name");
    let saved = runtime.save_theme_editor().expect("valid save");
    assert!(!saved.theme_editor_open);
    assert!(saved
        .theme_manager_rows
        .iter()
        .any(|row| row.id == user_id && row.name == "Valid Theme Name"));
}

#[test]
fn settings_save_applies_saved_font_size_and_family_to_already_open_terminals() {
    let temp = tempdir().expect("tempdir");
    let _store = tab_test_store(temp.path(), 2);
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let _ = open_saved_tab(&mut runtime, "saved-0");
    let first = runtime.active_session_id.clone().expect("active session");
    let before = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .clone();
    assert_eq!(before.font_size, 16.0);

    // D17 still holds for direct config edits outside the Settings Save path:
    // the open terminal keeps the appearance captured when it was created.
    runtime.config_document.terminal.font_size = Some(40);
    assert_eq!(
        runtime
            .sessions
            .get(&first)
            .expect("session")
            .appearance()
            .font_size,
        16.0
    );
    runtime.config_document.terminal.font_size = Some(16);

    // Settings -> Appearance draft + Save (the GPUI dialog's SaveAll path):
    // the already-open terminal re-resolves the saved font size and family.
    let options = runtime.settings_appearance.font_options();
    let family = options
        .iter()
        .find(|label| !label.eq_ignore_ascii_case("DejaVu Sans Mono"))
        .cloned();
    runtime.open_settings_appearance();
    runtime.update_settings_appearance_font_size("22");
    if let Some(family) = family.as_deref() {
        runtime.update_settings_appearance_font_family(family);
    }
    let saved = runtime.save_settings_all().expect("save settings");
    assert!(!saved.settings_appearance_visible);
    let after = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .clone();
    assert_eq!(after.font_size, 22.0);
    let expected = crate::runtime::theme::terminal_appearance(
        &runtime.config_document.terminal,
        &runtime.theme_catalog,
    );
    assert_eq!(after, expected);
    assert!(
        after.rejected_fonts.is_empty(),
        "the selected Host preset must resolve to an existing font: {:?}",
        after.rejected_fonts
    );
    if let Some(family) = family.as_deref() {
        assert_eq!(
            runtime.config_document.terminal.font_family.as_deref(),
            Some(family)
        );
        assert_ne!(
            after.font, before.font,
            "the chosen non-default font family must replace the captured default face"
        );
        if let yshell_terminal::PrimaryFont::Family(faces) = &after.font.primary {
            assert!(
                faces.regular.is_file(),
                "the resolved font face must exist on disk: {}",
                faces.regular.display()
            );
        }
    }
    // Reopening Settings projects the persisted selection (text, option list
    // and selected index) rather than a stale draft.
    let reopened = runtime.open_settings_appearance();
    assert_eq!(reopened.settings_appearance_font_size_text, "22");
    let reopened_index = reopened.settings_appearance_font_index;
    assert!(
        reopened_index >= 0
            && usize::try_from(reopened_index)
                .ok()
                .and_then(|index| reopened.settings_appearance_font_options.get(index))
                .is_some(),
        "reopened font index {reopened_index} must point into the projected options"
    );
    if let Some(family) = family.as_deref() {
        assert_eq!(reopened.settings_appearance_font_family_text, family);
        assert_eq!(
            reopened
                .settings_appearance_font_options
                .get(reopened_index as usize)
                .map(String::as_str),
            Some(family)
        );
    }
    let _ = runtime.close_settings_appearance();

    // A terminal opened after saving resolves the same saved appearance.
    let _ = open_saved_tab(&mut runtime, "saved-1");
    let second = runtime.active_session_id.clone().expect("second session");
    assert_eq!(
        runtime
            .sessions
            .get(&second)
            .expect("session")
            .appearance()
            .font_size,
        22.0
    );
}

#[test]
fn cold_runtime_projects_persisted_appearance_on_first_open() {
    let temp = tempdir().expect("tempdir");
    {
        let mut runtime =
            AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
        runtime.open_settings_appearance();
        runtime.update_settings_appearance_font_size("18");
        runtime.update_settings_appearance_font_family("Consolas");
        let saved = runtime.save_settings_all().expect("save settings");
        assert!(!saved.settings_appearance_visible);
        assert_eq!(saved.settings_appearance_font_size_text, "18");
        assert_eq!(saved.settings_appearance_font_family_text, "Consolas");
    }

    // BUG-B4-1 regression: a freshly constructed runtime (cold Host start) must
    // already carry the persisted Appearance draft, before any open/close cycle.
    let mut cold =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("cold runtime");
    let before_open = cold.projection();
    assert_eq!(before_open.settings_appearance_font_size_text, "18");
    assert_eq!(before_open.settings_appearance_font_family_text, "Consolas");
    assert_eq!(before_open.settings_appearance_font_index, 0);

    let first_open = cold.open_settings_appearance();
    assert_eq!(first_open.settings_appearance_font_size_text, "18");
    assert_eq!(first_open.settings_appearance_font_family_text, "Consolas");
    assert_eq!(first_open.settings_appearance_font_index, 0);
    assert!(first_open.settings_appearance_visible);

    // Saving directly from the first-open draft must keep the persisted font
    // rather than overwrite it with Default DejaVu/16.
    let saved_again = cold.save_settings_all().expect("save first-open draft");
    assert_eq!(saved_again.settings_appearance_font_size_text, "18");
    assert_eq!(saved_again.settings_appearance_font_family_text, "Consolas");
    let reloaded =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("reloaded");
    assert_eq!(
        reloaded.projection().settings_appearance_font_size_text,
        "18"
    );
    assert_eq!(
        reloaded.projection().settings_appearance_font_family_text,
        "Consolas"
    );
}

#[test]
fn custom_font_file_and_backup_font_persist_and_apply_to_open_terminals() {
    // S5: the GPUI Appearance Browse buttons dispatch the picked `.ttf`/`.otf`
    // path through the existing Host draft actions
    // (`update_settings_appearance_font_family` / `..._backup_font`). The Host
    // validates the files on Save, persists them, projects the custom primary
    // path as the selected font option, and re-resolves open terminals.
    let temp = tempdir().expect("tempdir");
    let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("yshell-terminal")
        .join("assets")
        .join("DejaVuSansMono.ttf");
    assert!(
        asset.is_file(),
        "bundled font asset must exist at {}",
        asset.display()
    );
    let fonts_dir = temp.path().join("fonts with spaces");
    std::fs::create_dir_all(&fonts_dir).expect("fonts dir");
    let picked_primary = fonts_dir.join("Custom Primary.ttf");
    let picked_backup = fonts_dir.join("Custom Fallback.otf");
    std::fs::copy(&asset, &picked_primary).expect("copy primary font");
    std::fs::copy(&asset, &picked_backup).expect("copy backup font");
    let primary_text = picked_primary.display().to_string();
    let backup_text = picked_backup.display().to_string();

    let _store = tab_test_store(temp.path(), 2);
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let _ = open_saved_tab(&mut runtime, "saved-0");
    let first = runtime.active_session_id.clone().expect("active session");
    runtime.open_settings_appearance();

    let drafted_family = runtime.update_settings_appearance_font_family(&primary_text);
    assert_eq!(
        drafted_family.settings_appearance_font_family_text,
        primary_text
    );
    let option_count = drafted_family.settings_appearance_font_options.len();
    assert!(option_count > 0);
    assert_eq!(
        drafted_family
            .settings_appearance_font_options
            .last()
            .map(String::as_str),
        Some(primary_text.as_str()),
        "the picked custom font path is appended as the selected Host option"
    );
    assert_eq!(
        drafted_family.settings_appearance_font_index,
        i32::try_from(option_count - 1).expect("index fits i32")
    );
    let drafted_backup = runtime.update_settings_appearance_backup_font(&backup_text);
    assert_eq!(
        drafted_backup.settings_appearance_backup_font_text,
        backup_text
    );

    let saved = runtime.save_settings_all().expect("save settings");
    assert!(!saved.settings_appearance_visible);
    assert_eq!(saved.settings_appearance_font_family_text, primary_text);
    assert_eq!(saved.settings_appearance_backup_font_text, backup_text);

    // Persisted to config.toml as the existing primary/backup font fields.
    let persisted = ConfigStore::new(temp.path())
        .load_or_recover()
        .expect("reload")
        .document
        .terminal;
    assert_eq!(
        persisted.font_family.as_deref(),
        Some(primary_text.as_str())
    );
    assert_eq!(persisted.backup_font.as_deref(), Some(backup_text.as_str()));

    // The already-open terminal re-resolved the picked custom primary font and
    // the picked backup face; both real font files load without rejection.
    let after = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .clone();
    assert!(
        after.rejected_fonts.is_empty(),
        "valid picked fonts must load: {:?}",
        after.rejected_fonts
    );
    assert_eq!(
        after.font.primary,
        yshell_terminal::PrimaryFont::File(picked_primary.clone())
    );
    assert_eq!(after.font.fallback_files, vec![picked_backup.clone()]);

    // A cold runtime projects the custom paths again and resolves the same
    // primary/fallback selection for terminals opened after the restart.
    let reopened = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("cold runtime after custom font save");
    let projection = reopened.projection();
    assert_eq!(
        projection.settings_appearance_font_family_text,
        primary_text
    );
    assert_eq!(projection.settings_appearance_backup_font_text, backup_text);
    assert!(
        projection
            .settings_appearance_font_options
            .iter()
            .any(|option| option == &primary_text),
        "the current imported font path must stay selectable after reopen"
    );
    let reopened_index = projection.settings_appearance_font_index;
    assert!(reopened_index >= 0);
    assert_eq!(
        projection
            .settings_appearance_font_options
            .get(reopened_index as usize)
            .map(String::as_str),
        Some(primary_text.as_str())
    );
    let appearance = crate::runtime::theme::terminal_appearance(
        &reopened.config_document.terminal,
        &reopened.theme_catalog,
    );
    assert_eq!(
        appearance.font.primary,
        yshell_terminal::PrimaryFont::File(picked_primary.clone())
    );
    assert_eq!(appearance.font.fallback_files, vec![picked_backup.clone()]);
    assert!(appearance.rejected_fonts.is_empty());

    // Clear backup font (UI Clear → empty draft update + Save): only the
    // backup path is removed; the custom primary font stays persisted and the
    // open terminal drops its fallback files.
    runtime.open_settings_appearance();
    let cleared = runtime.update_settings_appearance_backup_font("");
    assert_eq!(cleared.settings_appearance_backup_font_text, "");
    let saved_clear = runtime.save_settings_all().expect("save cleared backup");
    assert_eq!(saved_clear.settings_appearance_backup_font_text, "");
    assert_eq!(runtime.config_document.terminal.backup_font, None);
    assert_eq!(
        runtime.config_document.terminal.font_family.as_deref(),
        Some(primary_text.as_str())
    );
    let after_clear = runtime
        .sessions
        .get(&first)
        .expect("session")
        .appearance()
        .clone();
    assert!(after_clear.font.fallback_files.is_empty());
    assert_eq!(
        after_clear.font.primary,
        yshell_terminal::PrimaryFont::File(picked_primary.clone())
    );

    // A path that is no longer a file is rejected by Save: Settings stays open
    // with an inline font-family error and the persisted config is untouched.
    runtime.open_settings_appearance();
    let missing = temp.path().join("missing-font.ttf").display().to_string();
    runtime.update_settings_appearance_font_family(&missing);
    let rejected = runtime.save_settings_all().expect("save rejects missing");
    assert!(rejected.settings_appearance_visible);
    assert!(
        rejected
            .settings_appearance_status_text
            .contains("appearance.font_family"),
        "expected a font-family rejection, got {:?}",
        rejected.settings_appearance_status_text
    );
    assert_eq!(
        runtime.config_document.terminal.font_family.as_deref(),
        Some(primary_text.as_str()),
        "a rejected Save must keep the previously persisted custom font"
    );
}

// ---- Stage E E9: font path validation / Windows Fonts protection ----------

#[test]
fn custom_font_path_validation_covers_extension_missing_directory_and_fonts_dir() {
    use crate::runtime::theme::{validate_custom_font_path, validate_custom_font_path_against};

    let temp = tempdir().expect("tempdir");
    let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("yshell-terminal")
        .join("assets")
        .join("DejaVuSansMono.ttf");
    let picked = temp.path().join("picked");
    std::fs::create_dir_all(&picked).expect("picked dir");

    // A real `.ttf`/`.otf` outside the protected folders is accepted.
    let ok_ttf = picked.join("Ok Mono.ttf");
    let ok_otf = picked.join("Ok Mono.OTF");
    std::fs::copy(&asset, &ok_ttf).expect("copy ttf");
    std::fs::copy(&asset, &ok_otf).expect("copy otf");
    assert_eq!(
        validate_custom_font_path(&ok_ttf.display().to_string()),
        Ok(())
    );
    assert_eq!(
        validate_custom_font_path(&ok_otf.display().to_string()),
        Ok(())
    );

    // Wrong extensions are rejected even when the file exists and is a real
    // font: `.ttc`, `.woff2`, `.ttf.exe`, a directory and a bare file name.
    for name in ["collection.ttc", "web.woff2", "double.ttf.exe", "readme"] {
        let path = picked.join(name);
        std::fs::copy(&asset, &path).expect("copy bad-extension font");
        let error = validate_custom_font_path(&path.display().to_string())
            .expect_err("unsupported extension must be rejected");
        assert!(
            error.contains(".ttf or .otf"),
            "extension error should explain the supported formats: {error}"
        );
    }
    let directory = picked.join("looks-like-font.ttf");
    std::fs::create_dir_all(&directory).expect("directory named .ttf");
    let error = validate_custom_font_path(&directory.display().to_string())
        .expect_err("a directory named .ttf is not a font file");
    assert!(
        error.contains("directory"),
        "directory error should be explicit: {error}"
    );
    let missing = picked.join("missing-font.otf");
    let error = validate_custom_font_path(&missing.display().to_string())
        .expect_err("a missing .ttf/.otf must be rejected");
    assert!(
        error.contains("was not found"),
        "missing-file error should be explicit: {error}"
    );
    assert!(
        validate_custom_font_path("   ").is_err(),
        "an empty picked path is rejected"
    );

    // Windows Fonts directory protection, exercised with a temp folder that
    // plays the role of `%WINDIR%\Fonts` on every target. A real `.ttf` inside
    // it is rejected with the protected-folder explanation, including through
    // `..` traversal and with mixed separators; a sibling `Fonts2` folder and
    // files with a shared textual prefix but different component are NOT
    // protected.
    let protected = temp.path().join("Windows").join("Fonts");
    std::fs::create_dir_all(&protected).expect("fake Fonts dir");
    let protected_font = protected.join("segoe.ttf");
    std::fs::copy(&asset, &protected_font).expect("copy protected font");
    for candidate in [
        protected_font.clone(),
        temp.path()
            .join("Windows")
            .join("Fonts")
            .join("..")
            .join("Fonts")
            .join("segoe.ttf"),
    ] {
        let error = validate_custom_font_path_against(
            &candidate.display().to_string(),
            std::slice::from_ref(&protected),
        )
        .expect_err("fonts inside the Windows Fonts directory must be rejected");
        assert!(
            error.contains("Windows Fonts directory") && error.contains("copy it"),
            "protected-folder error should explain the rule: {error}"
        );
    }
    let sibling_dir = temp.path().join("Windows").join("Fonts2");
    std::fs::create_dir_all(&sibling_dir).expect("sibling dir");
    let sibling_font = sibling_dir.join("segoe.ttf");
    std::fs::copy(&asset, &sibling_font).expect("copy sibling font");
    assert_eq!(
        validate_custom_font_path_against(
            &sibling_font.display().to_string(),
            std::slice::from_ref(&protected)
        ),
        Ok(()),
        "only a real path-component prefix counts as inside the protected folder"
    );

    // On Windows, a real installed system font from `%WINDIR%\Fonts` must be
    // rejected by the production validation regardless of whether the temp
    // folder test above runs. Skipped only if this machine has no consola.ttf.
    #[cfg(windows)]
    if let Some(windir) = std::env::var_os("WINDIR") {
        let real_system_font = PathBuf::from(windir).join("Fonts").join("consola.ttf");
        if real_system_font.is_file() {
            let error = validate_custom_font_path(&real_system_font.display().to_string())
                .expect_err("real system font under Windows\\Fonts is protected");
            assert!(
                error.contains("Windows Fonts directory"),
                "unexpected error for the real system font: {error}"
            );
        }
    }
}

#[test]
fn settings_save_rejects_backup_font_with_unsupported_extension_and_keeps_config() {
    let temp = tempdir().expect("tempdir");
    let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("yshell-terminal")
        .join("assets")
        .join("DejaVuSansMono.ttf");
    let temp_backup = temp.path().join("not-really-a-font.ttc");
    std::fs::copy(&asset, &temp_backup).expect("copy font with bad extension");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let baseline = runtime.config_document.terminal.clone();
    runtime.open_settings_appearance();
    runtime.update_settings_appearance_backup_font(&temp_backup.display().to_string());
    let rejected = runtime
        .save_settings_all()
        .expect("validation failure is projected, not an Err");
    assert!(
        rejected.settings_appearance_visible,
        "Settings stays open so the inline error is visible"
    );
    assert_eq!(
        rejected.settings_appearance_backup_font_text,
        temp_backup.display().to_string()
    );
    assert!(
        rejected
            .settings_appearance_status_text
            .contains("appearance.backup_font")
            && rejected
                .settings_appearance_status_text
                .contains(".ttf or .otf"),
        "expected an inline backup-font format rejection, got {:?}",
        rejected.settings_appearance_status_text
    );
    assert_eq!(
        runtime.config_document.terminal.backup_font, baseline.backup_font,
        "a rejected Save must not persist the unsupported backup font"
    );
    assert_eq!(
        runtime.config_document.terminal.font_family,
        baseline.font_family
    );
    let reloaded = AppRuntime::new_with_keychain(temp.path().to_path_buf(), None)
        .expect("cold runtime")
        .projection();
    assert_eq!(reloaded.settings_appearance_backup_font_text, "");
}

// ---- Stage E E9: every role + ANSI swatch round-trips through Save ---------

#[test]
fn all_role_and_ansi_swatches_save_reload_and_apply_as_default_after_restart() {
    let temp = tempdir().expect("tempdir");
    let mut runtime =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("runtime");
    let baseline_scheme = runtime.config_document.terminal.color_scheme.clone();
    runtime.open_theme_manager();
    let cloned = runtime.clone_color_theme("dracula").expect("clone");
    let user_id = cloned
        .theme_manager_rows
        .iter()
        .find(|row| row.selected)
        .expect("selected clone")
        .id
        .clone();
    assert!(cloned.theme_editor_open);
    assert_eq!(cloned.theme_editor_foreground, "#f8f8f2");
    runtime.update_theme_editor_name("All Swatches E9");

    // The four role colors: all four are editable, unknown role ids ignored.
    let roles = [
        ("foreground", "#0a1111"),
        ("background", "#1b2222"),
        ("cursor", "#2c3333"),
        ("selection", "#3d4444"),
    ];
    for (role, hex) in roles {
        let projected = runtime.update_theme_editor_role_color(role, hex);
        match role {
            "foreground" => assert_eq!(projected.theme_editor_foreground, hex),
            "background" => assert_eq!(projected.theme_editor_background, hex),
            "cursor" => assert_eq!(projected.theme_editor_cursor, hex),
            "selection" => assert_eq!(projected.theme_editor_selection, hex),
            _ => unreachable!(),
        }
    }
    let bogus = runtime.update_theme_editor_role_color("bogus", "#ffffff");
    assert_eq!(bogus.theme_editor_foreground, "#0a1111");
    assert_eq!(bogus.theme_editor_selection, "#3d4444");

    // All 16 ANSI indexes are editable; the list length stays exactly 16 and
    // out-of-range indexes are ignored rather than panicking.
    let ansi: Vec<String> = (0..16u8)
        .map(|index| {
            format!(
                "#{:02x}{:02x}{:02x}",
                0x40 + index,
                0x80 + index,
                0xc0 - index
            )
        })
        .collect();
    for (index, hex) in ansi.iter().enumerate() {
        let projected = runtime.update_theme_editor_ansi_color(index as i32, hex);
        assert_eq!(projected.theme_editor_ansi.len(), 16);
        assert_eq!(projected.theme_editor_ansi[index], *hex);
    }
    let ignored_high = runtime.update_theme_editor_ansi_color(16, "#ffffff");
    let ignored_low = runtime.update_theme_editor_ansi_color(-1, "#ffffff");
    assert_eq!(ignored_high.theme_editor_ansi, ansi);
    assert_eq!(ignored_low.theme_editor_ansi, ansi);

    // A malformed hex typed in any field is rejected on Save and the editor
    // stays open for correction; nothing is persisted.
    runtime.update_theme_editor_ansi_color(15, "not-a-hex");
    let bad = runtime
        .save_theme_editor()
        .expect_err("invalid hex must be rejected");
    assert!(
        bad.to_string().contains("invalid color"),
        "unexpected validation error: {bad}"
    );
    assert!(runtime.projection().theme_editor_open);
    runtime.update_theme_editor_ansi_color(15, &ansi[15]);

    // Save (Save = save and close), then reopen the editor: every one of the 20
    // colors comes back from the persisted user theme, and the default theme
    // has not changed (Save never applies).
    let saved = runtime.save_theme_editor().expect("save theme");
    assert!(!saved.theme_editor_open);
    assert_eq!(
        runtime.config_document.terminal.color_scheme, baseline_scheme,
        "saving a user theme must not silently change the global default"
    );
    let reopened = runtime.open_theme_editor(&user_id);
    assert!(reopened.theme_editor_open && !reopened.theme_editor_builtin);
    assert_eq!(reopened.theme_editor_id, user_id);
    assert_eq!(reopened.theme_editor_name, "All Swatches E9");
    assert_eq!(reopened.theme_editor_foreground, roles[0].1);
    assert_eq!(reopened.theme_editor_background, roles[1].1);
    assert_eq!(reopened.theme_editor_cursor, roles[2].1);
    assert_eq!(reopened.theme_editor_selection, roles[3].1);
    assert_eq!(reopened.theme_editor_ansi, ansi);
    let closed = runtime.close_theme_editor();
    assert!(!closed.theme_editor_open);

    // Cold restart: the user theme file is re-read and every color survives.
    let mut restarted =
        AppRuntime::new_with_keychain(temp.path().to_path_buf(), None).expect("cold runtime");
    let cold_manager = restarted.open_theme_manager();
    assert!(cold_manager
        .theme_manager_rows
        .iter()
        .any(|row| { row.id == user_id && row.name == "All Swatches E9" && !row.builtin }));
    let cold_editor = restarted.open_theme_editor(&user_id);
    assert_eq!(cold_editor.theme_editor_foreground, roles[0].1);
    assert_eq!(cold_editor.theme_editor_background, roles[1].1);
    assert_eq!(cold_editor.theme_editor_cursor, roles[2].1);
    assert_eq!(cold_editor.theme_editor_selection, roles[3].1);
    assert_eq!(cold_editor.theme_editor_ansi, ansi);
    restarted.close_theme_editor();

    // Apply the edited theme as the default (select row + apply), reopen the
    // manager and check the preview palette reflects every edited swatch.
    let row_index = cold_manager
        .theme_manager_rows
        .iter()
        .position(|row| row.id == user_id)
        .expect("user row");
    let _ = restarted.select_theme_manager_row(row_index as i32);
    let applied = restarted
        .apply_theme_manager_selection()
        .expect("apply theme");
    assert_eq!(
        restarted.config_document.terminal.color_scheme.as_deref(),
        Some(user_id.as_str())
    );
    assert!(applied
        .theme_manager_rows
        .iter()
        .any(|row| row.id == user_id && row.current && row.selected));
    let expected = crate::runtime::theme::palette_from_color_theme(
        restarted
            .theme_catalog
            .get_user(&user_id)
            .expect("saved user theme"),
    );
    let actual =
        crate::runtime::theme::lookup_scheme_palette(Some(&user_id), &restarted.theme_catalog);
    assert_eq!(actual, expected);
    let rgb = |color: TerminalColor| [color.red, color.green, color.blue];
    assert_eq!(rgb(actual.foreground), [0x0a, 0x11, 0x11]);
    assert_eq!(rgb(actual.background), [0x1b, 0x22, 0x22]);
    assert_eq!(rgb(actual.cursor), [0x2c, 0x33, 0x33]);
    assert_eq!(rgb(actual.selection), [0x3d, 0x44, 0x44]);
    for (index, hex) in ansi.iter().enumerate() {
        let color = actual.ansi(index as u8);
        let expected_rgb = [
            u8::from_str_radix(&hex[1..3], 16).expect("r"),
            u8::from_str_radix(&hex[3..5], 16).expect("g"),
            u8::from_str_radix(&hex[5..7], 16).expect("b"),
        ];
        assert_eq!(
            rgb(color),
            expected_rgb,
            "ANSI {index} must reflect the edited swatch"
        );
    }
}
