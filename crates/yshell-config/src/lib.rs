//! Configuration support for `YShell`.
//!
//! The crate owns versioned TOML configuration, profile inheritance, saved
//! session-tree editing, Quick Connect parsing, and file-store recovery.

pub mod ids;
pub mod keys;
pub mod names;
pub mod paths;
pub mod plugins;
pub mod proxies;
pub mod quick_connect;
pub mod schema;
pub mod sessions;
pub mod store;
pub mod themes;

pub use ids::generate_opaque_id;
pub use keys::{KeyCatalog, KeyCatalogError, KEYS_DIR_NAME};
pub use names::{sanitize_entry_name, validate_entry_name, NameError};
pub use paths::{discover_config_dir, ConfigPathError, ConfigPathResolver, OperatingSystem};
pub use plugins::{
    is_valid_plugin_id, validate_plugin_id, PluginRecord, PluginRegistry, PluginSettings,
    PluginStore, PluginStoreError, PLUGINS_DIR_NAME, PLUGIN_REGISTRY_SCHEMA_VERSION,
    REGISTRY_FILE_NAME, SETTINGS_DIR_NAME,
};
pub use proxies::{ProxyCatalog, ProxyCatalogError, PROXIES_DIR_NAME};
pub use quick_connect::{parse_quick_connect, QuickConnectError, QuickConnectTarget};
pub use schema::{
    clamp_sftp_max_parallel_transfers, default_mcp_port, migrate_value,
    migrate_value_with_warnings, AccentColor, AppearanceMode, AppearanceProfile, AuthMethod,
    AuthProfile, ConfigDocument, ConfigSchemaError, ConfigWarning, DockSlot, Encoding,
    FolderExplicitSections, FolderProfile, HostKeyPolicy, KeyProfile, LayoutProfile,
    LoggingProfile, LoginScriptProfile, LoginStep, LoginStepAction, McpListenMode,
    MiddleClickAction, MultiLinePastePolicy, NewTabMode, PanelId, PanelSide, PanelSlot,
    PrivateKeySource, ProxyProfile, ProxyProtocol, QuickCommandGroupProfile, QuickCommandProfile,
    QuickConnectEntry, QuickConnectProfile, ResolvedSessionProfile, RightClickAction,
    SerialConnectionProfile, SerialFlowControl, SerialNewline, SerialParity, SerialProfile,
    SerialProfileError, SerialStopBits, SessionBasicEdit, SessionExplicitPages, SessionProfile,
    SessionType, SftpConflictAction, SftpProfile, SshAuthenticationProfile, SshConnectionProfile,
    TelnetConnectionProfile, TelnetLocalEcho, TelnetProfile, TerminalProfile, TunnelForward,
    TunnelForwardKind, TunnelProfile, UiProfile, WideLineMode, LOGIN_STEP_MAX_WAIT_MILLIS,
    QUICK_COMMAND_COMMAND_MAX_CHARS, QUICK_COMMAND_GROUPS_MAX, QUICK_COMMAND_GROUP_NAME_MAX_CHARS,
    QUICK_COMMAND_LABEL_MAX_CHARS, SCHEMA_VERSION, SFTP_MAX_PARALLEL_TRANSFERS_MAX,
    SFTP_MAX_PARALLEL_TRANSFERS_MIN,
};
pub use sessions::{SessionTreeError, SessionTreeStore, FOLDER_META_FILE_NAME, SESSIONS_DIR_NAME};
pub use store::{ConfigStore, ConfigStoreError, LoadOutcome};
pub use themes::{
    allocate_user_theme_id, resolve_shipped_themes_dir, ColorTheme, ThemeCatalog,
    ThemeCatalogError, DEFAULT_THEME_ID, THEMES_DIR_NAME,
};
