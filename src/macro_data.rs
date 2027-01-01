use rdev::{Button, EventType, Key};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const FORMAT_VERSION: u32 = 1;
pub const MAX_STEPS: usize = 100_000;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MacroDocument {
    pub format_version: u32,
    pub name: String,
    pub steps: Vec<MacroStep>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MacroStep {
    pub delay_ms: u64,
    pub action: MacroAction,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MacroAction {
    KeyPress { key: String },
    KeyRelease { key: String },
    ButtonPress { button: String },
    ButtonRelease { button: String },
    MouseMove { x: f64, y: f64 },
    Wheel { delta_x: i64, delta_y: i64 },
}

impl MacroDocument {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            name: name.into(),
            steps: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.format_version != FORMAT_VERSION {
            return Err(format!(
                "Versión de macro no compatible: {}",
                self.format_version
            ));
        }
        if self.name.trim().is_empty() || self.name.chars().count() > 120 {
            return Err("El nombre debe tener entre 1 y 120 caracteres.".into());
        }
        if self.steps.len() > MAX_STEPS {
            return Err(format!("La macro supera el límite de {MAX_STEPS} eventos."));
        }
        for step in &self.steps {
            if step.delay_ms > 86_400_000 {
                return Err("Un evento contiene una espera superior a 24 horas.".into());
            }
            action_to_event(&step.action)?;
        }
        Ok(())
    }
}

pub fn event_to_action(event: &EventType) -> Option<MacroAction> {
    match event {
        EventType::KeyPress(key) => Some(MacroAction::KeyPress {
            key: key_name(key)?,
        }),
        EventType::KeyRelease(key) => Some(MacroAction::KeyRelease {
            key: key_name(key)?,
        }),
        EventType::ButtonPress(button) => Some(MacroAction::ButtonPress {
            button: button_name(button)?.to_owned(),
        }),
        EventType::ButtonRelease(button) => Some(MacroAction::ButtonRelease {
            button: button_name(button)?.to_owned(),
        }),
        EventType::MouseMove { x, y } => Some(MacroAction::MouseMove { x: *x, y: *y }),
        EventType::Wheel {
            delta_x, delta_y, ..
        } => Some(MacroAction::Wheel {
            delta_x: *delta_x,
            delta_y: *delta_y,
        }),
    }
}

pub fn action_to_event(action: &MacroAction) -> Result<EventType, String> {
    match action {
        MacroAction::KeyPress { key } => parse_key(key)
            .map(EventType::KeyPress)
            .ok_or_else(|| format!("Tecla no compatible: {key}")),
        MacroAction::KeyRelease { key } => parse_key(key)
            .map(EventType::KeyRelease)
            .ok_or_else(|| format!("Tecla no compatible: {key}")),
        MacroAction::ButtonPress { button } => parse_button(button)
            .map(EventType::ButtonPress)
            .ok_or_else(|| format!("Botón no compatible: {button}")),
        MacroAction::ButtonRelease { button } => parse_button(button)
            .map(EventType::ButtonRelease)
            .ok_or_else(|| format!("Botón no compatible: {button}")),
        MacroAction::MouseMove { x, y }
            if x.is_finite() && y.is_finite() && x.abs() <= 100_000.0 && y.abs() <= 100_000.0 =>
        {
            Ok(EventType::MouseMove { x: *x, y: *y })
        }
        MacroAction::MouseMove { .. } => Err("La posición del puntero no es válida.".into()),
        MacroAction::Wheel {
            delta_x, delta_y, ..
        } => Ok(EventType::Wheel {
            delta_x: *delta_x,
            delta_y: *delta_y,
        }),
    }
}

pub fn event_delay(previous: Option<std::time::SystemTime>, now: std::time::SystemTime) -> u64 {
    previous
        .and_then(|previous| now.duration_since(previous).ok())
        .unwrap_or(Duration::ZERO)
        .as_millis()
        .min(u64::MAX as u128) as u64
}

pub fn is_hotkey(key: &Key, name: &str) -> bool {
    format!("{key:?}") == name
}

fn button_name(button: &Button) -> Option<&'static str> {
    match button {
        Button::Left => Some("Left"),
        Button::Right => Some("Right"),
        Button::Middle => Some("Middle"),
        Button::Unknown(_) => None,
    }
}

fn key_name(key: &Key) -> Option<String> {
    let name = format!("{key:?}");
    parse_key(&name)?;
    Some(name)
}

fn parse_button(button: &str) -> Option<Button> {
    match button {
        "Left" => Some(Button::Left),
        "Right" => Some(Button::Right),
        "Middle" => Some(Button::Middle),
        _ => None,
    }
}

