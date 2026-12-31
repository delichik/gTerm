//! Xshell-style session tree: folders are directories, sessions are TOML files.
//!
//! Layout under `{config_dir}/sessions/`:
//! ```text
//! Prod/
//!   .folder.toml
//!   web.toml
//!   Nested/
//!     .folder.toml
//!     api.toml
//! ```

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    names::{
        name_collides, names_equal_ignore_case, sanitize_entry_name, validate_entry_name, NameError,
    },
    schema::{
        AppearanceProfile, AuthProfile, FolderExplicitSections, FolderProfile, LoggingProfile,
        LoginScriptProfile, SerialConnectionProfile, SessionProfile, SftpProfile,
        SshAuthenticationProfile, SshConnectionProfile, TelnetConnectionProfile, TerminalProfile,
        TunnelProfile,
    },
};

/// Directory name under the config root that holds the session tree.
pub const SESSIONS_DIR_NAME: &str = "sessions";

/// Sidecar file storing a folder's stable id and optional profile overrides.
pub const FOLDER_META_FILE_NAME: &str = ".folder.toml";

/// File-backed session tree rooted at `{config_dir}/sessions`.
#[derive(Debug, Clone)]
pub struct SessionTreeStore {
    root: PathBuf,
}

/// Errors from loading or mutating the on-disk session tree.
#[derive(Debug)]
pub enum SessionTreeError {
    Io(io::Error),
    Name(NameError),
    Parse { path: PathBuf, message: String },
    Serialize(toml::ser::Error),
    NotFound(String),
    Ambiguous(String),
}

