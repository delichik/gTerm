# Vendor patch: gpui 0.3.0

Source: crates.io `gpui` 0.3.0 vendored under `crates/yshell-gpui/vendor/gpui`
(patched from crates.io via the root `[patch.crates-io]` table).

## Keep the high-rate-input present-only keepalive on demand-driven frame sources (W6)

`Window`'s `on_request_frame` handler used to end every request by
rescheduling / waking the platform frame source only when

* the window was still dirty,
* next-frame callbacks were pending, or
* the rendered scene had an animation interval.

On Windows the frame source was the vsync thread's unconditional
`RedrawWindow` per window, so a request arrived again on the next vsync no
matter what; that request still called `present()` (no draw) while
`InputRateTracker::is_high_rate()` was inside its one-second sustain window
after a burst of >60 Hz input, which is the documented "keep presenting
briefly after high-rate input to prevent display underclocking" behaviour.

`gpui_platform_windows` now only invalidates a window when GPUI asks for a
frame (`frame_waker` / `schedule_frame`). Without a reschedule the keepalive
would stop after the first frame. Patch (`src/window.rs`, `on_request_frame`):

* the post-frame `schedule_frame()` condition now also includes
  `high_rate_input`;
* the post-frame `wake_platform()` condition now also includes
  `high_rate_input`.

`high_rate_input` is captured from the request that just ran and is bounded by
the tracker's one-second sustain window, so this cannot keep an idle window
awake indefinitely. Behaviour before: input that changes nothing in the UI
produced present-only frames for up to one second at refresh cadence. Behaviour
after: the same, driven by the explicit waker/schedule_frame calls instead of
an implicit per-vsync invalidation. Dirty windows, next-frame callbacks and
scene animations were already rescheduled and are unchanged.

Note: the gpui crate is a path-patched dependency and not a workspace member,
so `cargo test -p gpui` is not available here (`error: package gpui cannot be
tested because it requires dev-dependencies and is not a member of the
workspace`). Verification is by compilation through the consumers:
`cargo check --offline -p gpui_platform_windows --target-dir target`,
`cargo check --offline -p yshell-gpui --target-dir target` and
`cargo check --offline --release -p yshell-gpui --target-dir target`.

## Outer window bounds for parent/child centre alignment

`PlatformWindow` has a provided `outer_bounds()` method (defaulting to the
client `bounds()`), and `Window::outer_bounds()` exposes it. The Windows backend
implements it with `GetWindowRect` converted to logical pixels. This lets
`yshell-gpui` centre a tool window on its parent window's **visible frame**
centre instead of the parent's client-area centre; the two differ by the
asymmetric titlebar / border offsets (about 12px at 100% on the main window).
The default keeps every other platform's previous behaviour unchanged.
