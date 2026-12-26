//! Windows notification-area (tray) icon for the Host process (`gterm.exe`).
//!
//! The icon is shown for the whole lifetime of a GUI Host (`gterm` /
//! `gterm --shell`): left click opens (or brings back) a window, the context
//! menu offers “打开 gTerm” and “退出 gTerm”. With `[ui] resident_in_tray`
//! enabled the Host keeps running here after the last GUI window closes so an
//! enabled MCP endpoint stays reachable; “退出 gTerm” (and every explicit
//! [`super::api::HostCommand::RequestShutdown`]) still ends the Host, MCP
//! daemon and bridge regardless of the setting.
//!
//! Threading: Win32 windows belong to the thread that created them, so the
//! icon lives on its own `yshell-host-tray` thread with a hidden top-level
//! window and a `GetMessageW` loop. That thread never touches the non-`Send`
//! `HostService`; it only talks to [`TrayBridge`], a thread-safe handle (the
//! shared [`ShellInbox`] + [`HostWakeup`] + an atomic quit flag) that the
//! supervisor loop drains.
//!
//! Non-Windows builds compile to an inert handle: the feature is Windows-only.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::shell_inbox::{ShellCommand, ShellInbox};
use super::HostWakeup;

/// Thread-safe actions the tray thread may ask the Host to perform.
#[derive(Clone)]
pub struct TrayBridge {
    shell_inbox: ShellInbox,
    wakeup: HostWakeup,
    quit_requested: Arc<AtomicBool>,
}

