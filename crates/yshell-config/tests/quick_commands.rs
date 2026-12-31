//! Quick Commands config persistence contract (`[[quick_commands]]`).

use tempfile::tempdir;
use yshell_config::{
    ConfigDocument, ConfigStore, QuickCommandGroupProfile, QuickCommandProfile,
    QUICK_COMMAND_GROUPS_MAX, QUICK_COMMAND_GROUP_NAME_MAX_CHARS,
};

#[test]
fn quick_commands_round_trip_through_config_toml() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let document = ConfigDocument {
        quick_commands: vec![
            QuickCommandProfile {
                id: "quick-command-10000001".to_owned(),
                label: "List files".to_owned(),
                command: "ls -la".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "quick-command-10000002".to_owned(),
                label: "Disk usage".to_owned(),
                command: "df -h".to_owned(),
                group_id: String::new(),
            },
        ],
        ..ConfigDocument::default()
    };
    store.save(&document).expect("save config");

    let raw = std::fs::read_to_string(store.config_file()).expect("config.toml");
    assert!(raw.contains("[[quick_commands]]"), "{raw}");
    assert!(raw.contains("label = \"List files\""), "{raw}");
    assert!(raw.contains("command = \"ls -la\""), "{raw}");

    let reloaded = store.load_or_recover().expect("reload").document;
    assert_eq!(reloaded.quick_commands, document.quick_commands);
}

#[test]
fn empty_quick_commands_are_omitted_from_config_toml() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    store.save(&ConfigDocument::default()).expect("save config");

    let raw = std::fs::read_to_string(store.config_file()).expect("config.toml");
    // `[ui.layout.panel_slots]` legitimately mentions the `quick_commands`
    // panel, but there must be no persisted command rows.
    assert!(!raw.contains("[[quick_commands]]"), "{raw}");

    let reloaded = store.load_or_recover().expect("reload").document;
    assert!(reloaded.quick_commands.is_empty());
}

#[test]
fn missing_quick_commands_table_loads_as_empty() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    std::fs::write(store.config_file(), "schema_version = 2\n").expect("write legacy config");

    let reloaded = store.load_or_recover().expect("reload").document;
    assert!(reloaded.quick_commands.is_empty());
}

#[test]
fn sanitize_trims_rows_drops_empty_entries_and_repairs_ids() {
    let mut document = ConfigDocument {
        quick_commands: vec![
            QuickCommandProfile {
                id: "quick-command-1".to_owned(),
                label: "  List files  ".to_owned(),
                command: "  ls -la \n".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "".to_owned(),
                label: "Top".to_owned(),
                command: "top".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "quick-command-1".to_owned(),
                label: "Uptime".to_owned(),
                command: "uptime".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "quick-command-empty".to_owned(),
                label: "Not runnable".to_owned(),
                command: "   ".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "quick-command-multiline".to_owned(),
                label: "Two lines".to_owned(),
                command: "ls\npwd".to_owned(),
                group_id: String::new(),
            },
            QuickCommandProfile {
                id: "quick-command-long".to_owned(),
                label: "x".repeat(81),
                command: "ls".to_owned(),
                group_id: String::new(),
            },
        ],
        ..ConfigDocument::default()
    };

    let warnings = document.sanitize();
    assert!(warnings.is_empty());
    assert_eq!(document.quick_commands.len(), 3);
    assert_eq!(document.quick_commands[0].label, "List files");
    assert_eq!(document.quick_commands[0].command, "ls -la");
    let ids: std::collections::BTreeSet<_> = document
        .quick_commands
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    assert_eq!(ids.len(), 3, "duplicate/missing ids must be repaired");
    assert!(!ids.contains("quick-command-empty"));
}

#[test]
fn groups_and_group_association_round_trip_through_config_toml() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let document = ConfigDocument {
        quick_command_groups: vec![
            QuickCommandGroupProfile {
                id: "quick-command-group-10000001".to_owned(),
                name: "Docker".to_owned(),
            },
            QuickCommandGroupProfile {
                id: "quick-command-group-10000002".to_owned(),
                name: "Logs".to_owned(),
            },
        ],
        quick_commands: vec![
            QuickCommandProfile {
                id: "quick-command-10000001".to_owned(),
                label: "List containers".to_owned(),
                command: "docker ps -a".to_owned(),
                group_id: "quick-command-group-10000001".to_owned(),
            },
            QuickCommandProfile {
                id: "quick-command-10000002".to_owned(),
                label: "Tail syslog".to_owned(),
                command: "tail -f /var/log/syslog".to_owned(),
                group_id: "quick-command-group-10000002".to_owned(),
            },
            QuickCommandProfile {
                id: "quick-command-10000003".to_owned(),
                label: "Uptime".to_owned(),
                command: "uptime".to_owned(),
                group_id: String::new(),
            },
        ],
        ..ConfigDocument::default()
    };
    store.save(&document).expect("save config");

    let raw = std::fs::read_to_string(store.config_file()).expect("config.toml");
    assert!(raw.contains("[[quick_command_groups]]"), "{raw}");
    assert!(raw.contains("name = \"Docker\""), "{raw}");
    assert!(
        raw.contains("group_id = \"quick-command-group-10000001\""),
        "{raw}"
    );
    assert!(raw.contains("[[quick_commands]]"), "{raw}");

    let reloaded = store.load_or_recover().expect("reload").document;
    assert_eq!(reloaded.quick_command_groups, document.quick_command_groups);
    assert_eq!(reloaded.quick_commands, document.quick_commands);
    assert_eq!(
        reloaded.quick_commands[2].group_id, "",
        "an ungrouped row must not persist a group_id key"
    );
}

