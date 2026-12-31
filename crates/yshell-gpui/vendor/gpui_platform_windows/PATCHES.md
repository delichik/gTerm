# Vendor patch: gpui_platform_windows 0.3.0 (Stage E / E10)

Source: crates.io `gpui_platform_windows` 0.3.0 (`src/` + `Cargo.toml` +
`LICENSE-APACHE` copied verbatim; tests/readme are not published by the
registry crate). Changed files: `src/events.rs` (dead-key composition) and
`src/platform.rs` + `src/window.rs` (demand-driven window invalidation, W6).

## Dead-key composition on Windows

`process_key` called `ToUnicode` with `wFlags = 0x4` for both keydown and keyup.
For a pending dead key that flag not only leaves the keyboard state untouched,
it also makes the keyboard layout ignore the dead accent: on a real
US-International layout (`LoadKeyboardLayoutW("00020409")`) a dead `'` followed
by `e` returned plain `e` instead of `é` (probe with `ToUnicodeEx`: flag 0x4 →
`e`, flag 0 → `é`). Live in the terminal that meant `'` + `e` + Enter sent only
`e` to the PTY (the accent was swallowed as a `prefer_character_input` keydown
and the following keydown carried the base character).

Patch (`src/events.rs` only):

* `handle_key_event` / `parse_normal_key` / `process_key` take a
  `compose_dead_keys: bool`;
* `handle_keydown_msg` passes `true` and the first `ToUnicode` call on keydown
  uses flag `0` instead of `0x4`, so a dead key sets the pending accent and the
  next keydown composes and clears it into `key_char` (e.g. `é`);
* keyup (`handle_keyup_msg`, `handle_syskeyup_msg`) passes `false` and keeps
  `0x4` so the keyup never consumes the pending dead accent before the next
  keydown;
* the no-modifier baseline `ToUnicode` call stays `0x4` (a query only).

AltGr (`Ctrl+Alt` keyboard state) was already translated correctly by the
original code and is unchanged. IME (`WM_IME_COMPOSITION` / `WM_CHAR`) is
unchanged. The main shell claims text keydowns so `TranslateMessage` is skipped
and no duplicate `WM_CHAR` is generated; dead-key composition therefore reaches
the app only through this `key_char`.

## Demand-driven window invalidation (W6: idle vsync wakeup)

Previously the vsync thread called `RedrawWindow(hwnd, None, None,
RDW_INVALIDATE)` for every tracked window on every refresh tick
(`platform.rs`, `begin_vsync_thread`). Even with no frame demand that queued a
`WM_PAINT` per window per vsync, which entered `draw_window` ->
`request_frame` on the UI thread (including GPUI's power-state lookup before
it decided not to draw). The Windows window also did not implement
`PlatformWindow::frame_waker` / `schedule_frame` (both were the no-op
defaults), so this unconditional invalidation was the only frame source; GPUI's
waker was `None` on Windows.

Patch:

* `src/window.rs`: `WindowsWindowState` gains
  `frame_demand: Arc<AtomicBool>`. `WindowsWindow::schedule_frame()` and
  `WindowsWindow::frame_waker()` set this flag. They never touch the HWND or
  GPUI state, so they are safe re-entrantly and from any thread; demand stays
  coalesced at the monitor refresh cadence because drawing still goes through
  the vsync thread's invalidation -> `WM_PAINT` -> `request_frame` path.
* `src/platform.rs`: `TrackedWindow` shares the window's `frame_demand`. Each
  vsync tick consumes the flag (`swap(false, Relaxed)`) and only calls
  `RedrawWindow` when the window is presentable and either demand was set or
  the presentability state changed. Presentability transitions still
  invalidate once (first show, restore from minimized, uncloak); demand is
  consumed even while a window is hidden/minimized, which is safe because GPUI
  keeps its own dirty flag until a frame is actually drawn and the transition
  back to presentable invalidates again.
* `gpui/src/window.rs` (see `vendor/gpui/PATCHES.md`): the `request_frame`
  handler now also calls `schedule_frame()` / `wake_platform()` while
  `high_rate_input` is inside its one-second sustain window, preserving the
  brief present-only keepalive that the old per-vsync requests supplied
  implicitly.

Demand sources that keep working: the first frame (the invalidator starts
dirty and `set_platform_waker` fires immediately -> demand, plus the
first-presentable transition); `cx.notify`/`refresh` (dirty -> waker);
next-frame callbacks and animations (`Window::on_next_frame` calls
`schedule_frame` + `wake_platform`, and the post-frame reschedule covers
remaining dirty/callbacks/animation/high-rate input); throttled-frame retry
(the handler already calls `schedule_frame` + `wake_platform`); window
activation and accessibility activation (both call `Window::refresh`);
DPI/resize/restore (`WM_SIZE`/`WM_DPICHANGED` -> `bounds_changed` ->
`refresh`); timers and foreground tasks (notify -> waker); device-lost
recovery (the device monitor still sends `WM_GPUI_GPU_DEVICE_LOST` and then
`WM_GPUI_FORCE_UPDATE_WINDOW`, which draws via `draw_window(true)`
independently of demand). A plain visibility change still only updates
visibility state, as before; a frame is drawn only if something dirtied it.

Not changed: the vsync thread still wakes once per refresh (`DwmFlush`) and
still records profiler frame signals. The saving is that idle windows no
longer get a per-vsync `WM_PAINT`, `draw_window`, `request_frame` round-trip
on the UI thread. Known tradeoff: input that changes nothing in the UI no
longer repaints at all; the high-rate-input present-only keepalive is bounded
by its original one-second sustain window.

Verification: `cargo check --offline -p gpui_platform_windows --target-dir
target`; `cargo test --offline -p gpui_platform_windows --target-dir target`
(26 passed); `cargo check --offline -p yshell-gpui --target-dir target`;
`cargo check --offline --release -p yshell-gpui --target-dir target`. The
message-loop/visual behavior (first paint, hover, menu/overlay repaint,
DPI/resize, animations, minimize/restore) is not covered by these unit tests
and needs an interactive smoke test.

## Window/taskbar icon resource ID

`gterm-ui.exe` is the UI role binary, so its PE icon resource ID 1 is the UI
role icon (`assets/icons/gterm-ui.ico`, shown by Explorer / Task Manager).
The main gTerm application icon (`assets/icons/gterm.ico`) is embedded as
resource ID 2 and loaded by `load_icon()` for runtime windows/taskbar icons.

Changed `src/platform.rs`: `load_icon()` calls `LoadImageW(..., PCWSTR(2), ...)`
instead of resource ID 1. Keep `crates/yshell-gpui/build.rs` resource IDs and
this lookup in sync; Explorer falls back to the lowest icon ID (1), while GPUI
uses ID 2.

## Outer window bounds for parent/child centre alignment

`WindowsWindow` implements `PlatformWindow::outer_bounds()` using DWM's
`DWMWA_EXTENDED_FRAME_BOUNDS` (visible frame, excluding invisible resize
borders and shadow), falling back to `GetWindowRect` and then the client
`bounds()` when the calls fail; the rect is divided by the window's current
scale factor. `yshell-gpui` uses it as the
anchor for tool-window placement: the dialog's visible frame centre is aligned
exactly with the owning main window's visible frame centre (instead of the
client-area centre, which is offset by the titlebar/border asymmetry).
