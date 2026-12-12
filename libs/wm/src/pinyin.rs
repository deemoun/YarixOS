//! Single-syllable Simplified Chinese composition. The table is grouped by pinyin spelling.
use alloc::string::String;
use core::fmt::Write;
use yarixos_proto::{Key, Modifiers};
use crate::keymap::KeyEvent;

#[derive(Clone, Debug, Default)]
pub(crate) struct Pinyin {
    spelling: String,
    candidates: &'static str,
    page: usize,
}

pub(crate) enum Input {
    Pass,
    Consumed,
    Commit(String),
}

impl Pinyin {
    pub fn active(&self) -> bool { !self.spelling.is_empty() }

    fn lookup(&mut self) {
        self.page = 0;
        self.candidates = include_str!("pinyin.tsv").lines().filter_map(|line| line.split_once('\t'))
            .find(|(key, _)| *key == self.spelling).map_or("", |(_, value)| value);
    }

    pub fn label(&self) -> String {
        let mut label = self.spelling.clone();
        for (i, ch) in self.candidates.chars().skip(self.page * 9).take(9).enumerate() {
            let _ = write!(label, "  {} {}", i + 1, ch);
        }
        label
    }

    pub fn input(&mut self, ev: &KeyEvent) -> Input {
        if ev.mods.0 & (Modifiers::CTRL | Modifiers::ALT | Modifiers::LOGO | Modifiers::ALTGR) != 0 {
            return Input::Pass;
        }
        if let Some(ch @ 'a'..='z') = ev.text {
            if self.spelling.len() < 8 {
                self.spelling.push(ch);
                self.lookup();
            }
            return Input::Consumed;
        }
        if !self.active() { return Input::Pass; }
        match (ev.key, ev.text) {
            (Key::Backspace, _) => { self.spelling.pop(); self.lookup(); }
            (Key::Escape, _) => *self = Self::default(),
            (Key::Enter, _) => return Input::Commit(core::mem::take(self).spelling),
            (_, Some('[')) => self.page = self.page.saturating_sub(1),
            (_, Some(']')) => {
                if self.candidates.chars().nth((self.page + 1) * 9).is_some() { self.page += 1; }
            }
            (_, Some(ch @ ('1'..='9' | ' '))) => {
                let i = if ch == ' ' { 0 } else { ch as usize - '1' as usize };
                if let Some(candidate) = self.candidates.chars().nth(self.page * 9 + i) {
                    *self = Self::default();
                    return Input::Commit(String::from(candidate));
                }
            }
            _ => return Input::Pass,
        }
        Input::Consumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yarixos_proto::KeyState;

    fn press(ime: &mut Pinyin, key: Key, text: Option<char>) -> Input {
        ime.input(&KeyEvent { code: 0, key, text, mods: Modifiers::NONE, state: KeyState::Pressed })
    }

    #[test]
    fn edit_page_select_and_cancel() {
        let mut ime = Pinyin::default();
        for ch in "nia".chars() { press(&mut ime, Key::Char(ch), Some(ch)); }
        press(&mut ime, Key::Backspace, None);
        assert!(ime.label().starts_with("ni  1 你"));
        press(&mut ime, Key::Char(']'), Some(']'));
        assert!(!ime.label().starts_with("ni  1 你"));
        press(&mut ime, Key::Char('['), Some('['));
        assert!(matches!(press(&mut ime, Key::Char('2'), Some('2')), Input::Commit(s) if s == "尼"));
        press(&mut ime, Key::Char('z'), Some('z'));
        press(&mut ime, Key::Escape, None);
        assert!(!ime.active());
        assert!(matches!(press(&mut ime, Key::Char('2'), Some('2')), Input::Pass));
    }
}
