//! Real SFTP backend implemented with an embedded ssh2 SFTP session.

use std::{
    cell::RefCell,
    collections::BTreeSet,
    fs,
    io::{Read, Seek, SeekFrom, Write},
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::mpsc::RecvTimeoutError,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use ssh2::{
    FileStat, KeyboardInteractivePrompt, OpenFlags, OpenType, Prompt, RenameFlags, Session, Sftp,
};
use yshell_ssh::{
    apply_algorithm_preferences, AuthMethod, ProxyConfig, SshConnectionConfig, SshTransport,
};

use crate::{
    client::SftpBackend,
    error::{SftpError, SftpErrorKind, SftpResult},
    fs_entry::{DirectoryListing, FsEntry, FsEntryKind},
    transfer_gate::{self, GateStatus},
};

const FILE_TYPE_MASK: u32 = 0o170000;
const FILE_TYPE_DIRECTORY: u32 = 0o040000;
const FILE_TYPE_FILE: u32 = 0o100000;
const FILE_TYPE_SYMLINK: u32 = 0o120000;
const FILE_PERMISSIONS_MASK: u32 = 0o7777;

/// Copy granularity between cooperative pause/cancel checks. Deliberately
/// smaller than the old 64 KiB chunk so a pause or cancel takes effect within
/// a few milliseconds even on a throttled link.
const COPY_CHUNK_BYTES: usize = 16 * 1024;

/// One authenticated SSH + SFTP channel kept alive across operations.
///
/// Previously every `list_dir` / `mkdir` / file transfer opened a fresh TCP
/// connection, completed a full SSH handshake, and authenticated again — that
/// made the right-hand SFTP panel feel far slower than Xshell. The session is
/// reused until a transport-level failure forces a reconnect.
struct LiveSftp {
    /// Kept so the ssh2 session outlives the SFTP channel handle.
    _session: Session,
    sftp: Sftp,
}

enum SftpConnectionSource {
    /// Standalone SFTP connection built from a saved config (legacy / tests).
    Config(Box<SshConnectionConfig>),
    /// Reuse an already authenticated app-owned SSH transport (SFTP tabs).
    Shared(SshTransport),
}

pub struct RealSftpBackend {
    source: SftpConnectionSource,
    live: RefCell<Option<LiveSftp>>,
    /// Directories this backend has successfully listed. On a reconnect the
    /// backend best-effort sweeps crash orphans (`.yshell-part-*` /
    /// `.yshell-bak-*` / `.yshell-stage-*`) in those directories.
    known_dirs: RefCell<BTreeSet<String>>,
}

impl std::fmt::Debug for RealSftpBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RealSftpBackend")
            .field(
                "source",
                &match &self.source {
                    SftpConnectionSource::Config(_) => "config",
                    SftpConnectionSource::Shared(_) => "shared",
                },
            )
            .field("connected", &self.live.borrow().is_some())
            .finish()
    }
}

impl RealSftpBackend {
    pub fn new(config: SshConnectionConfig) -> Self {
        Self {
            source: SftpConnectionSource::Config(Box::new(config)),
            live: RefCell::new(None),
            known_dirs: RefCell::new(BTreeSet::new()),
        }
    }

    /// Uses an existing authenticated SSH transport instead of opening a new
    /// TCP/SSH connection. This is what lets a terminal tab switch to SFTP
    /// without reconnecting.
    pub fn with_transport(transport: SshTransport) -> Self {
        Self {
            source: SftpConnectionSource::Shared(transport),
            live: RefCell::new(None),
            known_dirs: RefCell::new(BTreeSet::new()),
        }
    }

    /// Drop the cached session so the next operation reconnects.
    pub fn invalidate(&self) {
        *self.live.borrow_mut() = None;
    }

    /// Best-effort cleanup of crash orphans in `dir`: entries named
    /// `<dest>.yshell-{part,bak,stage}-<key>` whose key is not an active job of
    /// this process and whose mtime is older than
    /// [`transfer_gate::ORPHAN_GRACE`]. Active/parked jobs and freshly written
    /// staging siblings are never removed.
    pub fn sweep_staged_orphans(&self, dir: &str) -> SftpResult<usize> {
        self.with_sftp_client("sweep stale staging files", |sftp| {
            sweep_orphans_with_sftp(sftp, dir)
        })
    }

    fn ensure_connected(&self, operation: &str) -> SftpResult<()> {
        if self.live.borrow().is_some() {
            return Ok(());
        }
        gate_check("SFTP connect")?;
        match &self.source {
            SftpConnectionSource::Shared(transport) => {
                if !transport.is_connected() {
                    return Err(SftpError::new(
                        SftpErrorKind::Backend,
                        "shared SSH transport is not connected",
                    ));
                }
                transport.configure_sftp().map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!("shared SSH transport is unusable: {error}"),
                    )
                })?;
                gate_check("open shared SFTP channel")?;
                let sftp = transport.session().sftp().map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!(
                            "failed to open native SFTP channel on the shared transport for {operation}: {error}"
                        ),
                    )
                })?;
                *self.live.borrow_mut() = Some(LiveSftp {
                    _session: transport.session().clone(),
                    sftp,
                });
                Ok(())
            }
            SftpConnectionSource::Config(config) => {
                // TCP connect + SSH handshake + host-key check + authentication
                // run on a helper thread while the worker waits on the transfer
                // gate. A pause/cancel returns to the pool immediately; the
                // detached helper finishes (bounded by `connect_timeout`) and
                // drops the unused session, closing its socket.
                let session = connect_interruptible(config)?;
                gate_check("open SFTP channel")?;
                let sftp = session.sftp().map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!("failed to open native SFTP channel for {operation}: {error}"),
                    )
                })?;
                *self.live.borrow_mut() = Some(LiveSftp {
                    _session: session,
                    sftp,
                });
                Ok(())
            }
        }
    }

    fn with_sftp_client<T>(
        &self,
        operation: &str,
        mut run: impl FnMut(&Sftp) -> SftpResult<T>,
    ) -> SftpResult<T> {
        let mut attempted_reconnect = false;
        loop {
            self.ensure_connected(operation)?;
            let result = {
                let live = self.live.borrow();
                let sftp = &live
                    .as_ref()
                    .expect("ensure_connected must populate live SFTP")
                    .sftp;
                if attempted_reconnect {
                    // Fresh connection after a transport error: sweep crash
                    // orphans in the directories this backend already listed.
                    // Best effort; active jobs' staging files are protected by
                    // the active-key registry and the age grace.
                    for dir in self.known_dirs.borrow().iter() {
                        let _ = sweep_orphans_with_sftp(sftp, dir);
                    }
                }
                run(sftp)
            };
            // SFTP runs the session in blocking mode; an interactive shell on
            // the same transport needs the non-blocking mode back, otherwise
            // its polling read blocks and the session is reported as dropped.
            self.restore_interactive_mode();
            match result {
                Err(error)
                    if !attempted_reconnect && matches!(error.kind, SftpErrorKind::Backend) =>
                {
                    // 传输层错误 = 连接没了。把共享 transport 标记为关闭，App
                    // 才能把会话标成断开——`session.authenticated()` 在 TCP 断开
                    // 之后仍然是 true，光看它永远发现不了掉线。
                    if let SftpConnectionSource::Shared(transport) = &self.source {
                        transport.mark_closed();
                    }
                    // Stale TCP/SSH session: drop and retry the op once.
                    self.invalidate();
                    attempted_reconnect = true;
                }
                other => return other,
            }
        }
    }

    /// Gives an attached interactive shell its non-blocking session mode back.
    fn restore_interactive_mode(&self) {
        if let SftpConnectionSource::Shared(transport) = &self.source {
            transport.restore_interactive_mode();
        }
    }
}

