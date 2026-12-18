//! ~/.config/herdr-app/keys.json: string or object actions, reloaded live.
//!
//! ```json
//! {
//!   "global":   { "ctrl-shift-t": "tab.new", "ctrl-1": "tab.select:1" },
//!   "terminal": { "ctrl-left": "send:\u001bb", "ctrl-shift-t": "terminal" },
//!   "layout:terminals": { "ctrl-]": "space.next" },
//!   "mod:editor": { "ctrl-s": "editor.save" }
//! }
//! ```
//!
//! An action is a command (`pane.split:right`: the value fills its first
//! argument), an object (`{"command":"layout.resize","args":{"id":"sidebar","px":240}}`),
//! `send:<text>` (types into the focused terminal),
//! `<mod>.<command>` (delivered to that mod's `nextCommand()`), or `terminal`
//! (the program gets the key: the binding is switched off where this section
//! applies).

use gpui::{App, KeyBinding, KeyBindingContextPredicate, NoAction};
use std::rc::Rc;
use herdr_shell::action::ShellAction;
use std::collections::BTreeMap;

/// The reserved shortcut that restores the default layout and keys.
pub const ESCAPE_HATCH: &str = "ctrl-alt-shift-escape";

/// The shipped keys: prefix-free; plain ctrl+letter always stays with the
/// program. Herdr uses ctrl+shift (defaults/keys.json), or cmd on macOS
/// (defaults/keys.macos.json, with Mac terminal editing keys).
#[cfg(not(target_os = "macos"))]
pub const DEFAULTS: &str = include_str!("../defaults/keys.json");
#[cfg(target_os = "macos")]
pub const DEFAULTS: &str = include_str!("../defaults/keys.macos.json");

// Exact originals from release tags, deduplicated across v0.1.4–v0.1.15.
// Keep these when defaults change: only untouched shipped files may migrate.
#[cfg(any(not(target_os = "macos"), test))]
const SHIPPED_KEYS: &[&str] = &[
    include_str!("keys/shipped/v0.1.4-keys.json"),
    include_str!("keys/shipped/v0.1.5-keys.json"),
    include_str!("keys/shipped/v0.1.12-keys.json"),
];
#[cfg(any(target_os = "macos", test))]
const SHIPPED_MACOS_KEYS: &[&str] = &[
    include_str!("keys/shipped/v0.1.4-keys.macos.json"),
    include_str!("keys/shipped/v0.1.5-keys.macos.json"),
    include_str!("keys/shipped/v0.1.15-keys.macos.json"),
];

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Binding {
    String(String),
    Object(serde_json::Map<String, serde_json::Value>),
}

type Sections = BTreeMap<String, BTreeMap<String, Binding>>;

/// Kept separate from string actions so colon payloads always stay literal.
#[derive(Clone, PartialEq, gpui::Action, serde::Deserialize)]
#[action(no_json)]
pub struct CommandBinding {
    pub value: serde_json::Map<String, serde_json::Value>,
}

impl CommandBinding {
    pub fn command(&self) -> Result<(String, serde_json::Value), String> {
        use serde_json::{Value, json};
        if let Some(key) = self.value.keys().find(|k| !matches!(k.as_str(), "command" | "args")) {
            return Err(format!("unknown key binding field {key:?}; use command and args"));
        }
        let name = self.value.get("command").and_then(Value::as_str)
            .ok_or("key binding command must be a string")?;
        let name = current(name);
        let command = crate::commands::find(&name).ok_or_else(|| format!("unknown key binding command {name:?}"))?;
        let args = self.value.get("args").cloned().unwrap_or_else(|| json!({}));
        if !args.is_object() {
            return Err(format!("{name}: key binding args must be an object"));
        }
        crate::commands::validate_args(command, &args)?;
        Ok((name, args))
    }
}

fn defaults() -> Sections {
    serde_json::from_str(DEFAULTS).expect("defaults/keys.json is valid")
}