fn parse_key(key: &str) -> Option<Key> {
    Some(match key {
        "Alt" => Key::Alt,
        "AltGr" => Key::AltGr,
        "Backspace" => Key::Backspace,
        "CapsLock" => Key::CapsLock,
        "ControlLeft" => Key::ControlLeft,
        "ControlRight" => Key::ControlRight,
        "Delete" => Key::Delete,
        "DownArrow" => Key::DownArrow,
        "End" => Key::End,
        "Escape" => Key::Escape,
        "F1" => Key::F1,
        "F2" => Key::F2,
        "F3" => Key::F3,
        "F4" => Key::F4,
        "F5" => Key::F5,
        "F6" => Key::F6,
        "F7" => Key::F7,
        "F8" => Key::F8,
        "F9" => Key::F9,
        "F10" => Key::F10,
        "F11" => Key::F11,
        "F12" => Key::F12,
        "Home" => Key::Home,
        "LeftArrow" => Key::LeftArrow,
        "MetaLeft" => Key::MetaLeft,
        "MetaRight" => Key::MetaRight,
        "PageDown" => Key::PageDown,
        "PageUp" => Key::PageUp,
        "Return" => Key::Return,
        "RightArrow" => Key::RightArrow,
        "ShiftLeft" => Key::ShiftLeft,
        "ShiftRight" => Key::ShiftRight,
        "Space" => Key::Space,
        "Tab" => Key::Tab,
        "UpArrow" => Key::UpArrow,
        "PrintScreen" => Key::PrintScreen,
        "ScrollLock" => Key::ScrollLock,
        "Pause" => Key::Pause,
        "Insert" => Key::Insert,
        "NumLock" => Key::NumLock,
        "BackQuote" => Key::BackQuote,
        "Num1" => Key::Num1,
        "Num2" => Key::Num2,
        "Num3" => Key::Num3,
        "Num4" => Key::Num4,
        "Num5" => Key::Num5,
        "Num6" => Key::Num6,
        "Num7" => Key::Num7,
        "Num8" => Key::Num8,
        "Num9" => Key::Num9,
        "Num0" => Key::Num0,
        "Minus" => Key::Minus,
        "Equal" => Key::Equal,
        "KeyQ" => Key::KeyQ,
        "KeyW" => Key::KeyW,
        "KeyE" => Key::KeyE,
        "KeyR" => Key::KeyR,
        "KeyT" => Key::KeyT,
        "KeyY" => Key::KeyY,
        "KeyU" => Key::KeyU,
        "KeyI" => Key::KeyI,
        "KeyO" => Key::KeyO,
        "KeyP" => Key::KeyP,
        "LeftBracket" => Key::LeftBracket,
        "RightBracket" => Key::RightBracket,
        "KeyA" => Key::KeyA,
        "KeyS" => Key::KeyS,
        "KeyD" => Key::KeyD,
        "KeyF" => Key::KeyF,
        "KeyG" => Key::KeyG,
        "KeyH" => Key::KeyH,
        "KeyJ" => Key::KeyJ,
        "KeyK" => Key::KeyK,
        "KeyL" => Key::KeyL,
        "SemiColon" => Key::SemiColon,
        "Quote" => Key::Quote,
        "BackSlash" => Key::BackSlash,
        "IntlBackslash" => Key::IntlBackslash,
        "KeyZ" => Key::KeyZ,
        "KeyX" => Key::KeyX,
        "KeyC" => Key::KeyC,
        "KeyV" => Key::KeyV,
        "KeyB" => Key::KeyB,
        "KeyN" => Key::KeyN,
        "KeyM" => Key::KeyM,
        "Comma" => Key::Comma,
        "Dot" => Key::Dot,
        "Slash" => Key::Slash,
        "KpReturn" => Key::KpReturn,
        "KpMinus" => Key::KpMinus,
        "KpPlus" => Key::KpPlus,
        "KpMultiply" => Key::KpMultiply,
        "KpDivide" => Key::KpDivide,
        "Kp0" => Key::Kp0,
        "Kp1" => Key::Kp1,
        "Kp2" => Key::Kp2,
        "Kp3" => Key::Kp3,
        "Kp4" => Key::Kp4,
        "Kp5" => Key::Kp5,
        "Kp6" => Key::Kp6,
        "Kp7" => Key::Kp7,
        "Kp8" => Key::Kp8,
        "Kp9" => Key::Kp9,
        "KpDelete" => Key::KpDelete,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macro_json_round_trips_input_and_timing() {
        let mut document = MacroDocument::new("Prueba");
        document.steps.push(MacroStep {
            delay_ms: 125,
            action: MacroAction::KeyPress { key: "KeyA".into() },
        });
        document.steps.push(MacroStep {
            delay_ms: 42,
            action: MacroAction::MouseMove { x: 12.5, y: 90.0 },
        });

        let json = serde_json::to_string(&document).unwrap();
        let decoded: MacroDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, document);
        decoded.validate().unwrap();
    }

    #[test]
    fn invalid_macro_names_and_unsupported_keys_are_rejected() {
        let mut document = MacroDocument::new("  ");
        assert!(document.validate().is_err());

        document.name = "Good name".into();
        document.steps.push(MacroStep {
            delay_ms: 0,
            action: MacroAction::KeyPress {
                key: "UnknownKey".into(),
            },
        });
        assert!(document.validate().is_err());
    }

    #[test]
    fn invalid_mouse_coordinates_are_rejected() {
        let action = MacroAction::MouseMove {
            x: f64::NAN,
            y: 10.0,
        };
        assert!(action_to_event(&action).is_err());
        let action = MacroAction::MouseMove {
            x: 100_001.0,
            y: 10.0,
        };
        assert!(action_to_event(&action).is_err());
    }

    #[test]
    fn unsupported_keyboard_events_are_ignored() {
        assert!(event_to_action(&EventType::KeyPress(Key::Unknown(99))).is_none());
    }

    #[test]
    fn hotkeys_use_rdev_key_names() {
        assert!(is_hotkey(&Key::F8, "F8"));
        assert!(!is_hotkey(&Key::F8, "F9"));
    }
}
