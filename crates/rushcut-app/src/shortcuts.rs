//! Keyboard shortcuts the user can change.

use egui::{Event, Key, Modifiers};
use rushcut_capture::HotkeyCombo;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ToggleRecording,
    NewProject,
    OpenProject,
    Save,
    SaveAs,
    Options,
    PlayPause,
    Split,
    Delete,
    Group,
    Ungroup,
    AddZoom,
    AutoZoom,
    Voiceover,
    Undo,
    Redo,
    StepBack,
    StepForward,
    GoToStart,
    GoToEnd,
}

pub const GROUPS: [(&str, &[Action]); 3] = [
    ("Recording", &[Action::ToggleRecording]),
    (
        "Project",
        &[
            Action::NewProject,
            Action::OpenProject,
            Action::Save,
            Action::SaveAs,
            Action::Options,
        ],
    ),
    (
        "Editing",
        &[
            Action::PlayPause,
            Action::Split,
            Action::Delete,
            Action::Group,
            Action::Ungroup,
            Action::AddZoom,
            Action::AutoZoom,
            Action::Voiceover,
            Action::Undo,
            Action::Redo,
            Action::StepBack,
            Action::StepForward,
            Action::GoToStart,
            Action::GoToEnd,
        ],
    ),
];

fn all_actions() -> impl Iterator<Item = Action> {
    GROUPS.iter().flat_map(|(_, actions)| actions.iter().copied())
}

impl Action {
    /// Name in the settings file, label in the options, default shortcut ("" for none).
    fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::ToggleRecording => ("record", "Start or stop recording", "Ctrl+Shift+F9"),
            Self::NewProject => ("new_project", "New project", "Ctrl+N"),
            Self::OpenProject => ("open_project", "Open project", "Ctrl+O"),
            Self::Save => ("save", "Save", "Ctrl+S"),
            Self::SaveAs => ("save_as", "Save as", "Ctrl+Shift+S"),
            Self::Options => ("options", "Options", "Ctrl+Comma"),
            Self::PlayPause => ("play_pause", "Play or pause", "Space"),
            Self::Split => ("split", "Split the clips", "S"),
            Self::Delete => ("delete", "Delete the selection", "Delete"),
            Self::Group => ("group", "Group the selected clips", "Ctrl+G"),
            Self::Ungroup => ("ungroup", "Ungroup", "Ctrl+Shift+G"),
            Self::AddZoom => ("add_zoom", "Add a zoom", "Z"),
            Self::AutoZoom => ("auto_zoom", "Auto zoom", ""),
            Self::Voiceover => ("voiceover", "Start or stop voiceover", ""),
            Self::Undo => ("undo", "Undo", "Ctrl+Z"),
            Self::Redo => ("redo", "Redo", "Ctrl+Shift+Z"),
            Self::StepBack => ("step_back", "Previous frame", "Left"),
            Self::StepForward => ("step_forward", "Next frame", "Right"),
            Self::GoToStart => ("go_to_start", "Go to start", "Home"),
            Self::GoToEnd => ("go_to_end", "Go to end", "End"),
        }
    }

    pub fn label(self) -> &'static str {
        self.info().1
    }

    fn default_shortcut(self) -> Option<Shortcut> {
        Shortcut::parse(self.info().2)
    }

    /// Second usual key, active while the action has its default shortcut.
    fn alias(self) -> Option<Shortcut> {
        match self {
            Self::Delete => Shortcut::parse("Backspace"),
            Self::Redo => Shortcut::parse("Ctrl+Y"),
            _ => None,
        }
    }

    pub fn is_global(self) -> bool {
        self == Self::ToggleRecording
    }

    /// Only works in the editor, and never while typing in a field.
    pub fn is_editing(self) -> bool {
        GROUPS[2].1.contains(&self)
    }

    /// Whether holding the key down repeats the action.
    fn repeats(self) -> bool {
        use Action::*;
        matches!(self, Undo | Redo | StepBack | StepForward)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    ctrl: bool,
    shift: bool,
    alt: bool,
    key: Key,
}