#[test]
fn legacy_flat_config_without_groups_loads_losslessly() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    // Exactly the flat Stage D shape: no `quick_command_groups`, no `group_id`.
    std::fs::write(
        store.config_file(),
        r#"schema_version = 2

[[quick_commands]]
id = "quick-command-10000001"
label = "List files"
command = "ls -la"

[[quick_commands]]
id = "quick-command-10000002"
label = "Disk usage"
command = "df -h"
"#,
    )
    .expect("write legacy config");

    let reloaded = store.load_or_recover().expect("reload").document;
    assert!(reloaded.quick_command_groups.is_empty());
    assert_eq!(reloaded.quick_commands.len(), 2);
    assert_eq!(reloaded.quick_commands[0].id, "quick-command-10000001");
    assert_eq!(reloaded.quick_commands[0].label, "List files");
    assert_eq!(reloaded.quick_commands[0].command, "ls -la");
    assert_eq!(reloaded.quick_commands[0].group_id, "");
    assert_eq!(reloaded.quick_commands[1].group_id, "");
}

#[test]
fn empty_groups_are_omitted_and_flat_config_stays_byte_identical() {
    let temp = tempdir().expect("tempdir");
    let store = ConfigStore::new(temp.path());
    let document = ConfigDocument {
        quick_commands: vec![QuickCommandProfile {
            id: "quick-command-10000001".to_owned(),
            label: "List files".to_owned(),
            command: "ls -la".to_owned(),
            group_id: String::new(),
        }],
        ..ConfigDocument::default()
    };
    store.save(&document).expect("save config");
    let raw = std::fs::read_to_string(store.config_file()).expect("config.toml");
    assert!(!raw.contains("quick_command_groups"), "{raw}");
    assert!(!raw.contains("group_id"), "{raw}");
}

#[test]
fn sanitize_normalizes_groups_and_clears_unknown_group_references() {
    let mut document = ConfigDocument {
        quick_command_groups: vec![
            QuickCommandGroupProfile {
                id: "group-a".to_owned(),
                name: "  Docker  ".to_owned(),
            },
            QuickCommandGroupProfile {
                id: "".to_owned(),
                name: "Logs".to_owned(),
            },
            QuickCommandGroupProfile {
                id: "group-a".to_owned(),
                name: "Duplicate".to_owned(),
            },
            QuickCommandGroupProfile {
                id: "group-empty".to_owned(),
                name: "   ".to_owned(),
            },
            QuickCommandGroupProfile {
                id: "group-long".to_owned(),
                name: "x".repeat(QUICK_COMMAND_GROUP_NAME_MAX_CHARS + 1),
            },
            QuickCommandGroupProfile {
                id: "group-multiline".to_owned(),
                name: "Two\nLines".to_owned(),
            },
        ],
        quick_commands: vec![
            QuickCommandProfile {
                id: "quick-command-1".to_owned(),
                label: "In docker".to_owned(),
                command: "docker ps".to_owned(),
                group_id: "  group-a  ".to_owned(),
            },
            QuickCommandProfile {
                id: "quick-command-2".to_owned(),
                label: "Ghost group".to_owned(),
                command: "uptime".to_owned(),
                group_id: "group-that-does-not-exist".to_owned(),
            },
        ],
        ..ConfigDocument::default()
    };
    let warnings = document.sanitize();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(document.quick_command_groups.len(), 3);
    assert_eq!(document.quick_command_groups[0].name, "Docker");
    assert_eq!(document.quick_command_groups[0].id, "group-a");
    assert_eq!(document.quick_command_groups[1].name, "Logs");
    let generated = document.quick_command_groups[1].id.clone();
    assert!(generated.starts_with("quick-command-group-"));
    assert_eq!(document.quick_command_groups[2].name, "Duplicate");
    let repaired_duplicate = document.quick_command_groups[2].id.clone();
    assert!(repaired_duplicate.starts_with("quick-command-group-"));
    assert_ne!(repaired_duplicate, "group-a");
    assert_ne!(repaired_duplicate, generated);
    assert_eq!(document.quick_commands[0].group_id, "group-a");
    assert_eq!(
        document.quick_commands[1].group_id, "",
        "unknown group reference falls back to ungrouped, row is kept"
    );
    assert_eq!(document.quick_commands.len(), 2);
}

#[test]
fn sanitize_caps_groups_and_ungroups_rows_of_dropped_groups() {
    let mut document = ConfigDocument {
        quick_command_groups: (0..=QUICK_COMMAND_GROUPS_MAX)
            .map(|index| QuickCommandGroupProfile {
                id: format!("group-{index}"),
                name: format!("Group {index}"),
            })
            .collect(),
        quick_commands: vec![QuickCommandProfile {
            id: "quick-command-1".to_owned(),
            label: "Late".to_owned(),
            command: "ls".to_owned(),
            group_id: format!("group-{QUICK_COMMAND_GROUPS_MAX}"),
        }],
        ..ConfigDocument::default()
    };
    let warnings = document.sanitize();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].to_string().contains("maximum"), "{warnings:?}");
    assert_eq!(
        document.quick_command_groups.len(),
        QUICK_COMMAND_GROUPS_MAX
    );
    assert_eq!(document.quick_commands.len(), 1);
    assert_eq!(document.quick_commands[0].group_id, "");
}