impl TrayBridge {
    #[must_use]
    pub fn new(shell_inbox: ShellInbox, wakeup: HostWakeup) -> Self {
        Self {
            shell_inbox,
            wakeup,
            quit_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    /// 托盘“打开 gTerm”：与第二次启动共用同一条 Shell inbox。
    ///
    /// 没有 Shell 附着时，Host supervisor loop 的 `drain_shell_inbox` 会拉起新
    /// Shell；已有 Shell 附着时，Shell IPC 线程把它转成 `OpenWindow` 通知。
    /// `ShellInbox::push` 会唤醒 Host 循环。
    pub fn open_window(&self) {
        self.shell_inbox.push(ShellCommand::OpenWindow);
    }

    /// 托盘“退出 gTerm”：显式退出请求，常驻状态下也必须真正结束 Host。
    pub fn request_quit(&self) {
        self.quit_requested.store(true, Ordering::SeqCst);
        self.wakeup.notify();
    }

    /// Supervisor loop 轮询：是否收到托盘退出请求（读后清零）。
    #[must_use]
    pub fn take_quit_request(&self) -> bool {
        self.quit_requested.swap(false, Ordering::SeqCst)
    }
}

/// Owns the tray thread. Dropping the handle removes the icon and stops the
/// thread (bounded wait; a wedged thread is detached and the Host continues).
pub struct TrayHandle {
    #[cfg(windows)]
    _inner: windows_tray::Handle,
}

impl TrayHandle {
    /// Starts the tray thread. Never fails the Host: spawn/registration
    /// problems are logged with `tracing::warn!` and the Host keeps running
    /// without an icon.
    #[must_use]
    pub fn start(bridge: TrayBridge) -> Self {
        #[cfg(windows)]
        {
            Self {
                _inner: windows_tray::Handle::start(bridge),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = bridge;
            Self {}
        }
    }
}

#[cfg(windows)]
mod windows_tray {
    //! Win32 implementation. The workspace denies `unsafe` by default; every
    //! FFI call below is a narrow, self-contained Win32 call documented at the
    //! call site.

    use std::cell::RefCell;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, LoadImageW, PostMessageW,
        PostQuitMessage, RegisterClassW, SetForegroundWindow, TrackPopupMenu, TranslateMessage,
        HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED, MF_SEPARATOR, MF_STRING,
        MSG, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE,
        WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
    };

    use super::TrayBridge;

    const TRAY_ICON_ID: u32 = 1;
    /// Tray callback message (`WM_APP + 1`). The icon deliberately keeps the
    /// default callback version: `lParam` is then the mouse message itself
    /// (`WM_LBUTTONUP`, `WM_RBUTTONUP`, …), which is the classic, stable layout.
    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const IDM_OPEN: u32 = 1;
    const IDM_QUIT: u32 = 2;
    const CLASS_NAME: &str = "YShellHostTrayWindow";

    /// The tray window proc needs the bridge. There is exactly one tray per
    /// Host process, so a process-wide slot is enough (and avoids passing a
    /// raw pointer through `CreateWindowExW`).
    static TRAY_BRIDGE: Mutex<Option<TrayBridge>> = Mutex::new(None);

    thread_local! {
        /// Debounce for the open request: a double click delivers two button
        /// notifications, and one gesture must not open two windows.
        static LAST_OPEN_REQUEST: RefCell<Option<Instant>> = const { RefCell::new(None) };
    }

    #[derive(Default)]
    pub(super) struct SharedState {
        hwnd: AtomicIsize,
        alive: AtomicBool,
    }

    pub(super) struct Handle {
        shared: Arc<SharedState>,
        join: Option<JoinHandle<()>>,
    }

    impl Handle {
        pub(super) fn start(bridge: TrayBridge) -> Self {
            match TRAY_BRIDGE.lock() {
                Ok(mut slot) => *slot = Some(bridge),
                Err(_) => tracing::warn!("gTerm tray: bridge slot lock poisoned"),
            }
            let shared = Arc::new(SharedState::default());
            let thread_shared = Arc::clone(&shared);
            match thread::Builder::new()
                .name("yshell-host-tray".to_owned())
                .spawn(move || run_window(thread_shared))
            {
                Ok(join) => Self {
                    shared,
                    join: Some(join),
                },
                Err(error) => {
                    tracing::warn!(%error, "failed to spawn the gTerm tray thread; continuing without a tray icon");
                    Self { shared, join: None }
                }
            }
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            // Ask the tray window to close; WM_CLOSE → DestroyWindow → WM_DESTROY
            // removes the icon (NIM_DELETE) and posts WM_QUIT for the loop.
            if self.shared.alive.load(Ordering::SeqCst) {
                let hwnd = self.shared.hwnd.load(Ordering::SeqCst) as HWND;
                if !hwnd.is_null() {
                    #[allow(unsafe_code)]
                    // SAFETY: posting a close message to a window created and
                    // still owned by the tray thread is a documented Win32 call.
                    unsafe {
                        let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
                    }
                }
            }
            let Some(join) = self.join.take() else {
                return;
            };
            let deadline = Instant::now() + Duration::from_millis(800);
            while !join.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if join.is_finished() {
                if join.join().is_err() {
                    tracing::warn!("gTerm tray thread ended with a panic; Host continues");
                }
            } else {
                // Never block Host shutdown on a wedged tray thread; the
                // process is exiting anyway and the icon disappears with it.
                tracing::warn!("gTerm tray thread did not stop in time; detaching it");
                drop(join);
            }
        }
    }

    /// Clears `alive`/`hwnd` when the tray thread ends (including on unwind).
    struct AliveGuard {
        shared: Arc<SharedState>,
    }

    impl AliveGuard {
        fn new(shared: Arc<SharedState>) -> Self {
            shared.alive.store(true, Ordering::SeqCst);
            Self { shared }
        }
    }

    impl Drop for AliveGuard {
        fn drop(&mut self) {
            self.shared.alive.store(false, Ordering::SeqCst);
            self.shared.hwnd.store(0, Ordering::SeqCst);
        }
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn write_wide(buffer: &mut [u16], text: &str) {
        let units: Vec<u16> = text
            .encode_utf16()
            .take(buffer.len().saturating_sub(1))
            .collect();
        buffer[..units.len()].copy_from_slice(&units);
    }

    fn bridge() -> Option<TrayBridge> {
        TRAY_BRIDGE.lock().ok().and_then(|slot| slot.clone())
    }

    #[allow(unsafe_code)]
    // SAFETY: the message loop owns a hidden window on this thread; GetMessageW
    // / TranslateMessage / DispatchMessageW is the standard Win32 idiom.
    fn run_window(shared: Arc<SharedState>) {
        let _alive = AliveGuard::new(Arc::clone(&shared));
        // SAFETY: null asks for the current module's HINSTANCE; no arguments.
        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        if hinstance.is_null() {
            tracing::warn!("gTerm tray: GetModuleHandleW failed; running without a tray icon");
            return;
        }
        let class_name = wide(CLASS_NAME);
        let window_name = wide("gTerm tray");
        let class = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(window_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        };
        // SAFETY: `class` and its class-name string outlive the call.
        let registered = unsafe { RegisterClassW(&class) };
        if registered == 0 {
            tracing::warn!("gTerm tray: RegisterClassW failed; running without a tray icon");
            return;
        }
        // SAFETY: class name is registered; no parent/menu; empty hidden
        // top-level window used only as the tray callback target.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class_name.as_ptr(),
                window_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            tracing::warn!("gTerm tray: CreateWindowExW failed; running without a tray icon");
            return;
        }
        shared.hwnd.store(hwnd as isize, Ordering::SeqCst);

        let icon = load_icon(hinstance);
        if !add_icon(hwnd, icon) {
            tracing::warn!(
                "gTerm tray: Shell_NotifyIconW(NIM_ADD) failed; running without a tray icon"
            );
            // SAFETY: destroys our own hidden window on the owning thread.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            return;
        }
        tracing::info!("gTerm tray icon added");

        // SAFETY: zeroed MSG is the documented starting state for GetMessageW.
        let mut message: MSG = unsafe { std::mem::zeroed() };
        loop {
            // SAFETY: `message` is a valid out-pointer; null hwnd means all
            // windows of this thread.
            let result = unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) };
            if result == 0 {
                break; // WM_QUIT (posted by WM_DESTROY)
            }
            if result == -1 {
                tracing::warn!("gTerm tray: GetMessageW failed; tray thread stopping");
                break;
            }
            // SAFETY: `message` was filled by GetMessageW.
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        tracing::info!("gTerm tray thread stopped");
    }

    /// gterm.exe embeds `assets/icons/gterm.ico` as icon resource ID 1
    /// (build.rs). Fall back to the stock application icon if that is missing.
    fn load_icon(hinstance: HINSTANCE) -> HICON {
        // MAKEINTRESOURCEW(1) == (LPCWSTR)1: an integer resource id, not a
        // real pointer (hence no provenance).
        let resource_id = std::ptr::without_provenance::<u16>(1);
        #[allow(unsafe_code)]
        // SAFETY: shared image load from this module's resources; LR_SHARED
        // means the handle must not be freed by us.
        let loaded = unsafe {
            LoadImageW(
                hinstance,
                resource_id,
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            )
        };
        if !loaded.is_null() {
            return loaded as HICON;
        }
        tracing::warn!(
            "gTerm tray: icon resource 1 not found; falling back to the default application icon"
        );
        #[allow(unsafe_code)]
        // SAFETY: stock shared icon, no free needed.
        let fallback = unsafe { LoadIconW(hinstance, IDI_APPLICATION) };
        if !fallback.is_null() {
            return fallback;
        }
        #[allow(unsafe_code)]
        // SAFETY: stock shared icon, no free needed.
        unsafe {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        }
    }

    fn notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
        // SAFETY: NOTIFYICONDATAW is a plain C struct that only holds integers,
        // arrays and pointers; all-zero is its documented empty state.
        #[allow(unsafe_code)]
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = TRAY_ICON_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY_CALLBACK;
        data.hIcon = icon;
        write_wide(&mut data.szTip, "gTerm");
        data
    }