impl Shortcut {
    pub fn new(m: Modifiers, key: Key) -> Self {
        Self {
            ctrl: m.ctrl || m.command,
            shift: m.shift,
            alt: m.alt,
            key,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('+').rev();
        let key = Key::from_name(parts.next()?)?;
        let mut out = Self::new(Modifiers::NONE, key);
        for part in parts {
            match part {
                "Ctrl" => out.ctrl = true,
                "Shift" => out.shift = true,
                "Alt" => out.alt = true,
                _ => return None,
            }
        }
        Some(out)
    }

    /// Text for the settings file, which [`Self::parse`] reads back.
    fn stored(self) -> String {
        self.modifiers() + self.key.name()
    }

    fn modifiers(self) -> String {
        [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")]
            .iter()
            .filter_map(|(on, name)| on.then_some(*name))
            .collect()
    }

    fn is_function_key(self) -> bool {
        self.key.name().strip_prefix('F').is_some_and(|n| !n.is_empty())
    }

    /// Whether the key alone would type text or move a cursor.
    fn types_text(self) -> bool {
        !self.ctrl && !self.alt && !self.is_function_key()
    }

    /// Why this can't be the shortcut of `action`.
    pub fn problem(self, action: Action) -> Option<&'static str> {
        if matches!(self.key, Key::Escape | Key::Tab | Key::Enter) {
            return Some("Escape, Tab and Enter are used by the interface.");
        }
        if action.is_global() {
            if self.types_text() {
                return Some("This one works in every program, so it needs Ctrl, Alt or an F key.");
            }
            if self.virtual_key().is_none() {
                return Some("This key can't be used in other programs. Try a letter or an F key.");
            }
        }
        None
    }

    pub fn hotkey(self) -> Option<HotkeyCombo> {
        Some(HotkeyCombo {
            ctrl: self.ctrl,
            shift: self.shift,
            alt: self.alt,
            vk: self.virtual_key()?,
        })
    }

    fn virtual_key(self) -> Option<u32> {
        let name = self.key.name();
        // Letters and digits have their character code.
        if let [c @ (b'A'..=b'Z' | b'0'..=b'9')] = name.as_bytes() {
            return Some(u32::from(*c));
        }
        if self.is_function_key() {
            let n: u32 = name[1..].parse().ok()?;
            return (n <= 24).then_some(0x6F + n);
        }
        Some(match self.key {
            Key::Space => 0x20,
            Key::PageUp => 0x21,
            Key::PageDown => 0x22,
            Key::End => 0x23,
            Key::Home => 0x24,
            Key::ArrowLeft => 0x25,
            Key::ArrowUp => 0x26,
            Key::ArrowRight => 0x27,
            Key::ArrowDown => 0x28,
            Key::Insert => 0x2D,
            Key::Delete => 0x2E,
            _ => return None,
        })
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
        f.write_str(&self.modifiers())?;
        f.write_str(match self.key {
            ArrowDown | ArrowLeft | ArrowRight | ArrowUp => self.key.name(),
            _ => self.key.symbol_or_name(),
        })
    }
}

/// Only what differs from the defaults, by action name; empty text means no shortcut.
/// Entries that can't be read are ignored, so a bad line never costs the other settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shortcuts(BTreeMap<String, String>);

impl Shortcuts {
    pub fn get(&self, action: Action) -> Option<Shortcut> {
        match self.0.get(action.info().0).map(String::as_str) {
            Some("") => None,
            Some(text) => Shortcut::parse(text)
                .filter(|s| s.problem(action).is_none())
                .or_else(|| action.default_shortcut()),
            None => action.default_shortcut(),
        }
    }

    pub fn is_default(&self, action: Action) -> bool {
        self.get(action) == action.default_shortcut()
    }

    /// Gives `shortcut` to `action` alone; any action that had it loses it.
    pub fn set(&mut self, action: Action, shortcut: Option<Shortcut>) {
        if let Some(other) = shortcut.and_then(|s| self.owner(s)).filter(|o| *o != action) {
            self.store(other, None);
        }
        self.store(action, shortcut);
    }