/// Every binding as `(section, keys, action)`, for the keybind help.
pub fn listing() -> Vec<(String, String, String)> {
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    let sections: Sections = serde_json::from_str(&text).unwrap_or_else(|_| defaults());
    let mut out = Vec::new();
    for (s, keys) in sections {
        for (k, a) in keys {
            match a {
                Binding::String(a) => {
                    let a = current(&a);
                    if !gone_mod(&a) {
                        out.push((s.clone(), k, a));
                    }
                }
                Binding::Object(a) => out.push((s.clone(), k, serde_json::Value::Object(a).to_string())),
            }
        }
    }
    out.push(("global".into(), ESCAPE_HATCH.into(), "app.reset".into()));
    out
}

/// Display a binding using the native platform's modifier labels.
pub fn shortcut_label(binding: &str) -> String {
    let mac = cfg!(target_os = "macos");
    let os = if mac {
        gpui::OperatingSystem::Mac
    } else if cfg!(target_os = "windows") {
        gpui::OperatingSystem::Windows
    } else {
        gpui::OperatingSystem::Linux
    };
    let separator = if mac { "" } else { " " };
    let [ctrl, alt, shift, platform, function] = if mac {
        ["⌃", "⌥", "⇧", "⌘", "Fn"]
    } else {
        ["Ctrl", "Alt", "⇧", "Super", "Fn"]
    };
    binding.split_whitespace().map(|stroke| {
        let Ok(gpui::Keystroke { modifiers, key, .. }) = gpui::Keystroke::parse_with_os(stroke, os) else {
            return stroke.to_owned();
        };
        let label: String = match key.as_str() {
            "control" => ctrl.into(),
            "alt" => alt.into(),
            "shift" => shift.into(),
            "platform" => platform.into(),
            "function" => function.into(),
            "escape" => "Esc".into(),
            "pageup" => "Page Up".into(),
            "pagedown" => "Page Down".into(),
            _ => {
                let mut chars = key.chars();
                chars.next().into_iter().flat_map(char::to_uppercase).chain(chars).collect()
            }
        };
        [
            modifiers.control.then_some(ctrl),
            modifiers.alt.then_some(alt),
            modifiers.shift.then_some(shift),
            modifiers.platform.then_some(platform),
            modifiers.function.then_some(function),
            Some(label.as_str()),
        ].into_iter().flatten().collect::<Vec<_>>().join(separator)
    }).collect::<Vec<_>>().join(", ")
}

pub fn path() -> std::path::PathBuf {
    crate::mods::app_dir().join("keys.json")
}

/// The GPUI key tab a section applies in. `global` is the window itself,
/// not "no tab": GPUI ranks a binding without one above every other, so
/// it would beat `layout:` (same depth, added earlier) and only lose to
/// `terminal` and `mod:` by order.
fn tab(section: &str) -> Result<KeyBindingContextPredicate, String> {
    use KeyBindingContextPredicate::{Equal, Identifier};
    match section {
        "global" => Ok(Identifier("Herdr".into())),
        "terminal" => Ok(Identifier("Terminal".into())),
        s => match (s.strip_prefix("mod:"), s.strip_prefix("layout:")) {
            (Some(p), _) if !p.is_empty() => Ok(Equal("mod".into(), p.to_owned().into())),
            // While layouts/<name>.json is shown (the window's tab says which).
            (_, Some(l)) if !l.is_empty() => Ok(Equal("layout".into(), l.to_owned().into())),
            _ => Err(format!("unknown section {s:?}: use \"global\", \"terminal\", \"layout:<name>\" or \"mod:<name>\"")),
        },
    }
}

/// 0.1.0's words in a keys.json from then (installed once, so still theirs):
/// projects became spaces, contexts tabs, the start popup the new tab.
pub(crate) fn current(action: &str) -> String {
    if action == "mod.open:start" {
        return "tab.new".into();
    }
    let command = |a: &str| crate::commands::find(a.split_once(':').map_or(a, |(n, _)| n)).is_some();
    for (old, new) in [("project.", "space."), ("context.", "tab.")] {
        if let Some(rest) = action.strip_prefix(old) {
            let renamed = format!("{new}{rest}");
            // Only a command that was renamed: a mod named `project` keeps its own.
            if command(&renamed) && !command(action) {
                return renamed;
            }
        }
    }
    action.to_owned()
}

