//! Keyboard shortcuts: every command, its default keys, and the user's own keys from
//! Settings › Shortcuts (`settings.shortcuts`, command id → list of keys like "Ctrl+Shift+D").
//! Each frame `poll` takes the pressed keys once, longest combination first, so Ctrl+Shift+G
//! never also fires Ctrl+G.
use egui::{Key, Modifiers};
use std::collections::BTreeMap;
use std::sync::RwLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Cmd {
    Save,
    SaveAs,
    Open,
    New,
    Import,
    Export,
    Settings,
    Undo,
    Redo,
    Play,
    Graph,
    SelectAll,
    Marker,
    CompSettings,
    WorkStart,
    WorkEnd,
    TimeRemap,
    Group,
    Ungroup,
    Pen,
    Selection,
    NextStop,
    PrevStop,
    Split,
    Duplicate,
    Delete,
    EasyEase,
    VoiceOver,
    Precompose,
    NewCamera,
    Move3d,
    Rotate3d,
    Scale3d,
    RevealAnimated,
    SearchEffects,
}

pub struct Info {
    pub cmd: Cmd,
    pub id: &'static str,
    pub label: &'static str,
    pub group: &'static str,
    pub defaults: &'static [&'static str],
    /// also works while typing in a text box
    pub while_typing: bool,
}

const fn c(cmd: Cmd, id: &'static str, label: &'static str, group: &'static str, defaults: &'static [&'static str], while_typing: bool) -> Info {
    Info { cmd, id, label, group, defaults, while_typing }
}

pub const ALL: &[Info] = &[
    c(Cmd::New, "new", "New project", "File", &["Ctrl+N"], true),
    c(Cmd::Open, "open", "Open project", "File", &["Ctrl+O"], true),
    c(Cmd::Save, "save", "Save", "File", &["Ctrl+S"], true),
    c(Cmd::SaveAs, "save_as", "Save as", "File", &["Ctrl+Shift+S"], true),
    c(Cmd::Import, "import", "Import", "File", &["Ctrl+I"], true),
    c(Cmd::Export, "export", "Export", "File", &["Ctrl+M"], true),
    c(Cmd::Settings, "settings", "Settings", "File", &["Ctrl+Comma"], true),
    c(Cmd::Undo, "undo", "Undo", "Edit", &["Ctrl+Z"], false),
    c(Cmd::Redo, "redo", "Redo", "Edit", &["Ctrl+Shift+Z", "Ctrl+Y"], false),
    c(Cmd::SelectAll, "select_all", "Select all layers", "Edit", &["Ctrl+A"], false),
    c(Cmd::Duplicate, "duplicate", "Duplicate", "Edit", &["Ctrl+D"], false),
    c(Cmd::Split, "split", "Split at playhead", "Edit", &["Ctrl+Shift+D"], false),
    c(Cmd::Delete, "delete", "Delete", "Edit", &["Delete", "Backspace"], false),
    c(Cmd::Group, "group", "Group", "Layer", &["Ctrl+G"], false),
    c(Cmd::Ungroup, "ungroup", "Ungroup", "Layer", &["Ctrl+Shift+G"], false),
    c(Cmd::TimeRemap, "time_remap", "Time remap", "Layer", &["Ctrl+Alt+T"], false),
    c(Cmd::Precompose, "precompose", "Pre-compose", "Layer", &["Ctrl+Shift+C"], false),
    c(Cmd::NewCamera, "new_camera", "New camera", "Layer", &["Ctrl+Alt+Shift+C"], false),
    c(Cmd::CompSettings, "comp_settings", "Composition settings", "Composition", &["Ctrl+K"], false),
    c(Cmd::WorkStart, "work_start", "Work area start at playhead", "Composition", &["B"], false),
    c(Cmd::WorkEnd, "work_end", "Work area end at playhead", "Composition", &["N"], false),
    c(Cmd::Play, "play", "Play / pause", "Timeline", &["Space"], false),
    c(Cmd::Marker, "marker", "Add marker", "Timeline", &["M"], false),
    c(Cmd::NextStop, "next_stop", "Next layer edge, keyframe or marker", "Timeline", &["K"], false),
    c(Cmd::PrevStop, "prev_stop", "Previous layer edge, keyframe or marker", "Timeline", &["J"], false),
    c(Cmd::Graph, "graph", "Graph editor", "Timeline", &["Shift+F3"], false),
    c(Cmd::EasyEase, "easy_ease", "Easy ease", "Timeline", &["F9"], false),
    c(Cmd::RevealAnimated, "reveal_animated", "Open or close layers, animated properties first (U)", "Timeline", &["U"], false),
    c(Cmd::SearchEffects, "search_effects", "Search effects (Effects & Presets)", "Edit", &["Ctrl+F"], true),
    c(Cmd::Selection, "selection_tool", "Selection tool", "Tools", &["V"], false),
    c(Cmd::Pen, "pen_tool", "Pen tool", "Tools", &["G"], false),
    c(Cmd::Move3d, "move_3d", "3D move (with turn rings)", "Tools", &["W"], false),
    c(Cmd::Rotate3d, "rotate_3d", "3D rotate", "Tools", &["E"], false),
    c(Cmd::Scale3d, "scale_3d", "3D scale", "Tools", &["R"], false),
    c(Cmd::VoiceOver, "voice_over", "Record voice over", "Audio", &["Ctrl+Shift+R"], false),
];

pub fn info(cmd: Cmd) -> &'static Info {
    ALL.iter().find(|i| i.cmd == cmd).expect("every command is listed")
}