/// Runs TCP connect + SSH handshake + host-key verification + authentication.
/// With an active transfer gate this happens on a helper thread so a
/// pause/cancel is observed within ~25 ms; the helper is bounded by the
/// configured connect/handshake timeout.
fn connect_interruptible(config: &SshConnectionConfig) -> SftpResult<Session> {
    if !transfer_gate::has_active_gate() {
        return connect_config(config);
    }
    let worker_config = config.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("yshell-sftp-connect".to_owned())
        .spawn(move || {
            let _ = tx.send(connect_config(&worker_config));
        });
    let handle = match spawned {
        Ok(handle) => handle,
        Err(_) => return connect_config(config),
    };
    loop {
        if let Some(error) = control_error("SFTP connect") {
            // The helper owns the socket until its own timeout; dropping the
            // join handle detaches it and the dropped session closes it.
            drop(handle);
            return Err(error);
        }
        match rx.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => {
                let _ = handle.join();
                return result;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                let _ = handle.join();
                return Err(SftpError::new(
                    SftpErrorKind::Backend,
                    "native SFTP connect helper ended without a result",
                ));
            }
        }
    }
}

fn connect_config(config: &SshConnectionConfig) -> SftpResult<Session> {
    config.validate().map_err(map_ssh_error)?;
    let tcp = connect_tcp_stream(config)?;
    connect_session(config, tcp)
}

/// Returns the pause/cancel error for `operation`, or `None` when the active
/// transfer may continue. With no gate (plain library use / unit tests) this
/// is always `None`.
fn control_error(operation: &str) -> Option<SftpError> {
    match transfer_gate::poll() {
        GateStatus::Run => None,
        GateStatus::Paused => Some(SftpError::new(
            SftpErrorKind::TransferPaused,
            format!("{operation} was paused at a safe point"),
        )),
        GateStatus::Cancelled => Some(SftpError::new(
            SftpErrorKind::TransferCancelled,
            format!("{operation} was cancelled at a safe point"),
        )),
    }
}