    fn add_icon(hwnd: HWND, icon: HICON) -> bool {
        let mut data = notify_data(hwnd, icon);
        if icon.is_null() {
            // No usable icon handle: still register the callback + tooltip.
            data.uFlags &= !NIF_ICON;
        }
        #[allow(unsafe_code)]
        // SAFETY: `data` is a fully initialised NOTIFYICONDATAW for our hwnd.
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
        added != 0
    }

    fn remove_icon(hwnd: HWND) {
        let data = notify_data(hwnd, std::ptr::null_mut());
        #[allow(unsafe_code)]
        // SAFETY: deletes the icon previously added for this hwnd.
        let removed = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        if removed == 0 {
            tracing::warn!(
                "gTerm tray: Shell_NotifyIconW(NIM_DELETE) returned 0 (icon may already be gone)"
            );
        }
    }

    fn open_from_tray() {
        let now = Instant::now();
        let allow = LAST_OPEN_REQUEST.with(|last| {
            let mut last = last.borrow_mut();
            match *last {
                Some(previous)
                    if now.saturating_duration_since(previous) < Duration::from_millis(450) =>
                {
                    false
                }
                _ => {
                    *last = Some(now);
                    true
                }
            }
        });
        if !allow {
            return;
        }
        if let Some(bridge) = bridge() {
            bridge.open_window();
        }
    }