/// A mod's command whose mod is gone (0.1.x's `ribbon.next`): bound to nothing.
fn gone_mod(action: &str) -> bool {
    let name = action.split_once(':').map_or(action, |(n, _)| n);
    crate::commands::find(name).is_none()
        && name.split_once('.').is_some_and(|(m, _)| !m.starts_with("frame-") && !crate::mods::mods_dir().join(m).is_dir())
}

fn valid_action(action: &str) -> bool {
    let name = action.split_once(':').map_or(action, |(n, _)| n);
    crate::commands::find(name).is_some()
        || action == "terminal"
        || action.starts_with("send:")
        || name.split_once('.').is_some_and(|(m, c)| !m.is_empty() && !c.is_empty())
}

/// Reads keys.json, installing or updating untouched defaults, or says what's wrong.
pub fn load(cx: &App) -> Result<Vec<KeyBinding>, String> {
    #[cfg(not(target_os = "macos"))]
    let originals = SHIPPED_KEYS;
    #[cfg(target_os = "macos")]
    let originals = SHIPPED_MACOS_KEYS;
    parse(&load_text(&path(), DEFAULTS, originals)?, cx)
}

fn load_text(path: &std::path::Path, defaults: &str, originals: &[&str]) -> Result<String, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::write(path, defaults).map_err(|e| e.to_string())?;
            return Ok(defaults.to_owned());
        }
        Err(e) => return Err(e.to_string()),
    };
    if text != defaults && originals.contains(&text.as_str()) {
        std::fs::write(path, defaults).map_err(|e| e.to_string())?;
        return Ok(defaults.to_owned());
    }
    Ok(text)
}

pub fn parse(text: &str, cx: &App) -> Result<Vec<KeyBinding>, String> {
    let sections: Sections = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut problems = Vec::new();
    for (section, keys) in &sections {
        let predicate = match tab(section) {
            Ok(c) => Some(Rc::new(c)),
            Err(e) => {
                problems.push(e);
                continue;
            }
        };
        for (keys, action) in keys {
            let string = match action {
                Binding::String(action) => Some(current(action)),
                Binding::Object(_) => None,
            };
            if let Some(action) = &string {
                if gone_mod(action) {
                    continue;
                }
                if !valid_action(action) {
                    problems.push(format!("{section}.{keys}: unknown action {action:?}"));
                    continue;
                }
            }
            if keys == ESCAPE_HATCH {
                problems.push(format!("{ESCAPE_HATCH} is reserved for resetting Herdr"));
                continue;
            }
            let action: Box<dyn gpui::Action> = if let Binding::Object(value) = action {
                Box::new(CommandBinding { value: value.clone() })
            } else if string.as_deref() == Some("terminal") {
                // Off where this section applies; globally, simply not bound.
                if section == "global" {
                    continue;
                }
                Box::new(NoAction)
            } else {
                let action = string.as_ref().expect("string binding");
                #[cfg(target_os = "macos")]
                let native = crate::macos::action(action);
                #[cfg(not(target_os = "macos"))]
                let native: Option<Box<dyn gpui::Action>> = None;
                native.unwrap_or_else(|| Box::new(ShellAction::new(action.clone())))
            };
            let binding = KeyBinding::load_with_dummy_mapper(keys, action, predicate.clone(), false, None, cx.platform_info().os);
            match binding {
                Ok(b) => out.push(b),
                Err(e) => problems.push(format!("{section}.{keys}: {e}")),
            }
        }
    }
    if problems.is_empty() { Ok(out) } else { Err(problems.join("; ")) }
}

/// The UI kit's own keys (text editing in inputs, lists): bound at its init,
/// kept across every reload of keys.json.
struct KitKeys(Vec<KeyBinding>);
impl gpui::Global for KitKeys {}