/// Interruptible checkpoint before a single operation (stat / mkdir / rename /
/// unlink / listing / opening a file / a finalize step). A pause/cancel that
/// arrived earlier wins here; a blocking call that is already in flight
/// finishes and the next checkpoint unwinds.
fn gate_check(operation: &str) -> SftpResult<()> {
    match control_error(operation) {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Removes crash-orphaned staging siblings from one directory using an open
/// SFTP handle. Returns how many top-level entries were removed; per-entry
/// failures are ignored (the next sweep/reconnect retries).
fn sweep_orphans_with_sftp(sftp: &Sftp, dir: &str) -> SftpResult<usize> {
    let entries = sftp
        .readdir(Path::new(dir))
        .map_err(|error| map_sftp_error(dir, error, "list directory for orphan cleanup"))?;
    let now = transfer_gate::unix_now_secs();
    let mut removed = 0usize;
    for (path, stat) in entries {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !transfer_gate::is_stale_staged_name(name, stat.mtime, now, transfer_gate::ORPHAN_GRACE)
        {
            continue;
        }
        let ok = if entry_kind_from_perm(stat.perm) == FsEntryKind::Directory {
            remove_remote_tree_raw(sftp, &path)
        } else {
            sftp.unlink(&path).is_ok()
        };
        if ok {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Raw recursive removal used only for crash-orphan staging entries (never for
/// a destination). Not interruptible: it only touches entries the orphan
/// classifier already proved stale.
fn remove_remote_tree_raw(sftp: &Sftp, path: &Path) -> bool {
    let mut all_ok = true;
    match sftp.readdir(path) {
        Ok(entries) => {
            for (child, stat) in entries {
                if entry_kind_from_perm(stat.perm) == FsEntryKind::Directory {
                    all_ok &= remove_remote_tree_raw(sftp, &child);
                } else if sftp.unlink(&child).is_err() {
                    all_ok = false;
                }
            }
        }
        Err(_) => return false,
    }
    all_ok && sftp.rmdir(path).is_ok()
}

impl SftpBackend for RealSftpBackend {
    fn list_dir(&self, path: &str) -> SftpResult<DirectoryListing> {
        gate_check("list directory")?;
        self.with_sftp_client("list_dir", |sftp| {
            let mut entries = sftp
                .readdir(Path::new(path))
                .map_err(|error| map_sftp_error(path, error, "list directory"))?
                .into_iter()
                .filter_map(|(path_buf, stat)| map_remote_entry(path_buf, stat))
                .collect::<Vec<_>>();
            entries.sort_by(|left, right| left.path.cmp(&right.path));
            Ok(DirectoryListing {
                path: path.to_owned(),
                entries,
            })
        })
        .inspect(|_listing| {
            self.known_dirs.borrow_mut().insert(path.to_owned());
        })
    }

    fn entry_kind(&self, path: &str) -> SftpResult<Option<FsEntryKind>> {
        gate_check("stat")?;
        self.with_sftp_client("entry_kind", |sftp| match sftp.stat(Path::new(path)) {
            Ok(stat) => Ok(Some(entry_kind_from_perm(stat.perm))),
            Err(error) => {
                let mapped = map_sftp_error(path, error, "stat");
                if mapped.kind == SftpErrorKind::NotFound {
                    Ok(None)
                } else {
                    Err(mapped)
                }
            }
        })
    }

    fn chmod(&mut self, path: &str, permissions: u32) -> SftpResult<()> {
        gate_check("chmod")?;
        self.with_sftp_client("chmod", |sftp| {
            let existing = sftp
                .stat(Path::new(path))
                .map_err(|error| map_sftp_error(path, error, "read file metadata before chmod"))?;
            let mode = merge_permissions(existing.perm, permissions);
            let stat = FileStat {
                size: None,
                uid: None,
                gid: None,
                perm: Some(mode),
                atime: None,
                mtime: None,
            };
            sftp.setstat(Path::new(path), stat)
                .map_err(|error| map_sftp_error(path, error, "chmod"))?;
            Ok(())
        })
    }

    fn delete(&mut self, path: &str) -> SftpResult<()> {
        gate_check("delete")?;
        self.with_sftp_client("delete", |sftp| {
            if sftp.unlink(Path::new(path)).is_ok() {
                return Ok(());
            }
            sftp.rmdir(Path::new(path))
                .map_err(|error| map_sftp_error(path, error, "delete"))?;
            Ok(())
        })
    }

    fn remove_dir(&mut self, path: &str) -> SftpResult<()> {
        gate_check("remove directory")?;
        self.with_sftp_client("remove_dir", |sftp| {
            sftp.rmdir(Path::new(path))
                .map_err(|error| map_sftp_error(path, error, "remove directory"))?;
            Ok(())
        })
    }

    fn rename(&mut self, from: &str, to: &str) -> SftpResult<()> {
        gate_check("rename")?;
        self.with_sftp_client("rename", |sftp| {
            sftp.rename(Path::new(from), Path::new(to), Some(RenameFlags::OVERWRITE))
                .map_err(|error| map_sftp_error(from, error, "rename"))?;
            Ok(())
        })
    }

    fn mkdir(&mut self, path: &str) -> SftpResult<()> {
        gate_check("make directory")?;
        self.with_sftp_client("mkdir", |sftp| {
            sftp.mkdir(Path::new(path), 0o755)
                .map_err(|error| map_sftp_error(path, error, "mkdir"))?;
            Ok(())
        })
    }

    fn upload_file(&mut self, local_path: &Path, remote_path: &str) -> SftpResult<()> {
        gate_check("upload")?;
        drop(fs::File::open(local_path).map_err(|error| {
            SftpError::new(
                SftpErrorKind::LocalIo,
                format!(
                    "failed to open local upload source `{}`: {error}",
                    local_path.display()
                ),
            )
        })?);
        // A transfer worker installs a deterministic key on the active gate.
        // With a key the upload is written to a sibling staging part first and
        // moved into place only when the copy completed (see
        // `finalize_remote_file`), so an overwrite never truncates the old
        // target before the new content is fully on the server. Without a gate
        // (plain library use) the direct write path is unchanged.
        let staging_key =
            transfer_gate::transfer_key().map(|key| transfer_gate::sanitize_key(&key));
        self.with_sftp_client("upload_file", |sftp| {
            let mut local = fs::File::open(local_path).map_err(|error| {
                SftpError::new(
                    SftpErrorKind::LocalIo,
                    format!(
                        "failed to open local upload source `{}`: {error}",
                        local_path.display()
                    ),
                )
            })?;
            let source_meta = local.metadata().ok();
            let source_len = source_meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
            let part_path = staging_key
                .as_deref()
                .map(|key| transfer_gate::staged_sibling(remote_path, "part", key));
            let write_path = part_path.as_deref().unwrap_or(remote_path);
            // A resumed run continues from the staging part's saved size; a
            // fresh run (or a missing/oversized part) starts from zero and
            // truncates the part. The destination is never touched here.
            let mut start: u64 = 0;
            if let (Some(part), true) = (part_path.as_deref(), transfer_gate::resume_active()) {
                if let Ok(stat) = sftp.stat(Path::new(part)) {
                    let saved = stat.size.unwrap_or(0);
                    if saved > 0 && saved <= source_len {
                        start = saved;
                    }
                }
            }
            let mut flags = OpenFlags::WRITE | OpenFlags::CREATE;
            if start == 0 {
                flags |= OpenFlags::TRUNCATE;
            }
            let mut remote = sftp
                .open_mode(
                    Path::new(write_path),
                    flags,
                    0o644,
                    OpenType::File,
                )
                .map_err(|error| map_sftp_error(write_path, error, "open upload staging target"))?;
            if start > 0 {
                local.seek(SeekFrom::Start(start)).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::LocalIo,
                        format!(
                            "failed to resume local upload source `{}` at byte {start}: {error}",
                            local_path.display()
                        ),
                    )
                })?;
                remote.seek(SeekFrom::Start(start)).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!("failed to seek upload staging target `{write_path}` to byte {start}: {error}"),
                    )
                })?;
            }
            let mut buf = [0u8; COPY_CHUNK_BYTES];
            let mut done: u64 = start;
            transfer_gate::report_bytes(done);
            loop {
                // Non-blocking control hook: a paused job unwinds so its worker
                // thread returns to the pool (the staging part stays for the
                // resumed run); a cancelled job removes the part, leaving any
                // pre-existing destination untouched.
                match transfer_gate::poll() {
                    GateStatus::Run => {}
                    GateStatus::Paused => {
                        return Err(paused_error("upload", remote_path));
                    }
                    GateStatus::Cancelled => {
                        drop(remote);
                        if let Some(part) = part_path.as_deref() {
                            let _ = sftp.unlink(Path::new(part));
                        }
                        return Err(cancelled_error("upload", remote_path));
                    }
                }
                if start == source_len && done >= source_len {
                    break;
                }
                let read = local.read(&mut buf).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::LocalIo,
                        format!(
                            "failed to read local upload source `{}`: {error}",
                            local_path.display()
                        ),
                    )
                })?;
                if read == 0 {
                    break;
                }
                remote.write_all(&buf[..read]).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!(
                            "failed to upload `{}` to `{remote_path}`: {error}",
                            local_path.display()
                        ),
                    )
                })?;
                done += read as u64;
                transfer_gate::report_bytes(done);
            }
            remote.flush().map_err(|error| {
                SftpError::new(
                    SftpErrorKind::Backend,
                    format!("failed to flush remote upload target `{remote_path}`: {error}"),
                )
            })?;
            drop(remote);
            if let (Some(part), Some(key)) = (part_path.as_deref(), staging_key.as_deref()) {
                finalize_remote_file(sftp, part, remote_path, key, source_meta.as_ref())?;
            } else if let Some(meta) = source_meta.as_ref() {
                // Direct (un-staged) library write: still carry the source
                // mode / mtime over best effort.
                apply_source_metadata_to_remote(sftp, Path::new(remote_path), meta);
            }
            Ok(())
        })
    }

    fn download_file(&self, remote_path: &str, local_path: &Path) -> SftpResult<()> {
        gate_check("download")?;
        if let Some(parent) = local_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|error| {
                SftpError::new(
                    SftpErrorKind::LocalIo,
                    format!(
                        "failed to create local download directory `{}`: {error}",
                        parent.display()
                    ),
                )
            })?;
        }
        // Mirrors upload_file: with a transfer key the download is written to
        // a sibling staging part and only moved onto `local_path` once the
        // whole file arrived. A pause keeps the part for an offset resume; a
        // cancel deletes it, leaving any pre-existing local file untouched.
        let staging_key =
            transfer_gate::transfer_key().map(|key| transfer_gate::sanitize_key(&key));
        self.with_sftp_client("download_file", |sftp| {
            let remote_stat = sftp.stat(Path::new(remote_path)).ok();
            let mut remote = sftp
                .open(Path::new(remote_path))
                .map_err(|error| map_sftp_error(remote_path, error, "open download source"))?;
            let part_path = staging_key
                .as_deref()
                .map(|key| local_staged_sibling(local_path, "part", key));
            let write_path = part_path.as_deref().unwrap_or(local_path);
            let (mut local, start): (fs::File, u64) = if transfer_gate::resume_active() {
                match fs::metadata(write_path).map(|meta| meta.len()) {
                    Ok(saved) if saved > 0 => match fs::OpenOptions::new().write(true).open(write_path)
                    {
                        Ok(mut file) => {
                            file.seek(SeekFrom::Start(saved)).map_err(|error| {
                                SftpError::new(
                                    SftpErrorKind::LocalIo,
                                    format!(
                                        "failed to resume local download target `{}` at byte {saved}: {error}",
                                        write_path.display()
                                    ),
                                )
                            })?;
                            (file, saved)
                        }
                        // Part vanished or unreadable: start over cleanly.
                        Err(_) => (create_local_download_file(write_path)?, 0),
                    },
                    _ => (create_local_download_file(write_path)?, 0),
                }
            } else {
                (create_local_download_file(write_path)?, 0)
            };
            if start > 0 {
                remote.seek(SeekFrom::Start(start)).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!(
                            "failed to seek remote download source `{remote_path}` to byte {start}: {error}"
                        ),
                    )
                })?;
            }
            let mut buf = [0u8; COPY_CHUNK_BYTES];
            let mut done: u64 = start;
            transfer_gate::report_bytes(done);
            loop {
                // See upload_file: pause unwinds (staging part kept for resume),
                // cancel unwinds and drops the part without touching `local_path`.
                match transfer_gate::poll() {
                    GateStatus::Run => {}
                    GateStatus::Paused => {
                        let _ = local.flush();
                        return Err(paused_error("download", remote_path));
                    }
                    GateStatus::Cancelled => {
                        drop(local);
                        drop(remote);
                        if let Some(part) = part_path.as_deref() {
                            let _ = fs::remove_file(part);
                        }
                        return Err(cancelled_error("download", remote_path));
                    }
                }
                let read = remote.read(&mut buf).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::Backend,
                        format!(
                            "failed to download `{remote_path}` to `{}`: {error}",
                            local_path.display()
                        ),
                    )
                })?;
                if read == 0 {
                    break;
                }
                local.write_all(&buf[..read]).map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::LocalIo,
                        format!(
                            "failed to write local download target `{}`: {error}",
                            local_path.display()
                        ),
                    )
                })?;
                done += read as u64;
                transfer_gate::report_bytes(done);
            }
            local.flush().map_err(|error| {
                SftpError::new(
                    SftpErrorKind::LocalIo,
                    format!(
                        "failed to flush local download target `{}`: {error}",
                        local_path.display()
                    ),
                )
            })?;
            drop(local);
            drop(remote);
            if let (Some(part), Some(key)) = (part_path.as_deref(), staging_key.as_deref()) {
                finalize_local_file(part, local_path, key, remote_stat.as_ref())?;
            } else if let Some(stat) = remote_stat.as_ref() {
                apply_remote_metadata_to_local(local_path, stat);
            }
            Ok(())
        })
    }
}