    fn request_quit() {
        if let Some(bridge) = bridge() {
            bridge.request_quit();
        }
    }

    #[allow(unsafe_code)]
    // SAFETY: Win32 window procedure for our own hidden tray window.
    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            WM_TRAY_CALLBACK => {
                // Default callback version: lParam is the mouse message.
                match (lparam & 0xFFFF) as u32 {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_from_tray(),
                    WM_RBUTTONUP => show_menu(hwnd),
                    _ => {}
                }
                0
            }
            WM_CLOSE => {
                // SAFETY: end the hidden window; WM_DESTROY follows.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                remove_icon(hwnd);
                // SAFETY: ends the GetMessageW loop on this thread.
                unsafe {
                    PostQuitMessage(0);
                }
                0
            }
            _ => {
                // SAFETY: default handling for every message we do not own.
                unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
            }
        }
    }

    #[allow(unsafe_code)]
    fn show_menu(hwnd: HWND) {
        // SAFETY: creates an empty popup menu owned by this thread.
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            tracing::warn!("gTerm tray: CreatePopupMenu failed");
            return;
        }
        let open_label = wide("打开 gTerm");
        let quit_label = wide("退出 gTerm");
        // SAFETY: menu is valid; labels outlive the calls; IDs are ours.
        let appended = unsafe {
            AppendMenuW(menu, MF_STRING, IDM_OPEN as usize, open_label.as_ptr()) != 0
                && AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null()) != 0
                && AppendMenuW(menu, MF_STRING, IDM_QUIT as usize, quit_label.as_ptr()) != 0
        };
        let mut selected = 0u32;
        if appended {
            // SAFETY: POINT is a plain out-struct.
            let mut point = POINT { x: 0, y: 0 };
            let got_cursor = unsafe { GetCursorPos(&mut point) } != 0;
            let (x, y) = if got_cursor {
                (point.x, point.y)
            } else {
                (0, 0)
            };
            // The tray owns the foreground while its menu is open so the popup
            // dismisses correctly when clicking elsewhere.
            // SAFETY: our own hidden window; best-effort foreground switch.
            unsafe {
                let _ = SetForegroundWindow(hwnd);
            }
            // SAFETY: TPM_RETURNCMD returns the chosen command id without
            // posting WM_COMMAND; the menu is dismissed before it is destroyed.
            let command = unsafe {
                TrackPopupMenu(
                    menu,
                    TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
                    x,
                    y,
                    0,
                    hwnd,
                    std::ptr::null(),
                )
            };
            if command != 0 {
                selected = command as u32;
            }
            // SAFETY: documented workaround so a second right click still opens
            // the menu (posts a benign WM_NULL).
            unsafe {
                let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
            }
        } else {
            tracing::warn!("gTerm tray: could not build the tray menu");
        }
        // SAFETY: menu is no longer displayed; free it.
        unsafe {
            let _ = DestroyMenu(menu);
        }
        match selected {
            IDM_OPEN => open_from_tray(),
            IDM_QUIT => request_quit(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_bridge_routes_open_window_and_quit_through_thread_safe_state() {
        let inbox = ShellInbox::new();
        let bridge = TrayBridge::new(inbox.clone(), HostWakeup::new());

        // “打开 gTerm” goes through the same Shell inbox as a second launch.
        bridge.open_window();
        assert_eq!(inbox.try_pop(), Some(ShellCommand::OpenWindow));

        // “退出 gTerm” sets a read-and-clear quit request.
        assert!(!bridge.take_quit_request());
        bridge.request_quit();
        assert!(bridge.take_quit_request());
        assert!(
            !bridge.take_quit_request(),
            "one quit request triggers once"
        );

        // The tray thread only ever holds a clone of the bridge.
        let tray_thread_bridge = bridge.clone();
        tray_thread_bridge.request_quit();
        assert!(bridge.take_quit_request());
    }
}