    fn store(&mut self, action: Action, shortcut: Option<Shortcut>) {
        let name = action.info().0;
        if shortcut == action.default_shortcut() {
            self.0.remove(name);
        } else {
            let text = shortcut.map(Shortcut::stored).unwrap_or_default();
            self.0.insert(name.into(), text);
        }
    }

    pub fn reset(&mut self, action: Action) {
        self.set(action, action.default_shortcut());
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    pub fn all_default(&self) -> bool {
        all_actions().all(|a| self.is_default(a))
    }

    /// Action shown in the options with this shortcut.
    pub fn owner(&self, shortcut: Shortcut) -> Option<Action> {
        all_actions().find(|a| self.get(*a) == Some(shortcut))
    }

    fn action_for(&self, shortcut: Shortcut) -> Option<Action> {
        self.owner(shortcut).or_else(|| {
            all_actions().find(|a| self.is_default(*a) && a.alias() == Some(shortcut))
        })
    }

    /// Takes the pressed shortcuts that `allowed` accepts out of the input.
    pub fn take_pressed(
        &self,
        ctx: &egui::Context,
        allowed: impl Fn(Action) -> bool,
    ) -> Vec<Action> {
        let typing = ctx.wants_keyboard_input();
        let mut pressed = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                let shortcut = Shortcut::new(*modifiers, *key);
                let Some(action) = self.action_for(shortcut).filter(|a| allowed(*a)) else {
                    return true;
                };
                if typing && (action.is_editing() || shortcut.types_text()) {
                    return true;
                }
                if !repeat || action.repeats() {
                    pressed.push(action);
                }
                false
            });
        });
        pressed
    }

    /// Tooltip text followed by the shortcut, if there is one.
    pub fn hint(&self, text: &str, action: Action) -> String {
        match self.get(action) {
            Some(s) => format!("{text} ({s})"),
            None => text.into(),
        }
    }

    pub fn text(&self, action: Action) -> String {
        self.get(action).map(|s| s.to_string()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Shortcut {
        Shortcut::parse(text).unwrap()
    }

    #[test]
    fn defaults_are_valid_and_unique() {
        let none = Shortcuts::default();
        for action in all_actions() {
            let (_, _, text) = action.info();
            let Some(s) = action.default_shortcut() else {
                assert_eq!(text, "", "{action:?}");
                continue;
            };
            assert_eq!(s.stored(), text);
            assert_eq!(s.problem(action), None);
            assert_eq!(none.owner(s), Some(action), "{text} is used twice");
        }
    }

    #[test]
    fn changes_are_exclusive_and_survive_a_round_trip() {
        let mut s = Shortcuts::default();
        s.set(Action::Split, Some(key("Ctrl+S")));
        assert_eq!(s.get(Action::Save), None);
        s.set(Action::Redo, Some(key("F4")));
        assert_eq!(s.action_for(key("Ctrl+Y")), None, "alias goes with the default");
        assert_eq!(s.action_for(key("Backspace")), Some(Action::Delete));

        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(json, r#"{"redo":"F4","save":"","split":"Ctrl+S"}"#);
        assert_eq!(serde_json::from_str::<Shortcuts>(&json).unwrap(), s);

        s.reset(Action::Save);
        assert_eq!(s.get(Action::Split), None, "the default is taken back");
        s.reset_all();
        assert!(s.all_default());
    }

    #[test]
    fn unreadable_entries_fall_back_to_the_default() {
        let s: Shortcuts =
            serde_json::from_str(r#"{"split":"Hyper+?!","record":"R","unknown":"Q"}"#).unwrap();
        assert!(s.all_default());
    }

    #[test]
    fn global_shortcuts_need_a_safe_key() {
        let record = Action::ToggleRecording;
        for bad in ["R", "Shift+R", "Ctrl+Comma", "Space"] {
            assert!(key(bad).problem(record).is_some(), "{bad}");
        }
        for (good, vk) in [("F9", 0x78), ("Ctrl+R", 0x52), ("Alt+1", 0x31), ("F24", 0x87)] {
            assert_eq!(key(good).problem(record), None, "{good}");
            assert_eq!(key(good).hotkey().unwrap().vk, vk, "{good}");
        }
    }
}