fn paused_error(operation: &str, path: &str) -> SftpError {
    SftpError::new(
        SftpErrorKind::TransferPaused,
        format!("{operation} of `{path}` was paused at a safe point"),
    )
}

fn cancelled_error(operation: &str, path: &str) -> SftpError {
    SftpError::new(
        SftpErrorKind::TransferCancelled,
        format!("{operation} of `{path}` was cancelled"),
    )
}

fn local_staged_sibling(path: &Path, tag: &str, key: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".yshell-{tag}-{key}"));
    PathBuf::from(name)
}

fn create_local_download_file(path: &Path) -> SftpResult<fs::File> {
    fs::File::create(path).map_err(|error| {
        SftpError::new(
            SftpErrorKind::LocalIo,
            format!(
                "failed to open local download target `{}`: {error}",
                path.display()
            ),
        )
    })
}

/// Moves a fully uploaded staging part onto `destination`, keeping the old
/// destination recoverable.
///
/// 1. Interruptible checkpoints run before the destination is touched. A
///    pause/cancel that arrived earlier returns `TransferPaused` /
///    `TransferCancelled` here: the staging part stays and the old destination
///    is untouched, so a resumed run (or a parked cancel) can handle it.
/// 2. A stale backup from an interrupted earlier finalize is dropped, then one
///    last checkpoint runs before the commit starts.
/// 3. Commit section (`begin_commit`): an existing destination is renamed to a
///    sibling backup (a symlink is moved as a link, never followed; a directory
///    is refused so a file transfer can never wipe a tree), then the part is
///    renamed onto the destination. If that fails the backup is renamed back,
///    so the old file is restored. While the commit guard is alive a pause or
///    cancel cannot interrupt the swap; it takes effect after the destination
///    is consistent again.
/// 4. Best effort metadata: an overwritten regular file keeps the previous
///    mode, owner/group and atime/mtime (`setstat` calls are separate so a
///    server that refuses chown still lets mode/times apply); a new file takes
///    the local source's mode and mtime. A symlink replaced as a link is left
///    alone (its target metadata is untouched). The backup is then deleted; a
///    leftover backup is a crash orphan swept on a later listing/reconnect.
///
/// All entries are siblings, so the renames stay on one filesystem and are
/// atomic on POSIX servers.
fn finalize_remote_file(
    sftp: &Sftp,
    part: &str,
    destination: &str,
    key: &str,
    source_meta: Option<&fs::Metadata>,
) -> SftpResult<()> {
    let part_path = Path::new(part);
    let destination_path = Path::new(destination);
    let backup = transfer_gate::staged_sibling(destination, "bak", key);
    let backup_path = Path::new(&backup);
    gate_check("finalize upload")?;
    let existing = match sftp.lstat(destination_path) {
        Ok(stat) => Some(stat),
        Err(error) => {
            let mapped = map_sftp_error(destination, error, "inspect overwrite target");
            if mapped.kind == SftpErrorKind::NotFound {
                None
            } else {
                return Err(mapped);
            }
        }
    };
    if let Some(stat) = &existing {
        if entry_kind_from_perm(stat.perm) == FsEntryKind::Directory {
            let _ = sftp.unlink(part_path);
            return Err(SftpError::new(
                SftpErrorKind::InvalidPath,
                format!("cannot overwrite remote directory `{destination}` with a file"),
            ));
        }
    }
    let _ = sftp.unlink(backup_path);
    // Last interruptible point: a pause/cancel that raced the lstat / backup
    // cleanup wins before the destination is renamed away.
    gate_check("finalize upload")?;
    let _commit = transfer_gate::begin_commit();
    let moved_old = if existing.is_some() {
        sftp.rename(destination_path, backup_path, Some(RenameFlags::OVERWRITE))
            .map_err(|error| {
                map_sftp_error(destination, error, "move overwrite target to backup")
            })?;
        true
    } else {
        false
    };
    if let Err(error) = sftp.rename(part_path, destination_path, Some(RenameFlags::OVERWRITE)) {
        if moved_old {
            let _ = sftp.rename(backup_path, destination_path, Some(RenameFlags::OVERWRITE));
        }
        return Err(map_sftp_error(part, error, "move staged upload into place"));
    }
    match &existing {
        Some(stat) => {
            // Keep the previous regular-file metadata across the overwrite; a
            // symlink was replaced as a link, so its target is untouched.
            if entry_kind_from_perm(stat.perm) != FsEntryKind::Symlink {
                apply_existing_remote_metadata(sftp, destination_path, stat);
            }
        }
        None => {
            if let Some(meta) = source_meta {
                apply_source_metadata_to_remote(sftp, destination_path, meta);
            }
        }
    }
    let _ = sftp.unlink(backup_path);
    drop(_commit);
    Ok(())
}