/// Restores kit bindings, installs user bindings, then adds reserved bindings.
pub fn install(bindings: Vec<KeyBinding>, cx: &mut App) {
    if !cx.has_global::<KitKeys>() {
        let kit = cx.key_bindings().borrow().bindings().cloned().collect();
        cx.set_global(KitKeys(kit));
    }
    let kit = cx.global::<KitKeys>().0.clone();
    let (taps, bindings) = bindings.into_iter().partition(|b| double_tap_key(b).is_some());
    install_double_taps(taps, cx);
    cx.clear_key_bindings();
    cx.bind_keys(kit);
    cx.bind_keys(bindings);
    cx.bind_keys([
        KeyBinding::new(ESCAPE_HATCH, ShellAction::new("app.reset"), None),
        KeyBinding::new("escape", ShellAction::new("overlay.close"), Some("Overlay")),
    ]);
    // The menu bar shows the keys it finds when it's built.
    #[cfg(target_os = "macos")]
    crate::macos::refresh_menus(cx);
}

/// The longest time between the two taps of a double tap, as in IntelliJ.
pub const DOUBLE_TAP: std::time::Duration = std::time::Duration::from_millis(300);

/// The names GPUI gives a modifier key that is pressed and released alone.
const MODIFIER_KEYS: [&str; 5] = ["shift", "control", "alt", "platform", "function"];

/// A double tap of one modifier key alone, such as `"shift shift"`.
/// GPUI sends a bare `shift` keystroke when Shift is released with no other
/// key and no other modifier pressed since it went down.
fn double_tap_key(binding: &KeyBinding) -> Option<&str> {
    match binding.keystrokes() {
        [a, b] if a.inner() == b.inner()
            && a.inner().modifiers == gpui::Modifiers::none()
            && MODIFIER_KEYS.contains(&a.inner().key.as_str()) => Some(a.inner().key.as_str()),
        _ => None,
    }
}

fn modifier_held(modifiers: gpui::Modifiers, key: &str) -> bool {
    match key {
        "shift" => modifiers.shift,
        "control" => modifiers.control,
        "alt" => modifiers.alt,
        "platform" => modifiers.platform,
        "function" => modifiers.function,
        _ => false,
    }
}

/// Double tap bindings stay out of the GPUI keymap. As a two-stroke binding,
/// the first tap would wait there for 1 s, and its key release would not
/// reach `on_modifiers_changed` listeners.
#[derive(Default)]
struct DoubleTaps {
    bindings: Vec<KeyBinding>,
    /// The last lone tap: its key, its window and when it happened.
    last: Option<(String, gpui::WindowId, std::time::Instant)>,
    /// The modifiers held during the last click. Their release is not a tap.
    clicked: gpui::Modifiers,
    _interceptor: Option<gpui::Subscription>,
}
impl gpui::Global for DoubleTaps {}

fn install_double_taps(bindings: Vec<KeyBinding>, cx: &mut App) {
    if !cx.has_global::<DoubleTaps>() {
        let interceptor = cx.intercept_keystrokes(double_tap_keystroke);
        cx.set_global(DoubleTaps { _interceptor: Some(interceptor), ..Default::default() });
    }
    let taps = cx.global_mut::<DoubleTaps>();
    taps.bindings = bindings;
    taps.last = None;
}

/// A mouse press between two taps ends the double tap. A modifier held
/// during the press (shift-click) makes its release no tap.
pub fn mouse_down(modifiers: gpui::Modifiers, cx: &mut App) {
    if cx.has_global::<DoubleTaps>() {
        let taps = cx.global_mut::<DoubleTaps>();
        taps.last = None;
        taps.clicked = modifiers;
    }
}

