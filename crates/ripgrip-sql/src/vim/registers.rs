use std::collections::HashMap;

use super::Shape;

/// Text that was copied or deleted, and how it goes back into a text.
#[derive(Debug, Clone)]
pub struct Register {
    /// Whole lines end with a line break.
    pub text: String,
    pub shape: Shape,
}

impl Register {
    /// Other programs only leave a text. If it ends with a line break, it is about lines.
    pub fn from_clipboard(text: String) -> Self {
        let shape = if text.ends_with('\n') { Shape::Lines } else { Shape::Characters };
        Self { text, shape }
    }
}

/// The unnamed register is not the clipboard of the system. Otherwise each `x` would throw away what the user has copied
/// in another program, and fill the history of the clipboard.
#[derive(Debug, Default)]
pub struct Registers(HashMap<char, Register>);

pub fn is_clipboard(name: Option<char>) -> bool {
    matches!(name, Some('+' | '*'))
}

impl Registers {
    pub fn get(&self, name: Option<char>) -> Option<&Register> {
        self.0.get(&name.unwrap_or('"').to_ascii_lowercase())
    }

    pub fn put(&mut self, name: Option<char>, register: Register, deleted: bool) {
        let mut register = register;
        match name {
            Some('_') => return,
            Some(name) if name.is_ascii_uppercase() => {
                if let Some(old) = self.0.remove(&name.to_ascii_lowercase()) {
                    register = joined(old, register);
                }
                self.0.insert(name.to_ascii_lowercase(), register.clone());
            }
            Some(name) if name != '"' => _ = self.0.insert(name, register.clone()),
            _ if !deleted => _ = self.0.insert('0', register.clone()),
            _ if register.text.contains('\n') => {
                for number in ('1'..'9').rev() {
                    if let Some(older) = self.0.remove(&number) {
                        self.0.insert((number as u8 + 1) as char, older);
                    }
                }
                self.0.insert('1', register.clone());
            }
            _ => _ = self.0.insert('-', register.clone()),
        }
        self.0.insert('"', register);
    }
}

fn joined(old: Register, new: Register) -> Register {
    let mut text = old.text;
    if old.shape != Shape::Lines && new.shape == Shape::Lines {
        text.push('\n');
    }
    text.push_str(&new.text);
    if old.shape == Shape::Lines && new.shape != Shape::Lines {
        text.push('\n');
    }
    let shape = if new.shape == Shape::Lines { Shape::Lines } else { old.shape };
    Register { text, shape }
}