/// Best-effort re-application of the overwritten destination's metadata:
/// permission bits, owner/group, then atime/mtime. Each attribute is a separate
/// `setstat` so a server that refuses chown (common for non-root users) still
/// applies mode and timestamps.
fn apply_existing_remote_metadata(sftp: &Sftp, path: &Path, stat: &FileStat) {
    if let Some(perm) = stat.perm {
        let _ = sftp.setstat(
            path,
            FileStat {
                size: None,
                uid: None,
                gid: None,
                perm: Some(perm & FILE_PERMISSIONS_MASK),
                atime: None,
                mtime: None,
            },
        );
    }
    if stat.uid.is_some() || stat.gid.is_some() {
        let _ = sftp.setstat(
            path,
            FileStat {
                size: None,
                uid: stat.uid,
                gid: stat.gid,
                perm: None,
                atime: None,
                mtime: None,
            },
        );
    }
    if stat.atime.is_some() || stat.mtime.is_some() {
        let _ = sftp.setstat(
            path,
            FileStat {
                size: None,
                uid: None,
                gid: None,
                perm: None,
                atime: stat.atime,
                mtime: stat.mtime,
            },
        );
    }
}

/// Best-effort source metadata for a newly uploaded remote file: mode and
/// mtime derived from the local source (atime mirrors mtime). Servers that
/// refuse `setstat` simply keep the server defaults; the transfer still
/// succeeds.
fn apply_source_metadata_to_remote(sftp: &Sftp, path: &Path, meta: &fs::Metadata) {
    if let Some(mode) = local_source_mode(meta) {
        let _ = sftp.setstat(
            path,
            FileStat {
                size: None,
                uid: None,
                gid: None,
                perm: Some(mode),
                atime: None,
                mtime: None,
            },
        );
    }
    if let Some(mtime) = unix_seconds(meta.modified().ok()) {
        let _ = sftp.setstat(
            path,
            FileStat {
                size: None,
                uid: None,
                gid: None,
                perm: None,
                atime: Some(mtime),
                mtime: Some(mtime),
            },
        );
    }
}

fn local_source_mode(meta: &fs::Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode() & FILE_PERMISSIONS_MASK)
    }
    #[cfg(not(unix))]
    {
        Some(if meta.permissions().readonly() {
            0o444
        } else {
            0o644
        })
    }
}

fn unix_seconds(time: Option<SystemTime>) -> Option<u64> {
    time.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
}

/// Local mirror of [`finalize_remote_file`] using sibling renames
/// (`MoveFileEx` on the same volume): old destination -> backup, staged part
/// -> destination, rollback on failure, then backup removed. A symlink
/// destination is moved as a link; a directory destination is refused.
fn finalize_local_file(
    part: &Path,
    destination: &Path,
    key: &str,
    remote_stat: Option<&FileStat>,
) -> SftpResult<()> {
    let backup = local_staged_sibling(destination, "bak", key);
    // Interruptible checkpoint before the destination is touched: a pause or
    // cancel that arrived earlier leaves the staging part and the old file.
    gate_check("finalize download")?;
    let existing = match fs::symlink_metadata(destination) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            let _ = fs::remove_file(part);
            return Err(SftpError::new(
                SftpErrorKind::LocalIo,
                format!(
                    "failed to inspect local overwrite target `{}`: {error}",
                    destination.display()
                ),
            ));
        }
    };
    if existing.as_ref().is_some_and(|meta| meta.is_dir()) {
        let _ = fs::remove_file(part);
        return Err(SftpError::new(
            SftpErrorKind::InvalidPath,
            format!(
                "cannot overwrite local directory `{}` with a file",
                destination.display()
            ),
        ));
    }
    let _ = fs::remove_file(&backup);
    // Last interruptible point before the local swap.
    gate_check("finalize download")?;
    let _commit = transfer_gate::begin_commit();
    let moved_old = if existing.is_some() {
        fs::rename(destination, &backup).map_err(|error| {
            let _ = fs::remove_file(part);
            SftpError::new(
                SftpErrorKind::LocalIo,
                format!(
                    "failed to move local overwrite target `{}` to backup: {error}",
                    destination.display()
                ),
            )
        })?;
        true
    } else {
        false
    };
    if let Err(error) = fs::rename(part, destination) {
        if moved_old {
            let _ = fs::rename(&backup, destination);
        }
        return Err(SftpError::new(
            SftpErrorKind::LocalIo,
            format!(
                "failed to move staged download into place at `{}`: {error}",
                destination.display()
            ),
        ));
    }
    match existing {
        Some(metadata) => {
            // Keep the overwritten local file's permissions and timestamps
            // (best effort). Symlinks were replaced as links.
            if !metadata.file_type().is_symlink() {
                let times = fs::FileTimes::new()
                    .set_accessed(metadata.accessed().unwrap_or(SystemTime::now()))
                    .set_modified(metadata.modified().unwrap_or(SystemTime::now()));
                set_local_times(destination, times);
                let _ = fs::set_permissions(destination, metadata.permissions());
            }
        }
        None => {
            if let Some(stat) = remote_stat {
                apply_remote_metadata_to_local(destination, stat);
            }
        }
    }
    let _ = fs::remove_file(&backup);
    drop(_commit);
    Ok(())
}

/// Best-effort local metadata for a newly downloaded file: mtime from the
/// remote entry (atime mirrors it) and the read-only bit when the remote mode
/// has no write bits. Windows has no POSIX mode bits; that mapping is the
/// honest local equivalent.
fn apply_remote_metadata_to_local(path: &Path, stat: &FileStat) {
    if let Some(mtime) = stat.mtime {
        let time = UNIX_EPOCH + Duration::from_secs(mtime);
        let times = fs::FileTimes::new().set_accessed(time).set_modified(time);
        set_local_times(path, times);
    }
    if let Some(perm) = stat.perm {
        if perm & 0o222 == 0 {
            if let Ok(metadata) = fs::metadata(path) {
                let mut permissions = metadata.permissions();
                permissions.set_readonly(true);
                let _ = fs::set_permissions(path, permissions);
            }
        }
    }
}