fn double_tap_keystroke(event: &gpui::KeystrokeEvent, window: &mut gpui::Window, cx: &mut App) {
    let now = cx.background_executor().now();
    let id = window.window_handle().window_id();
    let stroke = &event.keystroke;
    let taps = cx.global_mut::<DoubleTaps>();
    let lone = stroke.modifiers == gpui::Modifiers::none() && MODIFIER_KEYS.contains(&stroke.key.as_str());
    let clicked = std::mem::take(&mut taps.clicked);
    if !lone || modifier_held(clicked, &stroke.key) {
        taps.last = None;
        return;
    }
    let second = taps.last.take().is_some_and(|(key, window, at)| {
        key == stroke.key && window == id && now.saturating_duration_since(at) <= DOUBLE_TAP
    });
    if !second {
        taps.last = Some((stroke.key.clone(), id, now));
        return;
    }
    // As in the keymap, the most specific section wins, and the later binding wins a tie.
    let action = taps.bindings.iter()
        .filter(|b| double_tap_key(b) == Some(stroke.key.as_str()))
        .filter_map(|b| Some((b.predicate().map_or(Some(0), |p| p.depth_of(&event.context_stack))?, b)))
        .max_by_key(|(depth, _)| *depth)
        .map(|(_, b)| b.action().boxed_clone());
    // `"terminal"` in a section switches the double tap off there.
    if let Some(action) = action.filter(|a| !a.as_any().is::<NoAction>()) {
        window.dispatch_action(action, cx);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn shortcut_labels_follow_the_key_grammar() {
        use super::shortcut_label;
        for (keys, linux, mac) in [
            ("ctrl-shift-t", "Ctrl ⇧ T", "⌃⇧T"),
            ("sHiFt-cTrL->", "Ctrl ⇧ >", "⌃⇧>"),
            ("ctrl->", "Ctrl >", "⌃>"),
            ("ctrl-a->ä", "Ctrl A", "⌃A"),
            ("ctrl--", "Ctrl -", "⌃-"),
            ("-", "-", "-"),
            ("f2", "F2", "F2"),
            ("ctrl-shift", "Ctrl ⇧", "⌃⇧"),
            ("shift-ctrl", "Ctrl ⇧", "⌃⇧"),
            ("cmd-alt-shift-ctrl-fn", "Ctrl Alt Super Fn ⇧", "⌃⌥⌘Fn⇧"),
            ("secondary-T f2 ctrl--", "Ctrl ⇧ T, F2, Ctrl -", "⇧⌘T, F2, ⌃-"),
            ("ctrl-a", "Ctrl A", "⌃A"),
            ("ctrl a", "Ctrl, A", "⌃, A"),
            ("shift-a", "⇧ A", "⇧A"),
            ("shift a", "⇧, A", "⇧, A"),
            ("shift-pageup win-]", "⇧ Page Up, Super ]", "⇧Page Up, ⌘]"),
            ("   ", "", ""),
        ] {
            assert_eq!(shortcut_label(keys), if cfg!(target_os = "macos") { mac } else { linux }, "{keys}");
        }
    }

    #[test]
    fn only_byte_identical_shipped_keys_are_upgraded() {
        let dir = std::env::temp_dir().join(format!("herdr-keys-migration-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keys.json");
        for (defaults, originals) in [
            (include_str!("../defaults/keys.json"), super::SHIPPED_KEYS),
            (include_str!("../defaults/keys.macos.json"), super::SHIPPED_MACOS_KEYS),
        ] {
            for original in originals {
                std::fs::write(&path, original).unwrap();
                assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
                assert_eq!(std::fs::read_to_string(&path).unwrap(), defaults);

                // Even a whitespace-only edit is personal, not an untouched original.
                for edited in [format!("{original}\n"), original.replace("tab.new", "pane.zoom")] {
                    std::fs::write(&path, &edited).unwrap();
                    assert_eq!(super::load_text(&path, defaults, originals).unwrap(), edited);
                    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
                }
            }
            std::fs::write(&path, defaults).unwrap();
            assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(super::load_text(&path, defaults, originals).unwrap(), defaults);
            assert_eq!(std::fs::read_to_string(&path).unwrap(), defaults);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn keys_from_0_1_0_mean_the_same_now() {
        assert_eq!(super::current("project.select:2"), "space.select:2");
        assert_eq!(super::current("context.new"), "tab.new");
        assert_eq!(super::current("mod.open:start"), "tab.new");
        assert_eq!(super::current("pane.zoom"), "pane.zoom");
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn mac_shifted_punctuation_matches_existing_keys_files(cx: &mut gpui::TestAppContext) {
        use gpui::{KeybindingKeystroke, Keystroke, OperatingSystem};
        let bindings = cx.read(|cx| super::parse(include_str!("../defaults/keys.macos.json"), cx)).unwrap();
        for (base, shifted) in [("]", "}"), ("[", "{")] {
            let event = Keystroke {
                unshifted_key: Some(base.into()),
                ..Keystroke::parse_with_os(&format!("cmd-{shifted}"), OperatingSystem::Mac).unwrap()
            };
            assert!(bindings.iter().any(|binding| binding.match_keystrokes(&[event.clone()]) == Some(false)));
        }
        // Layout-derived aliases, not a US punctuation lookup table.
        for (base, shifted) in [("=", "+"), ("-", "_"), ("ö", "Ö"), ("č", "Č"), ("7", "/")] {
            let event = Keystroke {
                unshifted_key: Some(base.into()),
                ..Keystroke::parse_with_os(&format!("cmd-{shifted}"), OperatingSystem::Mac).unwrap()
            };
            for keys in [format!("cmd-shift-{base}"), format!("cmd-{shifted}")] {
                let target = KeybindingKeystroke::from_keystroke(Keystroke::parse_with_os(&keys, OperatingSystem::Mac).unwrap());
                assert!(event.should_match(&target), "{keys}");
            }
        }
        assert!(Keystroke::parse("cmd-shift-]").unwrap().unshifted_key.is_none());
        assert!(Keystroke::default().unshifted_key.is_none());
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn linux_help_binding_matches_shifted_slash(cx: &mut gpui::TestAppContext) {
        // Linux reports Ctrl+Shift+/ as Ctrl+? without the Shift modifier.
        let event = gpui::Keystroke::parse("ctrl-?").unwrap();
        let defaults: serde_json::Value = serde_json::from_str(super::DEFAULTS).unwrap();
        let help = defaults["global"].as_object().unwrap().iter()
            .filter(|(_, action)| action.as_str() == Some("app.help"))
            .map(|(keys, action)| (keys.clone(), action.clone()))
            .collect::<serde_json::Map<_, _>>();
        let bindings = cx.read(|cx| super::parse(&serde_json::json!({ "global": help }).to_string(), cx)).unwrap();
        assert!(bindings.iter().any(|binding| binding.match_keystrokes(&[event.clone()]) == Some(false)));
    }

    #[gpui::test]
    fn object_bindings_pass_named_typed_arguments(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for (name, args) in [
            ("layout.resize", json!({"id":"sidebar", "px":240})),
            ("tab.new", json!({"mod":"editor", "props":{"enabled":true, "items":[1,null,"a:b"]}})),
            ("app.help", json!({})),
        ] {
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":{"command":name,"args":args}}}).to_string(), cx)).unwrap();
            assert_eq!(bindings.len(), 1);
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            assert_eq!(action.command().unwrap(), (name.into(), args));
        }
        let bindings = cx.read(|cx| super::parse(r#"{"global":{"f6":{"command":"app.help"}}}"#, cx)).unwrap();
        let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
        assert_eq!(action.command().unwrap(), ("app.help".into(), json!({})));
    }

    #[cfg(target_os = "macos")]
    #[gpui::test]
    fn object_bindings_resolve_native_app_actions_after_validation(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for name in ["app.quit", "app.hide", "app.hide_others", "app.show_all", "app.settings"] {
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":{"command":name}}}).to_string(), cx)).unwrap();
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            let (command, args) = action.command().unwrap();
            assert_eq!(args, json!({}));
            let native = crate::macos::action(&command).unwrap();
            let expected = crate::macos::action(name).unwrap();
            assert!(native.partial_eq(expected.as_ref()));
            let bad = super::CommandBinding { value: json!({"command":name,"args":{"typo":true}}).as_object().unwrap().clone() };
            assert!(bad.command().is_err());
        }
    }

    #[gpui::test]
    fn bad_object_bindings_stay_bound_for_error_toasts(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for value in [
            json!({}), json!({"command":3}), json!({"command":"unknown"}),
            json!({"command":"space.new:{work}"}),
            json!({"command":"app.help","extra":true}),
            json!({"command":"app.help","args":null}),
            json!({"command":"app.help","args":[]}),
            json!({"command":"app.help","args":"{}"}),
            json!({"command":"layout.resize","args":{"typo":240}}),
            json!({"command":"layout.resize","args":{"id":123,"px":240}}),
        ] {
            let bindings = cx.read(|cx| super::parse(&json!({"terminal":{"f6":value}}).to_string(), cx)).unwrap();
            assert_eq!(bindings.len(), 1, "{value}");
            assert_eq!(bindings[0].match_keystrokes(&[gpui::Keystroke::parse("f6").unwrap()]), Some(false));
            let action = bindings[0].action().as_any().downcast_ref::<super::CommandBinding>().unwrap();
            assert!(action.command().is_err(), "{value}");
        }
    }

    #[gpui::test]
    fn colon_payloads_stay_literal_including_valid_and_invalid_json(cx: &mut gpui::TestAppContext) {
        use serde_json::json;
        for value in ["{work}", "{}", "{", "  {bad}", r#"{"name":"work"}"#,
            r#"{"name":"work",}"#, r#"{"name":"work"} trailing"#,
            "hello:world", "", "3", "-1", "true", "null", "[]", "[broken", r#""name""#] {
            let action = format!("space.new:{value}");
            let bindings = cx.read(|cx| super::parse(&json!({"global":{"f6":action}}).to_string(), cx)).unwrap();
            let bound = bindings[0].action().as_any().downcast_ref::<herdr_shell::action::ShellAction>().unwrap();
            assert_eq!(bound.id(), action);
            let (name, payload) = bound.id().split_once(':').unwrap();
            assert_eq!(crate::commands::shorthand(crate::commands::find(name).unwrap(), payload), json!({"name":value}));
        }
        assert_eq!(crate::commands::shorthand(crate::commands::find("tab.select").unwrap(), "3"), json!({"index":3}));
    }

    #[gpui::test]
    fn shipped_keys_load(cx: &mut gpui::TestAppContext) {
        for keys in [include_str!("../defaults/keys.json"), include_str!("../defaults/keys.macos.json")] {
            assert_eq!(cx.read(|cx| super::parse(keys, cx)).err(), None);
        }
    }

    #[gpui::test]
    fn keys_parse_uses_dummy_mapper_even_when_platform_mapper_rewrites_shifted_keys(
        cx: &mut gpui::TestAppContext,
    ) {
        // Simulates WindowsKeyboardMapper rewriting `ctrl-shift-/` -> `ctrl-?`.
        let bindings = cx.update(|cx| {
            cx.set_key_equivalent_mapper(|mut keystroke, _use_key_equivalents| {
                if keystroke.modifiers.shift && keystroke.key == "/" {
                    keystroke.modifiers.shift = false;
                    keystroke.key = "?".into();
                }
                gpui::KeybindingKeystroke::from_keystroke(keystroke)
            });
            // Sanity check: KeyBinding::load WOULD rewrite ctrl-shift-/ under this mapper.
            let mapped = gpui::KeyBinding::load(
                "ctrl-shift-/",
                Box::new(gpui::NoAction),
                None,
                false,
                None,
                cx,
            )
            .unwrap();
            assert_eq!(mapped.keystrokes()[0].inner().key, "?");
            assert!(!mapped.keystrokes()[0].inner().modifiers.shift);

            // Real caller under test: keys::parse must bypass the rewriting mapper.
            super::parse(r#"{"global":{"ctrl-shift-/":"app.help"}}"#, cx).unwrap()
        });
        assert_eq!(bindings.len(), 1);
        let stroke = bindings[0].keystrokes()[0].inner();
        assert_eq!(stroke.key, "/");
        assert!(stroke.modifiers.control);
        assert!(stroke.modifiers.shift);
    }

    struct TapView {
        focus: gpui::FocusHandle,
        hits: std::rc::Rc<std::cell::Cell<usize>>,
    }

    impl gpui::Render for TapView {
        fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
            use gpui::{InteractiveElement as _, ParentElement as _, Styled as _};
            let hits = self.hits.clone();
            // As in the app: the window is `Herdr`, the focused terminal is `Terminal`.
            gpui::div()
                .key_context("Herdr")
                .size_full()
                .on_action(move |a: &herdr_shell::action::ShellAction, _, _| {
                    assert_eq!(a.id(), "app.help");
                    hits.set(hits.get() + 1);
                })
                .capture_any_mouse_down(|ev: &gpui::MouseDownEvent, _, cx| super::mouse_down(ev.modifiers, cx))
                .child(gpui::div().key_context("Terminal").track_focus(&self.focus).size_full())
        }
    }

    fn tap_window<'a>(cx: &'a mut gpui::TestAppContext, keys: &str) -> (&'a mut gpui::VisualTestContext, std::rc::Rc<std::cell::Cell<usize>>) {
        let bindings = cx.read(|cx| super::parse(keys, cx)).unwrap();
        cx.update(|cx| super::install(bindings, cx));
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, cx| TapView { focus: cx.focus_handle(), hits: hits.clone() });
        let focus = cx.update(|_, cx| view.read(cx).focus.clone());
        cx.update(|window, cx| {
            window.focus(&focus, cx);
            window.activate_window();
        });
        (cx, hits)
    }

    #[gpui::test]
    fn a_quick_double_shift_runs_its_binding(cx: &mut gpui::TestAppContext) {
        use gpui::{Modifiers, MouseButton, point, px};
        use std::time::Duration;
        let (cx, hits) = tap_window(cx, r#"{"global":{"shift shift":"app.help"}}"#);
        let tap = |cx: &mut gpui::VisualTestContext| {
            cx.simulate_modifiers_change(Modifiers::shift());
            cx.simulate_modifiers_change(Modifiers::none());
        };
        let wait = |cx: &mut gpui::VisualTestContext, ms: u64| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.run_until_parked();
        };

        // Two quick taps, also with a terminal focused. The first tap waits for nothing.
        tap(cx);
        cx.update(|window, _| assert!(!window.has_pending_keystrokes()));
        wait(cx, 100);
        tap(cx);
        assert_eq!(hits.get(), 1);

        // Too slow. The late tap counts as a new first tap.
        wait(cx, 1000);
        tap(cx);
        wait(cx, 400);
        tap(cx);
        assert_eq!(hits.get(), 1);
        wait(cx, 100);
        tap(cx);
        assert_eq!(hits.get(), 2);

        // Capitals: Shift held with a letter is no tap.
        wait(cx, 1000);
        for _ in 0..2 {
            cx.simulate_modifiers_change(Modifiers::shift());
            cx.simulate_keystrokes("shift-a");
            cx.simulate_modifiers_change(Modifiers::none());
        }
        // A key between the taps.
        tap(cx);
        cx.simulate_keystrokes("a");
        tap(cx);
        // Another modifier held with Shift.
        wait(cx, 1000);
        for _ in 0..2 {
            cx.simulate_modifiers_change(Modifiers::shift());
            cx.simulate_modifiers_change(Modifiers { shift: true, control: true, ..Default::default() });
            cx.simulate_modifiers_change(Modifiers::none());
        }
        // Shift-click, twice: the Shift release after a click is no tap.
        wait(cx, 1000);
        for _ in 0..2 {
            cx.simulate_modifiers_change(Modifiers::shift());
            cx.simulate_mouse_down(point(px(5.), px(5.)), MouseButton::Left, Modifiers::shift());
            cx.simulate_mouse_up(point(px(5.), px(5.)), MouseButton::Left, Modifiers::shift());
            cx.simulate_modifiers_change(Modifiers::none());
        }
        // A shift-click, then one tap.
        tap(cx);
        // A click between the taps.
        wait(cx, 1000);
        tap(cx);
        cx.simulate_mouse_down(point(px(5.), px(5.)), MouseButton::Left, Modifiers::none());
        tap(cx);
        // Control then Shift.
        wait(cx, 1000);
        cx.simulate_modifiers_change(Modifiers::control());
        cx.simulate_modifiers_change(Modifiers::none());
        tap(cx);
        assert_eq!(hits.get(), 2);

        // A clean double tap still works after all that.
        wait(cx, 1000);
        tap(cx);
        tap(cx);
        assert_eq!(hits.get(), 3);
    }

    #[gpui::test]
    fn terminal_switches_a_double_tap_off(cx: &mut gpui::TestAppContext) {
        let (cx, hits) = tap_window(cx, r#"{"global":{"shift shift":"app.help"},"terminal":{"shift shift":"terminal"}}"#);
        for _ in 0..2 {
            cx.simulate_modifiers_change(gpui::Modifiers::shift());
            cx.simulate_modifiers_change(gpui::Modifiers::none());
        }
        assert_eq!(hits.get(), 0);
    }
}
