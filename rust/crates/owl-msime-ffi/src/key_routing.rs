use crate::session_runtime::{ActionPayload, OwlMsimeSession, SnapshotResponseDto};
use owl_app_core::pure_rules::{
    dollar_fragment::{advance, Step},
    user_action::*,
};
use serde::Serialize;

// NSEventType.keyDown / flagsChanged. The classifier only reads the first scalar.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct OwlMsimeKeyEvent {
    pub flags: u64,
    pub last_flags: u64,
    pub characters: u32,
    pub ignoring: u32,
    pub key_code: u16,
    pub event_type: u8,
    pub ascii: bool,
    pub full_shape: bool,
    pub linear: bool,
    pub shuangpin: bool,
    pub shift_switch: bool,
    pub old_caps: bool,
    pub slash_menu: bool,
    pub angle_menu: bool,
    pub select23: bool,
    pub minus_equals: bool,
    pub brackets: bool,
    pub comma_period: bool,
    pub armed: bool,
    pub fragment: bool,
}

#[derive(Default, Serialize)]
pub(crate) struct KeyResult {
    handled: bool,
    armed: bool,
    fragment: bool,
    literal: bool,
    resumed: bool,
    ascii: Option<bool>,
    punct: Option<bool>,
    slash: bool,
    frame: Option<SnapshotResponseDto>,
}

impl OwlMsimeKeyEvent {
    fn classify(self) -> UserAction {
        let event_type = match self.event_type {
            10 => "keyDown",
            12 => "flagsChanged",
            // Synthetic input from replay and programmatic composition.
            0 => {
                return UserAction::KeyDown {
                    engine_keycode: self.characters,
                    engine_modifiers: self.flags as u32,
                }
            }
            _ => return UserAction::Ignored,
        };
        classify_key_fields(
            event_type,
            self.key_code,
            char::from_u32(self.characters),
            char::from_u32(self.ignoring),
            self.flags,
            self.last_flags,
        )
    }

    fn page_delta(&self, key: u32) -> Option<i32> {
        match key {
            0xff55 => Some(-1),
            0xff56 => Some(1),
            45 | 61 if self.minus_equals => Some(if key == 45 { -1 } else { 1 }),
            91 | 93 if self.brackets => Some(if key == 91 { -1 } else { 1 }),
            44 | 46 if self.comma_period => Some(if key == 44 { -1 } else { 1 }),
            _ => None,
        }
    }
}

const LEFT: u32 = 0xff51;
const RIGHT: u32 = 0xff53;
const BACKSPACE: u32 = 0xff08;
const CHORD: u32 = K_CONTROL_MASK | K_ALT_MASK | K_SUPER_MASK;

fn action(op: &str) -> ActionPayload {
    ActionPayload {
        op: op.into(),
        ..Default::default()
    }
}

fn targeted(op: &str, target: &str) -> ActionPayload {
    ActionPayload {
        target: Some(target.into()),
        ..action(op)
    }
}

fn character(op: &str, c: char) -> ActionPayload {
    ActionPayload {
        ch: Some(c.to_string()),
        ..action(op)
    }
}

impl OwlMsimeSession {
    pub(crate) fn route_event(&mut self, event: OwlMsimeKeyEvent) -> KeyResult {
        if !event.fragment {
            self.dollar_tokens.clear();
        }
        let mut result = KeyResult {
            armed: event.armed,
            ..Default::default()
        };
        match event.classify() {
            UserAction::KeyDown {
                engine_keycode,
                engine_modifiers,
            } => {
                result.handled =
                    self.route_key(engine_keycode, engine_modifiers, &event, &mut result);
            }
            UserAction::FlagsChanged {
                caps_lock_revert,
                events,
                handled,
                ..
            } => {
                result.handled = handled;
                if let Some((key, mods)) = caps_lock_revert {
                    result.handled |= self.route_key(key, mods, &event, &mut result);
                }
                for (key, mods) in events {
                    self.route_key(key, mods, &event, &mut result);
                }
            }
            UserAction::FlagsUnchanged => result.handled = true,
            UserAction::CommandPassthrough => {
                result.armed = false;
                self.dollar_tokens.clear();
                result.frame = Some(self.apply_action(action("finish")));
            }
            UserAction::Ignored => self.dollar_tokens.clear(),
        }
        result.fragment = !self.dollar_tokens.is_empty();
        result
    }