/// Applies `times` to an existing local file; best effort (errors ignored).
fn set_local_times(path: &Path, times: fs::FileTimes) {
    if let Ok(file) = fs::OpenOptions::new().write(true).open(path) {
        let _ = file.set_times(times);
    }
}

fn connect_tcp_stream(config: &SshConnectionConfig) -> SftpResult<TcpStream> {
    let timeout = config.connect_timeout.max(Duration::from_secs(1));
    if !matches!(config.proxy, ProxyConfig::None) {
        let stream =
            yshell_ssh::connect_via_proxy(&config.proxy, &config.host, config.port, timeout)
                .map_err(map_ssh_error)?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let _ = stream.set_nodelay(true);
        return Ok(stream);
    }
    let address = yshell_ssh::format_host_port(&config.host, config.port);
    let mut candidates = address.to_socket_addrs().map_err(|error| {
        SftpError::new(
            SftpErrorKind::Backend,
            format!("failed to resolve SFTP target `{address}`: {error}"),
        )
    })?;
    let mut last_error = None;
    for candidate in candidates.by_ref() {
        match TcpStream::connect_timeout(&candidate, timeout) {
            Ok(stream) => {
                let _ = stream.set_read_timeout(Some(timeout));
                let _ = stream.set_write_timeout(Some(timeout));
                // Interactive listing / small writes: disable Nagle so each
                // SFTP packet is not delayed waiting to coalesce.
                let _ = stream.set_nodelay(true);
                return Ok(stream);
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(SftpError::new(
        SftpErrorKind::Backend,
        format!(
            "failed to connect to native SFTP target `{address}`: {}",
            last_error
                .map(|error| error.to_string())
                .unwrap_or_else(|| "no socket addresses resolved".to_owned())
        ),
    ))
}

fn connect_session(config: &SshConnectionConfig, tcp: TcpStream) -> SftpResult<Session> {
    let mut session = Session::new().map_err(|error| {
        SftpError::new(
            SftpErrorKind::Backend,
            format!("failed to create native SSH session for SFTP: {error}"),
        )
    })?;
    session.set_timeout(session_timeout_ms(config.connect_timeout));
    session.set_tcp_stream(tcp);
    // 与终端连接用同一份每连接算法允许列表：握手前严格校验并应用到五个类别
    // （KEX / HostKey / Cipher / MAC / Compression）。失败必须在此中止，不能
    // 退回 libssh2 默认算法再握手。
    apply_algorithm_preferences(&session, &config.algorithms).map_err(|error| {
        SftpError::new(
            SftpErrorKind::Backend,
            format!(
                "failed to apply configured SSH algorithm allowlist before SFTP handshake: {}",
                error.message
            ),
        )
    })?;
    session.handshake().map_err(|error| {
        let configured = format!(
            "KEX=[{}]; Host key=[{}]; Cipher=[{}]; MAC=[{}]; Compression=[{}]",
            config.algorithms.kex.join(","),
            config.algorithms.host_key.join(","),
            config.algorithms.cipher.join(","),
            config.algorithms.mac.join(","),
            config.algorithms.compression.join(","),
        );
        // -5 KEX_FAILURE / -8 KEY_EXCHANGE_FAILURE / -33 METHOD_NOT_SUPPORTED.
        // libssh2 does not expose the server's offers on failure, so name only
        // the configured allowlists and never invent the server's list.
        let context = if matches!(
            error.code(),
            ssh2::ErrorCode::Session(-5 | -8 | -33)
        ) {
            format!(
                "SSH algorithm negotiation failed with the configured allowlist ({configured}); no fallback algorithms were attempted"
            )
        } else {
            format!("configured SSH algorithm allowlist: {configured}")
        };
        SftpError::new(
            SftpErrorKind::Backend,
            format!("native SSH handshake failed for SFTP: {error}. {context}"),
        )
    })?;
    verify_host_key(&session, config)?;
    authenticate_session(&session, config)?;
    Ok(session)
}

fn verify_host_key(session: &Session, config: &SshConnectionConfig) -> SftpResult<()> {
    let Some((key, key_type)) = session.host_key() else {
        return Err(SftpError::new(
            SftpErrorKind::Backend,
            "native SFTP session did not expose a server host key",
        ));
    };
    let presented = yshell_ssh::HostKeyFingerprint {
        algorithm: host_key_algorithm_label(key_type).to_owned(),
        fingerprint: yshell_ssh::openssh_sha256_fingerprint(key),
    };
    // 唯一静默信任的分支：显式测试策略。
    if matches!(
        config.host_key_policy,
        yshell_ssh::HostKeyPolicy::AcceptAnyForTesting
    ) {
        return Ok(());
    }
    match config
        .known_hosts
        .get(&config.host, config.port, &presented.algorithm)
    {
        Some(expected) if expected.matches(&presented) => Ok(()),
        Some(expected) => Err(SftpError::new(
            SftpErrorKind::PermissionDenied,
            format!(
                "native SFTP host key mismatch for {}:{}: expected {} {}, got {} {}",
                config.host,
                config.port,
                expected.algorithm,
                expected.fingerprint,
                presented.algorithm,
                presented.fingerprint
            ),
        )),
        // 产品决定（2026-09-27）：与 yshell-ssh 一致，TrustOnFirstUse 首次也不静默信任；
        // 信任弹窗只由终端连接路径负责，SFTP 只复用其结果（Trust Once 的内存 pin 会
        // 通过 effective ssh config 合并进来）。
        None => Err(SftpError::new(
            SftpErrorKind::PermissionDenied,
            format!(
                "native SFTP host-key verification failed: no known host key for {}:{}",
                config.host, config.port
            ),
        )),
    }
}

fn authenticate_session(session: &Session, config: &SshConnectionConfig) -> SftpResult<()> {
    match &config.auth {
        AuthMethod::Password { username, password } => {
            session
                .userauth_password(username, password)
                .map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::PermissionDenied,
                        format!("native SFTP password authentication failed: {error}"),
                    )
                })?;
        }
        AuthMethod::PrivateKey {
            username,
            key_path,
            passphrase,
        } => {
            session
                .userauth_pubkey_file(username, None, Path::new(key_path), passphrase.as_deref())
                .map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::PermissionDenied,
                        format!("native SFTP private-key authentication failed: {error}"),
                    )
                })?;
        }
        AuthMethod::Agent { username } => {
            session.userauth_agent(username).map_err(|error| {
                SftpError::new(
                    SftpErrorKind::PermissionDenied,
                    format!("native SFTP ssh-agent authentication failed: {error}"),
                )
            })?;
        }
        AuthMethod::KeyboardInteractive { username, secret } => {
            let mut prompter = SftpKeyboardInteractivePrompt::new(secret.clone());
            session
                .userauth_keyboard_interactive(username, &mut prompter)
                .map_err(|error| {
                    SftpError::new(
                        SftpErrorKind::PermissionDenied,
                        format!(
                            "native SFTP keyboard-interactive authentication failed: {error}; prompts={}",
                            prompter.describe_prompts()
                        ),
                    )
                })?;
        }
    }
    if !session.authenticated() {
        return Err(SftpError::new(
            SftpErrorKind::PermissionDenied,
            "native SFTP session is still unauthenticated after auth attempt",
        ));
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct SftpKeyboardInteractivePrompt {
    secret: String,
    prompt_log: Vec<String>,
}

impl SftpKeyboardInteractivePrompt {
    fn new(secret: String) -> Self {
        Self {
            secret,
            prompt_log: Vec::new(),
        }
    }

    fn describe_prompts(&self) -> String {
        if self.prompt_log.is_empty() {
            "none".to_owned()
        } else {
            self.prompt_log.join(" | ")
        }
    }
}

impl KeyboardInteractivePrompt for SftpKeyboardInteractivePrompt {
    fn prompt<'a>(
        &mut self,
        username: &str,
        instructions: &str,
        prompts: &[Prompt<'a>],
    ) -> Vec<String> {
        self.prompt_log.clear();
        if !instructions.trim().is_empty() {
            self.prompt_log
                .push(format!("instructions={}", instructions.trim()));
        }
        self.prompt_log.extend(prompts.iter().map(|prompt| {
            format!(
                "user={username} prompt=`{}` echo={}",
                prompt.text.trim(),
                prompt.echo
            )
        }));
        prompts
            .iter()
            .enumerate()
            .map(|(index, prompt)| {
                if index == 0 || (!prompt.echo && looks_like_secret_prompt(&prompt.text)) {
                    self.secret.clone()
                } else {
                    String::new()
                }
            })
            .collect()
    }
}

fn looks_like_secret_prompt(text: &str) -> bool {
    let normalized = text.trim().to_ascii_lowercase();
    normalized.contains("password")
        || normalized.contains("passcode")
        || normalized.contains("otp")
        || normalized.contains("token")
        || normalized.contains("verification code")
}

fn merge_permissions(existing_mode: Option<u32>, permissions: u32) -> u32 {
    let file_type = existing_mode.unwrap_or(FILE_TYPE_FILE) & FILE_TYPE_MASK;
    let file_type = if file_type == 0 {
        FILE_TYPE_FILE
    } else {
        file_type
    };
    file_type | (permissions & FILE_PERMISSIONS_MASK)
}

fn map_remote_entry(path: PathBuf, stat: FileStat) -> Option<FsEntry> {
    let path = normalize_remote_path(&path);
    let name = path
        .rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or("/")
        .to_owned();
    if matches!(name.as_str(), "." | "..") {
        return None;
    }
    Some(FsEntry {
        kind: entry_kind_from_perm(stat.perm),
        size_bytes: stat.size.unwrap_or(0),
        permissions: stat.perm.unwrap_or(0) & FILE_PERMISSIONS_MASK,
        modified: stat
            .mtime
            .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds)),
        path,
        name,
    })
}