/// "Ctrl+Shift+D" → modifiers and key. Ctrl means Cmd on a Mac.
pub fn parse(s: &str) -> Option<(Modifiers, Key)> {
    let mut m = Modifiers::NONE;
    let mut key = None;
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "cmd" | "command" => m = m | Modifiers::COMMAND,
            "shift" => m = m | Modifiers::SHIFT,
            "alt" | "option" => m = m | Modifiers::ALT,
            _ => key = Some(Key::from_name(part)?),
        }
    }
    key.map(|k| (m, k))
}

pub fn format(m: Modifiers, k: Key) -> String {
    let mut s = String::new();
    if m.command || m.ctrl {
        s += "Ctrl+";
    }
    if m.alt {
        s += "Alt+";
    }
    if m.shift {
        s += "Shift+";
    }
    s + k.name()
}

/// The keys of a command: the user's own if set, else the defaults.
pub fn bindings(user: &BTreeMap<String, Vec<String>>, cmd: Cmd) -> Vec<String> {
    let i = info(cmd);
    user.get(i.id).cloned().unwrap_or_else(|| i.defaults.iter().map(|s| s.to_string()).collect())
}

/// Menus show the first key; kept here so code without the settings can label its buttons.
static LABELS: RwLock<Vec<(Cmd, String)>> = RwLock::new(Vec::new());

/// Shortcut text for a menu item ("" when the command has no key).
pub fn label(cmd: Cmd) -> String {
    let have = LABELS.read().map(|l| l.iter().find(|(c, _)| *c == cmd).map(|(_, s)| s.clone())).ok().flatten();
    have.unwrap_or_else(|| info(cmd).defaults.first().map(|s| s.replace('+', " ")).unwrap_or_default())
}

