//! Built-in session icon presets shared by the Session Editor, saved-session
//! tree and tabs.
//!
//! Persisted `SessionProfile.icon` values use stable ids (`server`, `cloud`, …).
//! Index `0` is the default terminal, `3` is reserved for a custom image path,
//! and the remaining presets use `4..=16` so existing editor payloads stay
//! compatible. Custom image paths are not loaded in the tree yet; they fall
//! back to the existing `link` icon.

/// Reserved Session Editor index for a custom image path.
pub(crate) const CUSTOM_SESSION_ICON_INDEX: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SessionIconPreset {
    pub(crate) id: &'static str,
    pub(crate) index: i32,
    pub(crate) icon_name: &'static str,
}

/// Every built-in session icon, in Session Editor picker order.
pub(crate) const SESSION_ICON_PRESETS: &[SessionIconPreset] = &[
    SessionIconPreset {
        id: "terminal",
        index: 0,
        icon_name: "terminal",
    },
    SessionIconPreset {
        id: "server",
        index: 1,
        icon_name: "session-server",
    },
    SessionIconPreset {
        id: "database",
        index: 2,
        icon_name: "session-database",
    },
    SessionIconPreset {
        id: "cloud",
        index: 4,
        icon_name: "session-cloud",
    },
    SessionIconPreset {
        id: "container",
        index: 5,
        icon_name: "session-container",
    },
    SessionIconPreset {
        id: "network",
        index: 6,
        icon_name: "session-network",
    },
    SessionIconPreset {
        id: "firewall",
        index: 7,
        icon_name: "session-firewall",
    },
    SessionIconPreset {
        id: "storage",
        index: 8,
        icon_name: "session-storage",
    },
    SessionIconPreset {
        id: "backup",
        index: 9,
        icon_name: "session-backup",
    },
    SessionIconPreset {
        id: "monitor",
        index: 10,
        icon_name: "session-monitor",
    },
    SessionIconPreset {
        id: "proxy",
        index: 11,
        icon_name: "session-proxy",
    },
    SessionIconPreset {
        id: "bastion",
        index: 12,
        icon_name: "session-bastion",
    },
    SessionIconPreset {
        id: "workstation",
        index: 13,
        icon_name: "session-workstation",
    },
    SessionIconPreset {
        id: "web",
        index: 14,
        icon_name: "session-web",
    },
    SessionIconPreset {
        id: "mail",
        index: 15,
        icon_name: "session-mail",
    },
    SessionIconPreset {
        id: "vpn",
        index: 16,
        icon_name: "session-vpn",
    },
];

/// Built-in icon index for a persisted id (never the reserved custom index).
pub(crate) fn session_icon_index_for_id(id: &str) -> Option<i32> {
    SESSION_ICON_PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.index)
}

/// Persisted id (and GPUI asset name) for a built-in editor index.
pub(crate) fn session_icon_id_for_index(index: i32) -> Option<&'static str> {
    SESSION_ICON_PRESETS
        .iter()
        .find(|preset| preset.index == index)
        .map(|preset| preset.id)
}

/// GPUI asset name for a persisted `SessionProfile.icon` value.
///
/// New built-in ids render their dedicated `session-*` asset. Legacy preset
/// values and custom image paths keep their previous fallback icons.
pub fn session_tree_icon_name(icon: Option<&str>) -> &'static str {
    let Some(value) = icon.map(str::trim).filter(|value| !value.is_empty()) else {
        return "terminal";
    };
    if let Some(preset) = SESSION_ICON_PRESETS
        .iter()
        .find(|preset| preset.id == value)
    {
        return preset.icon_name;
    }
    match value {
        "globe" => "globe",
        "home" => "home",
        "code" => "code",
        "folder" => "folder",
        "link" => "link",
        _ => "link",
    }
}

#[cfg(test)]
mod tests {
    use super::{
        session_icon_id_for_index, session_icon_index_for_id, session_tree_icon_name,
        CUSTOM_SESSION_ICON_INDEX, SESSION_ICON_PRESETS,
    };

    #[test]
    fn maps_presets_and_defaults() {
        assert_eq!(session_tree_icon_name(None), "terminal");
        assert_eq!(session_tree_icon_name(Some("")), "terminal");
        assert_eq!(session_tree_icon_name(Some("terminal")), "terminal");
        assert_eq!(session_tree_icon_name(Some("server")), "session-server");
        assert_eq!(session_tree_icon_name(Some("database")), "session-database");
        assert_eq!(session_tree_icon_name(Some("cloud")), "session-cloud");
        assert_eq!(session_tree_icon_name(Some("vpn")), "session-vpn");
        assert_eq!(session_tree_icon_name(Some("globe")), "globe");
        assert_eq!(session_tree_icon_name(Some("/icons/custom.png")), "link");
    }

    #[test]
    fn builtin_presets_round_trip_ids_and_indices() {
        assert_eq!(SESSION_ICON_PRESETS.len(), 16);
        for preset in SESSION_ICON_PRESETS {
            assert_eq!(session_icon_index_for_id(preset.id), Some(preset.index));
            assert_eq!(session_icon_id_for_index(preset.index), Some(preset.id));
            assert_eq!(session_tree_icon_name(Some(preset.id)), preset.icon_name);
            assert_ne!(preset.index, CUSTOM_SESSION_ICON_INDEX);
        }
        assert_eq!(session_icon_id_for_index(CUSTOM_SESSION_ICON_INDEX), None);
        assert_eq!(session_icon_index_for_id("C:/icons/custom.png"), None);
    }
}