fn normalize_remote_path(path: &Path) -> String {
    let display = path.to_string_lossy().replace('\\', "/");
    if display.is_empty() {
        "/".to_owned()
    } else {
        display
    }
}

fn entry_kind_from_perm(perm: Option<u32>) -> FsEntryKind {
    match perm.unwrap_or(FILE_TYPE_FILE) & FILE_TYPE_MASK {
        FILE_TYPE_DIRECTORY => FsEntryKind::Directory,
        FILE_TYPE_FILE => FsEntryKind::File,
        FILE_TYPE_SYMLINK => FsEntryKind::Symlink,
        _ => FsEntryKind::Other,
    }
}

fn map_sftp_error(path: &str, error: ssh2::Error, action: &str) -> SftpError {
    use ssh2::ErrorCode;

    let kind = match error.code() {
        ErrorCode::SFTP(code) => match code {
            2 => SftpErrorKind::NotFound,
            3 => SftpErrorKind::PermissionDenied,
            4 => SftpErrorKind::Backend,
            6 => SftpErrorKind::Backend,
            11 => SftpErrorKind::AlreadyExists,
            _ => SftpErrorKind::Backend,
        },
        ErrorCode::Session(code) => match code {
            -31 => SftpErrorKind::PermissionDenied,
            _ => SftpErrorKind::Backend,
        },
    };
    SftpError::new(
        kind,
        format!("native SFTP {action} failed against `{path}`: {error}"),
    )
}

fn map_ssh_error(error: yshell_ssh::SshError) -> SftpError {
    SftpError::new(
        SftpErrorKind::Backend,
        format!("invalid SSH config for SFTP backend: {error}"),
    )
}

fn session_timeout_ms(timeout: Duration) -> u32 {
    let millis = timeout.as_millis().max(1);
    millis.min(u32::MAX as u128) as u32
}