/// Every command whose keys were pressed this frame (the key events are used up).
pub fn poll(ctx: &egui::Context, user: &BTreeMap<String, Vec<String>>) -> Vec<Cmd> {
    // Settings › Shortcuts is waiting for a key: leave every key to it
    if recording(ctx).is_some() {
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("km_pressed"), Vec::<Cmd>::new()));
        return Vec::new();
    }
    let typing = ctx.text_edit_focused();
    let mut all: Vec<(Cmd, Modifiers, Key, bool)> = Vec::new();
    let mut labels = Vec::new();
    for i in ALL {
        let b = bindings(user, i.cmd);
        labels.push((i.cmd, b.first().map(|s| s.replace('+', " ")).unwrap_or_default()));
        all.extend(b.iter().filter_map(|s| parse(s)).map(|(m, k)| (i.cmd, m, k, i.while_typing)));
    }
    if let Ok(mut l) = LABELS.write() {
        *l = labels;
    }
    // longest combination first: Ctrl+Shift+G must win over Ctrl+G (egui ignores extra Shift)
    all.sort_by_key(|(_, m, _, _)| std::cmp::Reverse(m.command as u8 + m.shift as u8 + m.alt as u8));
    let mut hit = Vec::new();
    for (cmd, m, k, while_typing) in all {
        if (typing && !while_typing) || hit.contains(&cmd) {
            continue;
        }
        // Ctrl X / C / V arrive as clipboard events, not keys
        let clip = |e: &egui::Event| match (k, e) {
            (Key::X, egui::Event::Cut) | (Key::C, egui::Event::Copy) => true,
            (Key::V, egui::Event::Paste(_)) => true,
            _ => false,
        };
        let as_clip = m.command && matches!(k, Key::X | Key::C | Key::V) && ctx.input_mut(|i| {
            // Ctrl Shift C is still a Copy event: the held Shift / Alt tell the combinations apart
            if i.modifiers.shift != m.shift || i.modifiers.alt != m.alt {
                return false;
            }
            let n = i.events.len();
            i.events.retain(|e| !clip(e));
            i.events.len() != n
        });
        if as_clip || ctx.input_mut(|i| i.consume_key(m, k)) {
            hit.push(cmd);
        }
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("km_pressed"), hit.clone()));
    hit
}

/// Settings › Shortcuts: the command waiting for its new key, and the frame the page last
/// said so (a page that is no longer shown stops the recording by itself).
pub fn recording_id() -> egui::Id {
    egui::Id::unique("km_recording_key")
}

pub fn recording(ctx: &egui::Context) -> Option<Cmd> {
    let now = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<Option<(Cmd, u64)>>(recording_id())).flatten().filter(|(_, f)| now <= f + 1).map(|(c, _)| c)
}

/// Whether `cmd`'s keys were pressed this frame (after `poll`).
pub fn pressed(ctx: &egui::Context, cmd: Cmd) -> bool {
    ctx.data(|d| d.get_temp::<Vec<Cmd>>(egui::Id::unique("km_pressed"))).is_some_and(|h| h.contains(&cmd))
}

/// The other commands already using `combo` (for the conflict warning).
pub fn conflicts(user: &BTreeMap<String, Vec<String>>, cmd: Cmd, combo: &str) -> Vec<&'static str> {
    let want = parse(combo);
    ALL.iter().filter(|i| i.cmd != cmd && bindings(user, i.cmd).iter().any(|b| parse(b) == want)).map(|i| i.label).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_format_and_defaults() {
        assert_eq!(parse("Ctrl+Shift+D"), Some((Modifiers::COMMAND | Modifiers::SHIFT, Key::D)));
        assert_eq!(parse("F9"), Some((Modifiers::NONE, Key::F9)));
        assert_eq!(parse("Ctrl+Nope"), None);
        let (m, k) = parse("Ctrl+Alt+T").unwrap();
        assert_eq!(parse(&format(m, k)), Some((m, k)));
        // every default parses, ids are unique
        let mut ids = std::collections::HashSet::new();
        for i in ALL {
            assert!(ids.insert(i.id), "{}", i.id);
            for d in i.defaults {
                assert!(parse(d).is_some(), "{d}");
            }
        }
        let mut user = BTreeMap::new();
        user.insert("split".to_string(), vec!["Ctrl+X".to_string()]);
        assert_eq!(bindings(&user, Cmd::Split), vec!["Ctrl+X"]);
        assert_eq!(conflicts(&user, Cmd::Duplicate, "Ctrl+X"), vec!["Split at playhead"]);
    }
}
