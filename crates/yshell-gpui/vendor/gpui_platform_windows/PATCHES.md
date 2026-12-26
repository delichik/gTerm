# Vendor patch: gpui_platform_windows 0.3.0 (Stage E / E10)

Source: crates.io `gpui_platform_windows` 0.3.0 (`src/` + `Cargo.toml` +
`LICENSE-APACHE` copied verbatim; tests/readme are not published by the
registry crate). Only `src/events.rs` is changed.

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