    fn switch_ascii(&mut self, ascii: bool, out: &mut KeyResult) {
        self.dollar_tokens.clear();
        if !self.runtime.is_idle() || self.punctuation_menu.is_some() {
            out.frame = Some(self.apply_action(action("commit_raw")));
        }
        out.ascii = Some(ascii);
    }

    fn route_key(
        &mut self,
        key: u32,
        mods: u32,
        prefs: &OwlMsimeKeyEvent,
        out: &mut KeyResult,
    ) -> bool {
        let release = mods & K_RELEASE_MASK != 0;
        let ascii = out.ascii.unwrap_or(prefs.ascii);
        if matches!(key, 0xffe1 | 0xffe2) {
            if !release {
                out.armed = prefs.shift_switch;
            } else if std::mem::take(&mut out.armed) {
                if self.dollar_tokens.is_empty() {
                    self.switch_ascii(!ascii, out);
                    self.caps_toggle = false;
                } else {
                    self.dollar_tokens.clear();
                }
            }
            return false;
        }
        if key == 0xffe5 {
            out.armed = false;
            // Even a pass-through Caps press ends literal input.
            if !release {
                self.dollar_tokens.clear();
            }
            if !prefs.shift_switch {
                self.caps_toggle = false;
                return false;
            }
            if release || (prefs.old_caps && !self.caps_toggle && ascii) {
                return false;
            }
            self.caps_toggle = mods & K_LOCK_MASK == 0;
            self.switch_ascii(self.caps_toggle, out);
            return !prefs.old_caps;
        }
        if release {
            return false;
        }
        out.armed = false;
        if key == 36 || !self.dollar_tokens.is_empty() {
            let allowed = !ascii
                && !prefs.full_shape
                && mods & (CHORD | K_LOCK_MASK) == 0
                && (self.runtime.local_mode() == "none"
                    || !self.runtime.view().spelling_symbols.contains('$'));
            if allowed {
                if self.dollar_tokens.is_empty()
                    && (!self.runtime.is_idle() || self.punctuation_menu.is_some())
                {
                    let frame = self.apply_action(action("finish"));
                    let blocked = !frame.ok || !frame.raw_input.is_empty();
                    out.frame = Some(frame);
                    if blocked {
                        return true;
                    }
                }
                let token = self.dollar_tokens.last().map_or("", String::as_str);
                match advance(token, key) {
                    Step::Backspace => {
                        self.dollar_tokens.pop();
                    }
                    Step::Literal(token) if token.is_empty() => self.dollar_tokens.clear(),
                    Step::Literal(token) => {
                        if self.dollar_tokens.len() == 128 {
                            self.dollar_tokens.remove(0);
                        }
                        self.dollar_tokens.push(token);
                    }
                    Step::Resume => {
                        self.dollar_tokens.clear();
                        out.resumed = true;
                    }
                }
                if !out.resumed {
                    out.literal = true;
                    return false;
                }
            } else {
                self.dollar_tokens.clear();
            }
        }
        if key == 47 && mods & CHORD == 0 && !ascii && !prefs.slash_menu {
            // The host owns the displayed (possibly converted) preview and marked tail.
            out.slash = true;
            out.ascii = Some(true);
            out.frame = Some(self.apply_action(action("clear")));
            return false;
        }
        if prefs.shift_switch && mods & K_LOCK_MASK != 0 {
            if !prefs.old_caps && mods & CHORD == 0 && matches!(key, 65..=90 | 97..=122) {
                let mut frame = self.snapshot();
                frame.committed_text = Some(((key as u8 ^ 32) as char).to_string());
                out.frame = Some(frame);
                return true;
            }
            return false;
        }
        if mods & (CHORD | K_SHIFT_MASK) == K_CONTROL_MASK | K_SHIFT_MASK && matches!(key, 51 | 35)
        {
            let value = self.options.chinese_punctuation;
            if self.apply_session_option("ascii_punct", value).is_ok() {
                out.punct = Some(value);
            }
            return true;
        }
        let active = self.punctuation_menu.is_some() || !self.runtime.is_idle();
        let chord = mods & (CHORD | K_SHIFT_MASK);
        let segment = !ascii
            && active
            && matches!(chord, K_CONTROL_MASK | K_SHIFT_MASK)
            && (matches!(key, LEFT | RIGHT) || (key == BACKSPACE && chord == K_CONTROL_MASK));
        let payload = if segment {
            targeted(
                "segment",
                match key {
                    LEFT => "left",
                    RIGHT => "right",
                    _ => "backspace",
                },
            )
        } else if mods & CHORD != 0 {
            out.frame = Some(self.apply_action(action("finish")));
            return false;
        } else if ascii {
            return false;
        } else if let Some(payload) = self.chinese_key(key, mods, active, prefs) {
            payload
        } else {
            return false;
        };
        let frame = self.apply_action(payload);
        let handled = frame.ok && frame.consumed;
        out.frame = Some(frame);
        handled
    }

