//! The keys that other programs use for the same commands.

use ripgrip_db::Keymap;

/// The id of a command, and its keys.
type Preset = &'static [(&'static str, &'static [&'static str])];

const IS_MAC: bool = cfg!(target_os = "macos");

/// Only what differs from the usual keys.
pub fn preset(keymap: Keymap) -> Preset {
    match keymap {
        Keymap::Usual => &[],
        Keymap::DataGrip if IS_MAC => DATAGRIP_MAC,
        Keymap::DataGrip => DATAGRIP,
        Keymap::VsCode if IS_MAC => VS_CODE_MAC,
        Keymap::VsCode => VS_CODE,
    }
}

// On macOS a key with Shift goes by the sign that it types, such as `_` for Shift and `-`.

const DATAGRIP_MAC: Preset = &[
    ("go-to", &["cmd-o", "cmd-shift-o", "cmd-alt-o"]),
    ("back", &["cmd-[", "cmd-alt-left"]),
    ("forward", &["cmd-]", "cmd-alt-right"]),
    ("tab.next", &["cmd-}", "ctrl-right"]),
    ("tab.previous", &["cmd-{", "ctrl-left"]),
    ("editor.describe", &["f1", "ctrl-j"]),
    ("editor.arguments", &["cmd-p"]),
    ("editor.data", &["f4", "cmd-down"]),
    ("editor.usages", &["alt-f7"]),
    ("explorer.usages", &["alt-f7"]),
    ("editor.next-usage", &["ctrl-alt-down"]),
    ("editor.previous-usage", &["ctrl-alt-up"]),
    ("editor.next-statement", &["ctrl-shift-down"]),
    ("editor.previous-statement", &["ctrl-shift-up"]),
    ("editor.fold-all", &["cmd-_"]),
    ("editor.unfold-all", &["cmd-+"]),
    ("editor.delete-line", &["cmd-backspace"]),
    ("editor.join-lines", &["ctrl-shift-j"]),
];

// Ctrl+Q for the description is left out: it quits the app wherever there is nothing to describe.
const DATAGRIP: Preset = &[
    ("go-to", &["ctrl-n", "ctrl-shift-n", "ctrl-alt-shift-n"]),
    ("tab.close", &["ctrl-f4"]),
    ("tab.next", &["alt-right"]),
    ("tab.previous", &["alt-left"]),
    ("reload", &["ctrl-f5"]),
    ("settings", &["ctrl-alt-s"]),
    ("editor.arguments", &["ctrl-p"]),
    ("editor.usages", &["alt-f7"]),
    ("explorer.usages", &["alt-f7"]),
    ("editor.next-usage", &["ctrl-alt-down"]),
    ("editor.previous-usage", &["ctrl-alt-up"]),
    ("editor.extend", &["ctrl-w"]),
    ("editor.shrink", &["ctrl-shift-w"]),
    ("editor.next-statement", &["alt-down"]),
    ("editor.previous-statement", &["alt-up"]),
    ("editor.fold-all", &["ctrl-shift--"]),
    ("editor.unfold-all", &["ctrl-shift-="]),
    ("editor.delete-line", &["ctrl-y"]),
];

const VS_CODE_MAC: Preset = &[
    ("commands", &["cmd-shift-p"]),
    ("go-to", &["cmd-p", "cmd-t"]),
    ("explorer", &["cmd-b"]),
    ("split.same-right", &["cmd-\\"]),
    ("back", &["ctrl--"]),
    ("forward", &["ctrl-_"]),
    ("zoom.in", &["cmd-="]),
    ("zoom.out", &["cmd--"]),
    ("zoom.reset", &["cmd-0"]),
    ("editor.changes", &["cmd-."]),
    ("editor.format", &["alt-shift-f"]),
    ("editor.definition", &["f12"]),
    ("editor.rename", &["f2"]),
    ("editor.next-problem", &["f8"]),
    ("editor.previous-problem", &["shift-f8"]),
    ("editor.usages", &["shift-f12"]),
    ("explorer.usages", &["shift-f12"]),
    ("editor.next-usage", &["f7"]),
    ("editor.previous-usage", &["shift-f7"]),
    ("editor.extend", &["ctrl-shift-cmd-right"]),
    ("editor.shrink", &["ctrl-shift-cmd-left"]),
    ("editor.fold", &["cmd-alt-["]),
    ("editor.unfold", &["cmd-alt-]"]),
    ("editor.statements", &["cmd-shift-o"]),
    ("editor.duplicate", &["alt-shift-down"]),
    ("editor.move-line-up", &["alt-up"]),
    ("editor.move-line-down", &["alt-down"]),
    ("editor.join-lines", &["ctrl-j"]),
    ("editor.next-occurrence", &["cmd-d"]),
    ("editor.line", &["ctrl-g"]),
    ("debug.resume", &["f5"]),
    ("debug.over", &["f10"]),
    ("debug.into", &["f11"]),
    ("debug.out", &["shift-f11"]),
    ("debug.stop", &["shift-f5"]),
    ("debug.breakpoint", &["f9"]),
];

// F11 is for the full screen there too, so stepping into a routine needs another key.
const VS_CODE: Preset = &[
    ("commands", &["ctrl-shift-p"]),
    ("go-to", &["ctrl-p", "ctrl-t"]),
    ("explorer", &["ctrl-b"]),
    ("split.same-right", &["ctrl-\\"]),
    ("tab.close", &["ctrl-w", "ctrl-f4"]),
    ("back", &["alt-left"]),
    ("forward", &["alt-right"]),
    ("zoom.in", &["ctrl-="]),
    ("zoom.out", &["ctrl--"]),
    ("zoom.reset", &["ctrl-0"]),
    ("editor.changes", &["ctrl-."]),
    ("editor.format", &["alt-shift-f"]),
    ("editor.definition", &["f12"]),
    ("editor.rename", &["f2"]),
    ("editor.next-problem", &["f8"]),
    ("editor.previous-problem", &["shift-f8"]),
    ("editor.usages", &["shift-f12"]),
    ("explorer.usages", &["shift-f12"]),
    ("editor.next-usage", &["f7"]),
    ("editor.previous-usage", &["shift-f7"]),
    ("editor.extend", &["alt-shift-right"]),
    ("editor.shrink", &["alt-shift-left"]),
    ("editor.fold", &["ctrl-shift-["]),
    ("editor.unfold", &["ctrl-shift-]"]),
    ("editor.statements", &["ctrl-shift-o"]),
    ("editor.duplicate", &["alt-shift-down"]),
    ("editor.move-line-up", &["alt-up"]),
    ("editor.move-line-down", &["alt-down"]),
    ("editor.next-occurrence", &["ctrl-d"]),
    ("editor.line", &["ctrl-g"]),
    ("debug.resume", &["f5"]),
    ("debug.over", &["f10"]),
    ("debug.into", &["alt-f11"]),
    ("debug.out", &["shift-f11"]),
    ("debug.stop", &["shift-f5"]),
    ("debug.breakpoint", &["f9"]),
];