impl std::fmt::Display for SessionTreeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "session tree I/O error: {error}"),
            Self::Name(error) => write!(f, "session tree name error: {error}"),
            Self::Parse { path, message } => {
                write!(f, "failed to parse {}: {message}", path.display())
            }
            Self::Serialize(error) => write!(f, "session serialization error: {error}"),
            Self::NotFound(id) => write!(f, "session tree entry `{id}` was not found"),
            Self::Ambiguous(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for SessionTreeError {}

impl From<io::Error> for SessionTreeError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<NameError> for SessionTreeError {
    fn from(value: NameError) -> Self {
        Self::Name(value)
    }
}

impl From<toml::ser::Error> for SessionTreeError {
    fn from(value: toml::ser::Error) -> Self {
        Self::Serialize(value)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct FolderMetaFile {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logging: Option<LoggingProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appearance: Option<AppearanceProfile>,
    /// Folder Editor page-level Custom markers (optional in older files).
    #[serde(default, skip_serializing_if = "FolderExplicitSections::is_default")]
    pub explicit_sections: FolderExplicitSections,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth: Option<AuthProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sftp: Option<SftpProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<TunnelProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_script: Option<LoginScriptProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_connection: Option<SshConnectionProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub telnet_connection: Option<TelnetConnectionProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serial_connection: Option<SerialConnectionProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_authentication: Option<SshAuthenticationProfile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

impl SessionTreeStore {
    /// Creates a store rooted at `{config_root}/sessions`.
    #[must_use]
    pub fn new(config_root: impl AsRef<Path>) -> Self {
        Self {
            root: config_root.as_ref().join(SESSIONS_DIR_NAME),
        }
    }

    /// Directory that holds the session tree.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Loads the folder tree from disk. Missing directory yields an empty tree.
    ///
    /// Corrupt individual files are skipped and reported as warnings.
    pub fn load(&self) -> (Vec<FolderProfile>, Vec<String>) {
        let mut warnings = Vec::new();
        if !self.root.exists() {
            return (Vec::new(), warnings);
        }
        match self.load_folder_children(&self.root, &mut warnings) {
            Ok(folders) => (folders, warnings),
            Err(error) => {
                warnings.push(format!(
                    "failed to read session tree at {}: {error}",
                    self.root.display()
                ));
                (Vec::new(), warnings)
            }
        }
    }

    /// Writes an entire folder tree (used for legacy migration). Replaces the
    /// existing `sessions/` directory contents.
    pub fn write_tree(&self, folders: &[FolderProfile]) -> Result<(), SessionTreeError> {
        if self.root.exists() {
            fs::remove_dir_all(&self.root)?;
        }
        fs::create_dir_all(&self.root)?;
        for folder in folders {
            self.write_folder_recursive(&self.root, folder)?;
        }
        Ok(())
    }

    /// Ensures a folder directory and `.folder.toml` exist on disk.
    pub fn ensure_folder(
        &self,
        folders: &[FolderProfile],
        folder_id: &str,
    ) -> Result<PathBuf, SessionTreeError> {
        let segments = folder_name_segments(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        let path = self.path_from_segments(&segments)?;
        fs::create_dir_all(&path)?;
        let folder = find_folder(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        self.write_folder_meta(&path, folder)?;
        Ok(path)
    }

    /// Creates a new folder directory under `parent_id` (or tree root when `None`).
    pub fn create_folder(
        &self,
        folders: &mut Vec<FolderProfile>,
        parent_id: Option<&str>,
        folder: FolderProfile,
    ) -> Result<(), SessionTreeError> {
        let name = validate_entry_name(&folder.name)?;
        let mut folder = folder;
        folder.name = name.clone();

        let sibling_names: Vec<String> = match parent_id {
            None => folders.iter().map(|f| f.name.clone()).collect(),
            Some(parent_id) => {
                let parent = find_folder_mut(folders, parent_id)
                    .ok_or_else(|| SessionTreeError::NotFound(parent_id.to_owned()))?;
                parent
                    .folders
                    .iter()
                    .map(|f| f.name.clone())
                    .chain(parent.sessions.iter().map(|s| s.name.clone()))
                    .collect()
            }
        };
        if name_collides(&name, sibling_names.iter().map(String::as_str)) {
            return Err(NameError::Collision { name }.into());
        }

        let parent_path = match parent_id {
            None => {
                fs::create_dir_all(&self.root)?;
                self.root.clone()
            }
            Some(parent_id) => self.ensure_folder(folders, parent_id)?,
        };
        let path = parent_path.join(&name);
        if path.exists() {
            return Err(NameError::Collision { name }.into());
        }
        fs::create_dir_all(&path)?;
        self.write_folder_meta(&path, &folder)?;

        match parent_id {
            None => folders.push(folder),
            Some(parent_id) => {
                find_folder_mut(folders, parent_id)
                    .ok_or_else(|| SessionTreeError::NotFound(parent_id.to_owned()))?
                    .folders
                    .push(folder);
            }
        }
        Ok(())
    }

    /// Persists folder metadata (overrides) without renaming.
    pub fn save_folder_meta(
        &self,
        folders: &[FolderProfile],
        folder_id: &str,
    ) -> Result<(), SessionTreeError> {
        let path = self.ensure_folder(folders, folder_id)?;
        let folder = find_folder(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        self.write_folder_meta(&path, folder)
    }

    /// Renames a folder on disk and in memory (rejects duplicate sibling names).
    pub fn rename_folder(
        &self,
        folders: &mut [FolderProfile],
        folder_id: &str,
        new_name: &str,
    ) -> Result<PathBuf, SessionTreeError> {
        let validated = validate_entry_name(new_name)?;
        let old_path = self.path_for_folder(folders, folder_id)?;
        let parent_dir = old_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.root.clone());
        let new_path = parent_dir.join(&validated);
        if old_path != new_path && new_path.exists() {
            return Err(SessionTreeError::Ambiguous(format!(
                "a folder named `{validated}` already exists"
            )));
        }
        if old_path != new_path && old_path.exists() {
            fs::rename(&old_path, &new_path)?;
        } else {
            fs::create_dir_all(&new_path)?;
        }
        let folder = find_folder_mut(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        folder.name = validated;
        self.write_folder_meta(&new_path, folder)?;
        Ok(new_path)
    }

    /// Writes (or renames) a session file under its parent folder.
    ///
    /// `folders` must already contain the updated session profile. When the
    /// display name changed, the previous `*.toml` is removed.
    pub fn save_session(
        &self,
        folders: &[FolderProfile],
        session_id: &str,
        previous_name: Option<&str>,
    ) -> Result<PathBuf, SessionTreeError> {
        let (folder_id, session) = find_session_with_parent(folders, session_id)
            .ok_or_else(|| SessionTreeError::NotFound(session_id.to_owned()))?;
        let name = validate_entry_name(&session.name)?;
        let folder_path = self.ensure_folder(folders, folder_id)?;
        let sibling_names: Vec<&str> = find_folder(folders, folder_id)
            .map(|folder| {
                folder
                    .sessions
                    .iter()
                    .filter(|s| s.id != session_id)
                    .map(|s| s.name.as_str())
                    .chain(folder.folders.iter().map(|f| f.name.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        if name_collides(&name, sibling_names) {
            return Err(NameError::Collision { name }.into());
        }

        if let Some(previous) = previous_name {
            let previous = previous.trim();
            if !previous.is_empty() && !names_equal_ignore_case(previous, &name) {
                let old_path = folder_path.join(format!("{previous}.toml"));
                if old_path.exists() {
                    let _ = fs::remove_file(&old_path);
                }
            }
        }

        let path = folder_path.join(format!("{name}.toml"));
        let mut to_write = session.clone();
        to_write.name = name;
        atomic_write_toml(&path, &to_write)?;
        Ok(path)
    }

    /// Inserts a new session into `folder_id` in memory and on disk.
    pub fn add_session(
        &self,
        folders: &mut [FolderProfile],
        folder_id: &str,
        mut session: SessionProfile,
    ) -> Result<(), SessionTreeError> {
        let name = validate_entry_name(&session.name)?;
        session.name = name.clone();
        let folder = find_folder_mut(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        let sibling_names: Vec<&str> = folder
            .sessions
            .iter()
            .map(|s| s.name.as_str())
            .chain(folder.folders.iter().map(|f| f.name.as_str()))
            .collect();
        if name_collides(&name, sibling_names) {
            return Err(NameError::Collision { name }.into());
        }
        if folder.sessions.iter().any(|s| s.id == session.id) {
            return Err(SessionTreeError::Ambiguous(format!(
                "session id `{}` already exists",
                session.id
            )));
        }
        folder.sessions.push(session.clone());
        self.save_session(folders, &session.id, None)?;
        Ok(())
    }

    /// Updates an existing session in memory and on disk.
    pub fn update_session(
        &self,
        folders: &mut [FolderProfile],
        session: SessionProfile,
    ) -> Result<(), SessionTreeError> {
        let session_id = session.id.clone();
        let previous_name = find_session(folders, &session_id)
            .map(|existing| existing.name.clone())
            .ok_or_else(|| SessionTreeError::NotFound(session_id.clone()))?;
        let name = validate_entry_name(&session.name)?;
        {
            let target = find_session_mut(folders, &session_id)
                .ok_or_else(|| SessionTreeError::NotFound(session_id.clone()))?;
            *target = SessionProfile {
                name: name.clone(),
                ..session
            };
        }
        self.save_session(folders, &session_id, Some(&previous_name))?;
        Ok(())
    }

    /// Moves a saved session into `target_folder_id`, persisting it under
    /// `new_name`, and mirrors the move in the in-memory tree.
    ///
    /// The file is renamed before the in-memory tree is touched; the rename is
    /// rolled back if writing the moved profile fails. `new_name` must not
    /// collide with another session or sub-folder of the target (callers
    /// allocate a sibling-unique name first). Moving a session into its
    /// current folder only renames it.
    pub fn move_session(
        &self,
        folders: &mut [FolderProfile],
        session_id: &str,
        target_folder_id: &str,
        new_name: &str,
    ) -> Result<SessionProfile, SessionTreeError> {
        let validated = validate_entry_name(new_name)?;
        let (source_folder_id, session) = find_session_with_parent(folders, session_id)
            .map(|(folder_id, session)| (folder_id.to_owned(), session.clone()))
            .ok_or_else(|| SessionTreeError::NotFound(session_id.to_owned()))?;
        let target_folder = find_folder(folders, target_folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(target_folder_id.to_owned()))?;
        if source_folder_id == target_folder_id {
            if session.name == validated {
                return Ok(session);
            }
            let mut updated = session;
            updated.name = validated;
            self.update_session(folders, updated)?;
            return find_session(folders, session_id)
                .cloned()
                .ok_or_else(|| SessionTreeError::NotFound(session_id.to_owned()));
        }
        let sibling_names: Vec<&str> = target_folder
            .sessions
            .iter()
            .filter(|candidate| candidate.id != session_id)
            .map(|candidate| candidate.name.as_str())
            .chain(
                target_folder
                    .folders
                    .iter()
                    .map(|folder| folder.name.as_str()),
            )
            .collect();
        if name_collides(&validated, sibling_names) {
            return Err(NameError::Collision { name: validated }.into());
        }
        let old_path = self
            .path_for_folder(folders, &source_folder_id)?
            .join(format!("{}.toml", session.name));
        let target_dir = self.ensure_folder(folders, target_folder_id)?;
        let new_path = target_dir.join(format!("{validated}.toml"));
        if new_path.exists() {
            return Err(NameError::Collision { name: validated }.into());
        }
        let renamed_file = old_path.exists();
        if renamed_file {
            fs::rename(&old_path, &new_path)?;
        }
        let mut moved = session;
        moved.name = validated.clone();
        // The file name and the persisted `name` field must agree; rewrite the
        // renamed file (or create it when the source had no file yet).
        if let Err(error) = atomic_write_toml(&new_path, &moved) {
            if renamed_file {
                let _ = fs::rename(&new_path, &old_path);
            } else {
                let _ = fs::remove_file(&new_path);
            }
            return Err(error);
        }
        // From here on the file lives in the target folder; mirror that in
        // memory and roll the file back if the in-memory tree cannot follow.
        let Some(removed) = remove_session(folders, session_id) else {
            if renamed_file {
                let _ = fs::rename(&new_path, &old_path);
            } else {
                let _ = fs::remove_file(&new_path);
            }
            return Err(SessionTreeError::NotFound(session_id.to_owned()));
        };
        let Some(target) = find_folder_mut(folders, target_folder_id) else {
            if let Some(source) = find_folder_mut(folders, &source_folder_id) {
                source.sessions.push(removed);
            }
            if renamed_file {
                let _ = fs::rename(&new_path, &old_path);
            } else {
                let _ = fs::remove_file(&new_path);
            }
            return Err(SessionTreeError::NotFound(target_folder_id.to_owned()));
        };
        target.sessions.push(moved.clone());
        Ok(moved)
    }

    /// Removes a session from memory and deletes its file.
    pub fn delete_session(
        &self,
        folders: &mut [FolderProfile],
        session_id: &str,
    ) -> Result<SessionProfile, SessionTreeError> {
        let (folder_id, session) = find_session_with_parent(folders, session_id)
            .ok_or_else(|| SessionTreeError::NotFound(session_id.to_owned()))?;
        let folder_path = self.path_for_folder(folders, folder_id)?;
        let file_path = folder_path.join(format!("{}.toml", session.name));
        if file_path.exists() {
            fs::remove_file(&file_path)?;
        }
        let removed = remove_session(folders, session_id)
            .ok_or_else(|| SessionTreeError::NotFound(session_id.to_owned()))?;
        Ok(removed)
    }

    /// Removes a folder (and its descendants) from memory and disk.
    pub fn delete_folder(
        &self,
        folders: &mut Vec<FolderProfile>,
        folder_id: &str,
    ) -> Result<FolderProfile, SessionTreeError> {
        let path = self.path_for_folder(folders, folder_id)?;
        if path.exists() {
            fs::remove_dir_all(&path)?;
        }
        remove_folder(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))
    }

    fn path_for_folder(
        &self,
        folders: &[FolderProfile],
        folder_id: &str,
    ) -> Result<PathBuf, SessionTreeError> {
        let segments = folder_name_segments(folders, folder_id)
            .ok_or_else(|| SessionTreeError::NotFound(folder_id.to_owned()))?;
        self.path_from_segments(&segments)
    }

    fn path_from_segments(&self, segments: &[String]) -> Result<PathBuf, SessionTreeError> {
        let mut path = self.root.clone();
        for segment in segments {
            let name = validate_entry_name(segment)?;
            path.push(name);
        }
        Ok(path)
    }

    fn write_folder_recursive(
        &self,
        parent: &Path,
        folder: &FolderProfile,
    ) -> Result<(), SessionTreeError> {
        let name = sanitize_entry_name(&folder.name, &folder.id);
        let path = parent.join(name);
        fs::create_dir_all(&path)?;
        self.write_folder_meta(&path, folder)?;
        for session in &folder.sessions {
            let session_name = sanitize_entry_name(&session.name, &session.id);
            let mut to_write = session.clone();
            to_write.name = session_name.clone();
            atomic_write_toml(&path.join(format!("{session_name}.toml")), &to_write)?;
        }
        for child in &folder.folders {
            self.write_folder_recursive(&path, child)?;
        }
        Ok(())
    }

    fn write_folder_meta(
        &self,
        folder_path: &Path,
        folder: &FolderProfile,
    ) -> Result<(), SessionTreeError> {
        let meta = FolderMetaFile {
            id: folder.id.clone(),
            terminal: folder.terminal.clone(),
            logging: folder.logging.clone(),
            appearance: folder.appearance.clone(),
            explicit_sections: folder.explicit_sections,
            auth: folder.auth.clone(),
            auth_profile_id: folder.auth_profile_id.clone(),
            proxy_profile_id: folder.proxy_profile_id.clone(),
            sftp: folder.sftp.clone(),
            tunnel: folder.tunnel.clone(),
            login_script: folder.login_script.clone(),
            ssh_connection: folder.ssh_connection.clone(),
            telnet_connection: folder.telnet_connection.clone(),
            serial_connection: folder.serial_connection.clone(),
            ssh_authentication: folder.ssh_authentication.clone(),
            notes: folder.notes.clone(),
        };
        atomic_write_toml(&folder_path.join(FOLDER_META_FILE_NAME), &meta)
    }

    fn load_folder_children(
        &self,
        dir: &Path,
        warnings: &mut Vec<String>,
    ) -> Result<Vec<FolderProfile>, SessionTreeError> {
        let mut folders = Vec::new();
        let mut entries: Vec<_> = fs::read_dir(dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                match self.load_folder(&path, warnings) {
                    Ok(folder) => folders.push(folder),
                    Err(error) => warnings.push(error.to_string()),
                }
            }
        }
        Ok(folders)
    }

    fn load_folder(
        &self,
        path: &Path,
        warnings: &mut Vec<String>,
    ) -> Result<FolderProfile, SessionTreeError> {
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .ok_or_else(|| {
                SessionTreeError::Ambiguous(format!(
                    "folder path {} has a non-utf8 name",
                    path.display()
                ))
            })?
            .to_owned();
        let name = validate_entry_name(&name)?;
        let meta_path = path.join(FOLDER_META_FILE_NAME);
        let meta = if meta_path.exists() {
            match load_toml::<FolderMetaFile>(&meta_path) {
                Ok(meta) => meta,
                Err(message) => {
                    warnings.push(message);
                    FolderMetaFile {
                        id: synthesize_folder_id(&name),
                        terminal: None,
                        logging: None,
                        appearance: None,
                        explicit_sections: FolderExplicitSections::default(),
                        auth: None,
                        auth_profile_id: None,
                        proxy_profile_id: None,
                        sftp: None,
                        tunnel: None,
                        login_script: None,
                        ssh_connection: None,
                        telnet_connection: None,
                        serial_connection: None,
                        ssh_authentication: None,
                        notes: None,
                    }
                }
            }
        } else {
            FolderMetaFile {
                id: synthesize_folder_id(&name),
                terminal: None,
                logging: None,
                appearance: None,
                explicit_sections: FolderExplicitSections::default(),
                auth: None,
                auth_profile_id: None,
                proxy_profile_id: None,
                sftp: None,
                tunnel: None,
                login_script: None,
                ssh_connection: None,
                telnet_connection: None,
                serial_connection: None,
                ssh_authentication: None,
                notes: None,
            }
        };

        let mut sessions = Vec::new();
        let mut child_folders = Vec::new();
        let mut entries: Vec<_> = fs::read_dir(path)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let child = entry.path();
            if child.is_dir() {
                match self.load_folder(&child, warnings) {
                    Ok(folder) => child_folders.push(folder),
                    Err(error) => warnings.push(error.to_string()),
                }
                continue;
            }
            let Some(file_name) = child.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if file_name == FOLDER_META_FILE_NAME {
                continue;
            }
            if child.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                continue;
            }
            let stem = child
                .file_stem()
                .and_then(|value| value.to_str())
                .unwrap_or_default();
            match load_toml::<SessionProfile>(&child) {
                Ok(mut session) => {
                    if let Ok(validated) = validate_entry_name(stem) {
                        session.name = validated;
                    } else {
                        session.name = stem.to_owned();
                    }
                    if session.id.trim().is_empty() {
                        session.id = synthesize_session_id(&session.name);
                    }
                    sessions.push(session);
                }
                Err(message) => warnings.push(message),
            }
        }

        Ok(FolderProfile {
            id: if meta.id.trim().is_empty() {
                synthesize_folder_id(&name)
            } else {
                meta.id
            },
            name,
            sessions,
            folders: child_folders,
            terminal: meta.terminal,
            logging: meta.logging,
            appearance: meta.appearance,
            explicit_sections: meta.explicit_sections,
            auth: meta.auth,
            auth_profile_id: meta.auth_profile_id,
            proxy_profile_id: meta.proxy_profile_id,
            sftp: meta.sftp,
            tunnel: meta.tunnel,
            login_script: meta.login_script,
            ssh_connection: meta.ssh_connection,
            telnet_connection: meta.telnet_connection,
            serial_connection: meta.serial_connection,
            ssh_authentication: meta.ssh_authentication,
            notes: meta.notes,
        })
    }
}

fn atomic_write_toml<T: Serialize>(path: &Path, value: &T) -> Result<(), SessionTreeError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("toml.tmp");
    let body = toml::to_string_pretty(value)?;
    fs::write(&tmp, body)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn load_toml<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<T, String> {
    let input = fs::read_to_string(path)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    toml::from_str(&input).map_err(|error| format!("failed to parse {}: {error}", path.display()))
}

fn synthesize_folder_id(_name: &str) -> String {
    crate::ids::generate_opaque_id("folder")
}

fn synthesize_session_id(_name: &str) -> String {
    crate::ids::generate_opaque_id("saved-session")
}

fn folder_name_segments(folders: &[FolderProfile], folder_id: &str) -> Option<Vec<String>> {
    fn walk(folder: &FolderProfile, id: &str, chain: &mut Vec<String>) -> bool {
        chain.push(folder.name.clone());
        if folder.id == id {
            return true;
        }
        for child in &folder.folders {
            if walk(child, id, chain) {
                return true;
            }
        }
        chain.pop();
        false
    }

    for folder in folders {
        let mut chain = Vec::new();
        if walk(folder, folder_id, &mut chain) {
            return Some(chain);
        }
    }
    None
}

fn find_folder<'a>(folders: &'a [FolderProfile], id: &str) -> Option<&'a FolderProfile> {
    folders.iter().find_map(|folder| folder.find_folder(id))
}

fn find_folder_mut<'a>(
    folders: &'a mut [FolderProfile],
    id: &str,
) -> Option<&'a mut FolderProfile> {
    for folder in folders.iter_mut() {
        if let Some(found) = folder.find_folder_mut(id) {
            return Some(found);
        }
    }
    None
}

fn find_session<'a>(folders: &'a [FolderProfile], id: &str) -> Option<&'a SessionProfile> {
    folders.iter().find_map(|folder| folder.find_session(id))
}

fn find_session_mut<'a>(
    folders: &'a mut [FolderProfile],
    id: &str,
) -> Option<&'a mut SessionProfile> {
    for folder in folders.iter_mut() {
        if let Some(found) = folder.find_session_mut(id) {
            return Some(found);
        }
    }
    None
}