fn host_key_algorithm_label(key_type: ssh2::HostKeyType) -> &'static str {
    match key_type {
        ssh2::HostKeyType::Unknown => "unknown",
        ssh2::HostKeyType::Rsa => "ssh-rsa",
        ssh2::HostKeyType::Dss => "ssh-dss",
        ssh2::HostKeyType::Ecdsa256 => "ecdsa-sha2-nistp256",
        ssh2::HostKeyType::Ecdsa384 => "ecdsa-sha2-nistp384",
        ssh2::HostKeyType::Ecdsa521 => "ecdsa-sha2-nistp521",
        ssh2::HostKeyType::Ed25519 => "ssh-ed25519",
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    use tempfile::tempdir;
    use yshell_ssh::{AuthMethod, HostKeyPolicy, SshConnectionConfig};

    use super::{entry_kind_from_perm, merge_permissions, RealSftpBackend, FILE_TYPE_DIRECTORY};
    use crate::{SftpBackend, SftpClient};

    #[test]
    fn permissions_merge_keeps_existing_file_type_bits() {
        let mode = merge_permissions(Some(FILE_TYPE_DIRECTORY | 0o700), 0o755);
        assert_eq!(mode & super::FILE_TYPE_MASK, FILE_TYPE_DIRECTORY);
        assert_eq!(mode & super::FILE_PERMISSIONS_MASK, 0o755);
    }

    #[test]
    fn permission_bits_map_to_directory_entries() {
        assert_eq!(
            entry_kind_from_perm(Some(FILE_TYPE_DIRECTORY | 0o755)),
            crate::FsEntryKind::Directory
        );
    }

    #[test]
    fn live_native_sftp_round_trip_when_env_target_is_set() {
        let Some(target) = std::env::var("YSHELL_LIVE_SFTP_TARGET").ok() else {
            return;
        };
        let (username, host, port) = parse_live_target(&target);
        let mut config = SshConnectionConfig::new(host, port, AuthMethod::Agent { username });
        config.host_key_policy = HostKeyPolicy::AcceptAnyForTesting;
        let mut client = SftpClient::with_real_backend(config);
        let temp = tempdir().expect("tempdir");
        let local_upload_path = temp.path().join("upload.txt");
        let local_download_path = temp.path().join("download.txt");
        fs::write(&local_upload_path, b"yshell live sftp").expect("write upload");

        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_millis();
        let remote_root = format!("/tmp/yshell-live-sftp-{unique}");
        let remote_dir = format!("{remote_root}/demo");
        let remote_uploaded = format!("{remote_dir}/upload.txt");
        let remote_renamed = format!("{remote_dir}/renamed.txt");

        client.mkdir(&remote_root).expect("mkdir root");
        client.mkdir(&remote_dir).expect("mkdir dir");
        client
            .upload_file(&local_upload_path, &remote_uploaded)
            .expect("upload");
        let listing = client.list_dir(&remote_dir).expect("list dir");
        assert!(listing
            .entries
            .iter()
            .any(|entry| entry.name == "upload.txt"));
        client.chmod(&remote_uploaded, 0o600).expect("chmod");
        client
            .rename(&remote_uploaded, &remote_renamed)
            .expect("rename");
        client
            .download_file(&remote_renamed, &local_download_path)
            .expect("download");
        assert_eq!(
            fs::read(&local_download_path).expect("read download"),
            b"yshell live sftp"
        );

        // Tree transfer round trip (covers the shared tree engine on the real
        // backend, including `remove_dir`).
        let tree_source = temp.path().join("tree-src");
        fs::create_dir_all(tree_source.join("nested")).expect("create tree source");
        fs::write(tree_source.join("a.txt"), b"tree-a").expect("write tree a");
        fs::write(tree_source.join("nested/b.txt"), b"tree-b").expect("write tree b");
        let remote_tree_root = format!("{remote_root}/tree");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut progress = |_event: crate::TransferProgress| {};
        let upload_report = client
            .upload_tree(
                &tree_source,
                &remote_tree_root,
                crate::TreeTransferOptions::default(),
                &mut progress,
                &cancel,
            )
            .expect("upload tree");
        assert!(upload_report.failed.is_empty(), "{upload_report:?}");
        assert_eq!(upload_report.completed, 4);

        let tree_target = temp.path().join("tree-out");
        let download_report = client
            .download_tree(
                &remote_tree_root,
                &tree_target,
                crate::TreeTransferOptions::default(),
                &mut progress,
                &cancel,
            )
            .expect("download tree");
        assert!(download_report.failed.is_empty(), "{download_report:?}");
        assert_eq!(
            fs::read(tree_target.join("nested/b.txt")).expect("read tree b"),
            b"tree-b"
        );

        let results = client.delete_many(&[
            format!("{remote_tree_root}/a.txt"),
            format!("{remote_tree_root}/nested/b.txt"),
        ]);
        assert!(
            results.iter().all(crate::BatchOpResult::is_ok),
            "{results:?}"
        );
        client
            .remove_dir(&format!("{remote_tree_root}/nested"))
            .expect("remove nested");
        client
            .remove_dir(&remote_tree_root)
            .expect("remove tree root");

        client.delete(&remote_renamed).expect("delete file");
        client.remove_dir(&remote_dir).expect("delete dir");
        client.remove_dir(&remote_root).expect("delete root");
    }

    fn parse_live_target(target: &str) -> (String, String, u16) {
        let (username, host_port) = target
            .split_once('@')
            .unwrap_or_else(|| panic!("YSHELL_LIVE_SFTP_TARGET must be user@host:port"));
        let (host, port) = host_port
            .rsplit_once(':')
            .unwrap_or_else(|| panic!("YSHELL_LIVE_SFTP_TARGET must include :port"));
        let port = port.parse::<u16>().expect("live sftp port");
        (username.to_owned(), host.to_owned(), port)
    }

    #[test]
    fn real_backend_connects_through_configured_proxy() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind socks5 stub");
        let proxy_address = listener.local_addr().expect("proxy addr").to_string();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut hdr = [0u8; 2];
            socket.read_exact(&mut hdr).expect("greeting hdr");
            let mut methods = vec![0u8; usize::from(hdr[1])];
            socket.read_exact(&mut methods).expect("methods");
            socket.write_all(&[0x05, 0x00]).expect("method reply");
            let mut req_hdr = [0u8; 4];
            socket.read_exact(&mut req_hdr).expect("connect hdr");
            assert_eq!(req_hdr, [0x05, 0x01, 0x00, 0x03]);
            let mut dlen = [0u8; 1];
            socket.read_exact(&mut dlen).expect("dlen");
            let mut domain = vec![0u8; usize::from(dlen[0]) + 2];
            socket.read_exact(&mut domain).expect("domain+port");
            socket
                .write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 22])
                .expect("connect reply");
        });

        let mut config = SshConnectionConfig::new(
            "example.test",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        );
        config.proxy = yshell_ssh::ProxyConfig::Socks5 {
            address: proxy_address,
            username: None,
            password: None,
            resolve_dns_by_proxy: true,
        };
        let backend = RealSftpBackend::new(config);
        let error = backend
            .list_dir("/")
            .expect_err("stub closes right after proxy tunnel opens");
        assert_eq!(error.kind, crate::SftpErrorKind::Backend);
        assert!(
            error.message.contains("SSH handshake failed"),
            "expected error to reach SSH handshake after proxy tunnel, got: {}",
            error.message
        );
        server.join().expect("socks5 stub");
    }

    #[test]
    fn upload_missing_local_file_returns_local_io() {
        let mut backend = RealSftpBackend::new(SshConnectionConfig::new(
            "127.0.0.1",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        ));
        let unique = format!(
            "yshell-sftp-missing-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let missing = std::env::temp_dir().join(unique);
        let error = backend
            .upload_file(&missing, "/remote.txt")
            .expect_err("missing local file should fail before SSH");
        assert_eq!(error.kind, crate::SftpErrorKind::LocalIo);
    }

    #[test]
    fn download_with_invalid_local_parent_returns_local_io() {
        let backend = RealSftpBackend::new(SshConnectionConfig::new(
            "127.0.0.1",
            22,
            AuthMethod::Agent {
                username: "alice".to_owned(),
            },
        ));
        let unique = format!(
            "yshell-sftp-parent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let file_parent = std::env::temp_dir().join(unique);
        fs::write(&file_parent, b"not a directory").expect("create regular file");
        let error = backend
            .download_file("/remote.txt", &file_parent.join("child.txt"))
            .expect_err("regular file parent should fail create_dir_all");
        let _ = fs::remove_file(&file_parent);
        assert_eq!(error.kind, crate::SftpErrorKind::LocalIo);
    }
}