    fn chinese_key(
        &self,
        key: u32,
        mods: u32,
        active: bool,
        prefs: &OwlMsimeKeyEvent,
    ) -> Option<ActionPayload> {
        let c = match key {
            0xffb0..=0xffb9 => (b'0' + (key - 0xffb0) as u8) as char,
            33..=126 => key as u8 as char,
            _ => '\0',
        };
        let insert = || character("insert", c);
        if c == ';' || self.runtime.local_mode() != "none" {
            let view = self.runtime.view();
            let spelling = view.spelling_symbols.contains(c);
            if (c == ';' && spelling)
                || match view.local_mode.as_str() {
                    "unicode" => c.is_ascii_hexdigit() || (view.editing_text == "U" && c == '+'),
                    "expression" | "url" => spelling,
                    _ => false,
                }
            {
                return Some(insert());
            }
        }
        if self.options.chinese_punctuation
            && ((c == '/' && prefs.slash_menu) || (c == '<' && prefs.angle_menu))
        {
            return Some(character("punctuation_menu", c));
        }
        if c.is_ascii_lowercase()
            || (active && c.is_ascii_uppercase())
            || (mods & K_SHIFT_MASK != 0 && "UTKEMJYRVCS".contains(c))
            || (c == '`' && self.input_mode == "wubi" && self.wubi_english_channel && !active)
        {
            return Some(insert());
        }
        if active {
            match key {
                39 if !prefs.select23 => return Some(insert()),
                BACKSPACE => return Some(action("backspace")),
                0xffff => return Some(action("delete")),
                32 => return Some(action("space")),
                0xff0d | 0xff8d => return Some(action("commit_raw")),
                0xff1b => return Some(action("clear")),
                0xff50 => return Some(targeted("move_caret", "home")),
                0xff57 => return Some(targeted("move_caret", "end")),
                LEFT | RIGHT => {
                    let direction = if key == LEFT { "left" } else { "right" };
                    if !prefs.linear && prefs.shuangpin {
                        return Some(targeted("segment", direction));
                    }
                    let frame = self.snapshot();
                    if !prefs.linear
                        || (frame.page == 0
                            && frame.highlighted_index == 0
                            && (key == LEFT || frame.caret_position < frame.raw_input.len()))
                    {
                        return Some(targeted("move_caret", direction));
                    }
                }
                _ => {}
            }
            if matches!(key, LEFT | RIGHT | 0xff52 | 0xff54) {
                return Some(ActionPayload {
                    delta: Some(if matches!(key, LEFT | 0xff52) { -1 } else { 1 }),
                    ..action("move_highlight")
                });
            }
            if let Some(delta) = prefs.page_delta(key) {
                return Some(ActionPayload {
                    delta: Some(delta),
                    ..action("turn_page")
                });
            }
            let index = match c {
                '1'..='9' => Some(c as usize - '1' as usize),
                ';' if prefs.select23 => Some(1),
                '\'' if prefs.select23 => Some(2),
                _ => None,
            };
            if index.is_some() {
                return Some(ActionPayload {
                    index,
                    ..action("select_visible")
                });
            }
        }
        (c.is_ascii_punctuation() && (active || self.options.chinese_punctuation))
            .then(|| character("punctuation", c))
    }
}