fn find_session_with_parent<'a>(
    folders: &'a [FolderProfile],
    session_id: &str,
) -> Option<(&'a str, &'a SessionProfile)> {
    fn walk<'a>(
        folder: &'a FolderProfile,
        session_id: &str,
    ) -> Option<(&'a str, &'a SessionProfile)> {
        if let Some(session) = folder.sessions.iter().find(|s| s.id == session_id) {
            return Some((folder.id.as_str(), session));
        }
        folder
            .folders
            .iter()
            .find_map(|child| walk(child, session_id))
    }
    folders.iter().find_map(|folder| walk(folder, session_id))
}

fn remove_session(folders: &mut [FolderProfile], id: &str) -> Option<SessionProfile> {
    for folder in folders.iter_mut() {
        if let Some(removed) = folder.remove_session(id) {
            return Some(removed);
        }
    }
    None
}

fn remove_folder(folders: &mut Vec<FolderProfile>, id: &str) -> Option<FolderProfile> {
    if let Some(index) = folders.iter().position(|folder| folder.id == id) {
        return Some(folders.remove(index));
    }
    for folder in folders.iter_mut() {
        if let Some(removed) = remove_folder(&mut folder.folders, id) {
            return Some(removed);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{
        AuthMethod, Encoding, LoginStep, LoginStepAction, SerialFlowControl, SerialNewline,
        SerialParity, SerialProfile, SerialStopBits, SessionType, TelnetLocalEcho, TelnetProfile,
        TunnelForward, TunnelForwardKind,
    };
    use tempfile::TempDir;

    fn sample_tree() -> Vec<FolderProfile> {
        let mut root = FolderProfile::new("folder-prod", "Prod");
        root.sessions
            .push(SessionProfile::new("saved-web", "web", "web.example.test"));
        let mut nested = FolderProfile::new("folder-nested", "Nested");
        nested
            .sessions
            .push(SessionProfile::new("saved-api", "api", "api.example.test"));
        root.folders.push(nested);
        vec![root]
    }

    #[test]
    fn write_and_load_round_trip() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());
        store.write_tree(&sample_tree()).expect("write");
        assert!(temp.path().join("sessions/Prod/.folder.toml").exists());
        assert!(temp.path().join("sessions/Prod/web.toml").exists());
        assert!(temp.path().join("sessions/Prod/Nested/api.toml").exists());

        let (loaded, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Prod");
        assert_eq!(loaded[0].sessions[0].name, "web");
        assert_eq!(loaded[0].folders[0].sessions[0].host, "api.example.test");
    }

    #[test]
    fn folder_meta_round_trips_session_icon_and_inheritance_overrides() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());

        let mut folder = FolderProfile::new("folder-dev", "Dev");
        folder.auth_profile_id = Some("auth-1".to_owned());
        folder.proxy_profile_id = Some("proxy-1".to_owned());
        folder.sftp = Some(SftpProfile {
            show_hidden: false,
            ..SftpProfile::default()
        });
        folder.tunnel = Some(TunnelProfile {
            forwards: vec![TunnelForward {
                name: Some("db".to_owned()),
                enabled: true,
                kind: TunnelForwardKind::Local,
                bind_host: "127.0.0.1".to_owned(),
                bind_port: 8080,
                target_host: "db.test".to_owned(),
                target_port: 5432,
                socks5_username: None,
                socks5_password: None,
            }],
        });
        folder.login_script = Some(LoginScriptProfile {
            steps: vec![LoginStep {
                name: "login".to_owned(),
                action: LoginStepAction::Keys {
                    keys: "whoami\n".to_owned(),
                    tokens: false,
                },
            }],
        });
        folder.ssh_connection = Some(SshConnectionProfile {
            host: "ssh.dev.test".to_owned(),
            port: 2222,
            encoding: Encoding::Utf8,
        });
        folder.telnet_connection = Some(TelnetConnectionProfile {
            host: "telnet.dev.test".to_owned(),
            port: 2323,
            encoding: Encoding::Utf8,
            local_echo: TelnetLocalEcho::Disabled,
        });
        folder.serial_connection = Some(SerialConnectionProfile {
            serial: SerialProfile {
                port: "COM9".to_owned(),
                baud_rate: 57600,
                ..SerialProfile::default()
            },
            encoding: Encoding::Utf8,
        });
        folder.ssh_authentication = Some(SshAuthenticationProfile {
            username: Some("dev-user".to_owned()),
            auth: None,
            auth_profile_id: None,
            algorithms: None,
        });
        let mut session = SessionProfile::new("saved-dev", "Dev box", "dev.test");
        session.icon = Some("server".to_owned());
        folder.sessions.push(session);

        store.write_tree(&[folder]).expect("write");
        let (loaded, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        let folder = &loaded[0];
        assert_eq!(folder.auth_profile_id.as_deref(), Some("auth-1"));
        assert_eq!(folder.proxy_profile_id.as_deref(), Some("proxy-1"));
        assert!(!folder.sftp.as_ref().expect("sftp").show_hidden);
        assert_eq!(folder.tunnel.as_ref().expect("tunnel").forwards.len(), 1);
        assert_eq!(
            folder.login_script.as_ref().expect("script").steps[0].name,
            "login"
        );
        assert_eq!(folder.sessions[0].icon.as_deref(), Some("server"));
        assert_eq!(
            folder.ssh_connection.as_ref().expect("ssh connection").port,
            2222
        );
        assert_eq!(
            folder
                .telnet_connection
                .as_ref()
                .expect("telnet connection")
                .local_echo,
            TelnetLocalEcho::Disabled
        );
        assert_eq!(
            folder
                .serial_connection
                .as_ref()
                .expect("serial connection")
                .serial
                .baud_rate,
            57600
        );
        assert_eq!(
            folder
                .ssh_authentication
                .as_ref()
                .expect("ssh authentication")
                .username
                .as_deref(),
            Some("dev-user")
        );
    }

    #[test]
    fn folder_and_session_inline_auth_round_trips() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());

        let mut folder = FolderProfile::new("folder-auth", "AuthFolder");
        folder.auth = Some(AuthProfile {
            id: "auth-folder".to_owned(),
            name: "Folder Password".to_owned(),
            method: AuthMethod::Password {
                secret_key: "local://yshell/auth/folder/password".to_owned(),
            },
        });
        let mut session = SessionProfile::new("saved-auth", "api", "api.example.test");
        session.auth = Some(AuthProfile {
            id: "auth-session".to_owned(),
            name: "Session Key".to_owned(),
            method: AuthMethod::PrivateKey {
                key_id: Some("key-1".to_owned()),
                path: String::new(),
                passphrase_secret_key: None,
            },
        });
        folder.sessions.push(session);

        store.write_tree(&[folder]).expect("write");
        let (loaded, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            loaded[0].auth.as_ref().expect("folder auth").name,
            "Folder Password"
        );
        assert_eq!(
            loaded[0].sessions[0]
                .auth
                .as_ref()
                .expect("session auth")
                .method
                .private_key_id(),
            Some("key-1")
        );
    }

    #[test]
    fn rejects_sibling_name_collision() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());
        let mut folders = sample_tree();
        let err = store
            .add_session(
                &mut folders,
                "folder-prod",
                SessionProfile::new("saved-other", "WEB", "other.test"),
            )
            .expect_err("collision");
        assert!(matches!(
            err,
            SessionTreeError::Name(NameError::Collision { .. })
        ));
    }

    #[test]
    fn rename_session_replaces_file() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());
        let mut folders = sample_tree();
        store.write_tree(&folders).expect("write");
        let mut updated = folders[0].sessions[0].clone();
        updated.name = "portal".to_owned();
        store.update_session(&mut folders, updated).expect("rename");
        assert!(!temp.path().join("sessions/Prod/web.toml").exists());
        assert!(temp.path().join("sessions/Prod/portal.toml").exists());
    }

    #[test]
    fn legacy_ssh_session_file_loads_with_new_field_defaults() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());
        let folder_dir = temp.path().join("sessions/Prod");
        fs::create_dir_all(&folder_dir).expect("mkdir");
        fs::write(folder_dir.join(".folder.toml"), "id = \"folder-prod\"\n").expect("meta");
        fs::write(
            folder_dir.join("Web.toml"),
            r#"
id = "legacy-web"
name = "Web"
host = "web.example.test"
port = 2222
username = "deploy"
tags = ["prod"]
"#,
        )
        .expect("legacy session");

        let (folders, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        let session = &folders[0].sessions[0];
        assert_eq!(
            session.name, "Web",
            "the file stem remains the display name"
        );
        assert_eq!(session.session_type, SessionType::Ssh);
        assert_eq!(session.encoding, Encoding::default());
        assert!(session.telnet.is_none());
        assert!(session.serial.is_none());
        assert!(session.algorithms.is_none());
        assert_eq!(session.host, "web.example.test");
        assert_eq!(session.port, 2222);
        assert_eq!(session.username.as_deref(), Some("deploy"));
        assert_eq!(session.tags, ["prod"]);

        // Rewriting the legacy file adds the explicit type/encoding and loads
        // back to the same SSH session.
        store.write_tree(&folders).expect("rewrite");
        let rewritten = fs::read_to_string(folder_dir.join("Web.toml")).expect("rewritten file");
        assert!(rewritten.contains("type = \"ssh\""), "{rewritten}");
        assert!(rewritten.contains("encoding = "), "{rewritten}");
        let (reloaded, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(reloaded, folders);
    }

    #[test]
    fn telnet_and_serial_sessions_round_trip_through_session_tree() {
        let temp = TempDir::new().expect("tempdir");
        let store = SessionTreeStore::new(temp.path());
        let mut folder = FolderProfile::new("folder-proto", "Protocols");
        let mut telnet =
            SessionProfile::new_telnet("telnet-1", "Router", "router.example.test", 2323);
        telnet.telnet = Some(TelnetProfile {
            local_echo: TelnetLocalEcho::Disabled,
        });
        let serial = SessionProfile::new_serial(
            "serial-1",
            "Console",
            SerialProfile {
                port: "COM7".to_owned(),
                baud_rate: 115_200,
                data_bits: 8,
                parity: SerialParity::Even,
                stop_bits: SerialStopBits::Two,
                flow_control: SerialFlowControl::Hardware,
                local_echo: true,
                newline: SerialNewline::CrLf,
                dtr: false,
                rts: false,
                hex_display: true,
                hex_send_newline: SerialNewline::Lf,
            },
        );
        let local = SessionProfile::new_local("local-1", "Local Shell");
        folder.sessions.push(telnet.clone());
        folder.sessions.push(serial.clone());
        folder.sessions.push(local.clone());
        store.write_tree(&[folder]).expect("write");

        let (loaded, warnings) = store.load();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(loaded.len(), 1);
        let loaded_telnet = loaded[0]
            .sessions
            .iter()
            .find(|session| session.id == "telnet-1")
            .expect("telnet session");
        assert_eq!(loaded_telnet, &telnet);
        assert_eq!(loaded_telnet.session_type, SessionType::Telnet);
        assert_eq!(
            loaded_telnet
                .telnet
                .as_ref()
                .expect("telnet profile")
                .local_echo,
            TelnetLocalEcho::Disabled
        );

        let loaded_serial = loaded[0]
            .sessions
            .iter()
            .find(|session| session.id == "serial-1")
            .expect("serial session");
        assert_eq!(loaded_serial, &serial);
        assert_eq!(loaded_serial.session_type, SessionType::Serial);
        assert_eq!(loaded_serial.host, "COM7");
        assert_eq!(loaded_serial.port, 0);
        assert_eq!(loaded_serial.effective_serial().port, "COM7");
        let loaded_local = loaded[0]
            .sessions
            .iter()
            .find(|session| session.id == "local-1")
            .expect("local session");
        assert_eq!(loaded_local, &local);
        assert_eq!(loaded_local.session_type, SessionType::Local);
        assert_eq!(
            loaded_serial
                .serial
                .as_ref()
                .expect("serial profile")
                .newline,
            SerialNewline::CrLf
        );
    }
}
