//! Desire file for the local engine. No `WireGuard` keys.
//!
//! A missing or torn body is unspecified. Unspecified networking does not enable capture.

use std::fmt::Write;

use lockin_proto::network::v1::{DesiredSwitch, EgressIntent, ProfileHoldKind};

/// Durable networking switch, profile hold, and `SetPrivacy` desire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedDesire {
    pub networking: DesiredSwitch,
    pub egress: EgressIntent,
    pub hold: ProfileHoldKind,
    pub always_on: DesiredSwitch,
    pub privacy_filtering: DesiredSwitch,
    pub privacy_filter: Vec<String>,
    pub replace_privacy_filter: bool,
}

impl Default for SavedDesire {
    fn default() -> Self {
        Self {
            networking: DesiredSwitch::Unspecified,
            egress: EgressIntent::Unspecified,
            hold: ProfileHoldKind::Unspecified,
            always_on: DesiredSwitch::Unspecified,
            privacy_filtering: DesiredSwitch::Unspecified,
            privacy_filter: Vec::new(),
            replace_privacy_filter: false,
        }
    }
}

/// Parses the desire file. Failure is unspecified, not enabled.
#[must_use]
pub fn decode_net_desire(text: &str) -> SavedDesire {
    parse_desire(text.trim()).unwrap_or_default()
}

#[cfg(test)]
pub(crate) fn encode_net_desire(saved: &SavedDesire) -> String {
    let mut filters = String::from("[");
    for (index, id) in saved.privacy_filter.iter().enumerate() {
        if index > 0 {
            filters.push(',');
        }
        filters.push('"');
        push_escaped(&mut filters, id);
        filters.push('"');
    }
    filters.push(']');
    format!(
        "{{\"networking\":\"{}\",\"egress\":\"{}\",\"hold\":\"{}\",\"always_on\":\"{}\",\"privacy_filtering\":\"{}\",\"replace_privacy_filter\":{},\"privacy_filter\":{filters}}}",
        switch_name(saved.networking),
        egress_name(saved.egress),
        hold_name(saved.hold),
        switch_name(saved.always_on),
        switch_name(saved.privacy_filtering),
        if saved.replace_privacy_filter {
            "true"
        } else {
            "false"
        },
        filters = filters,
    )
}

fn parse_desire(text: &str) -> Option<SavedDesire> {
    if text.is_empty() {
        return None;
    }
    let mut cur = Cur { text, at: 0 };
    let saved = cur.object()?;
    cur.skip();
    if cur.at != cur.text.len() {
        return None;
    }
    Some(saved)
}

struct Cur<'a> {
    text: &'a str,
    at: usize,
}

impl Cur<'_> {
    fn skip(&mut self) {
        while self.peek().is_some_and(|ch| ch.is_ascii_whitespace()) {
            self.bump();
        }
    }

    fn peek(&self) -> Option<char> {
        self.text[self.at..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.at += ch.len_utf8();
        Some(ch)
    }

    fn eat(&mut self, expected: char) -> bool {
        self.skip();
        if self.peek() == Some(expected) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, word: &str) -> bool {
        self.skip();
        if !self.text[self.at..].starts_with(word) {
            return false;
        }
        let after = self.at + word.len();
        if self.text[after..]
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphanumeric())
        {
            return false;
        }
        self.at = after;
        true
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat('"') {
            return None;
        }
        let mut out = String::new();
        loop {
            match self.bump()? {
                '"' => return Some(out),
                '\\' => match self.bump()? {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    '/' => out.push('/'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'u' => {
                        let end = self.at.checked_add(4)?;
                        let hex = self.text.get(self.at..end)?;
                        let code = u32::from_str_radix(hex, 16).ok()?;
                        out.push(char::from_u32(code)?);
                        self.at = end;
                    }
                    _ => return None,
                },
                ch if (ch as u32) < 0x20 => return None,
                ch => out.push(ch),
            }
        }
    }

    fn boolean(&mut self) -> Option<bool> {
        if self.eat_word("true") {
            Some(true)
        } else if self.eat_word("false") {
            Some(false)
        } else {
            None
        }
    }

    fn string_array(&mut self) -> Option<Vec<String>> {
        if !self.eat('[') {
            return None;
        }
        let mut ids = Vec::new();
        if self.eat(']') {
            return Some(ids);
        }
        loop {
            let id = self.string()?;
            if !id.is_empty() {
                ids.push(id);
            }
            if self.eat(']') {
                return Some(ids);
            }
            if !self.eat(',') {
                return None;
            }
        }
    }

    fn object(&mut self) -> Option<SavedDesire> {
        if !self.eat('{') {
            return None;
        }
        let mut saved = SavedDesire::default();
        if self.eat('}') {
            return Some(saved);
        }
        loop {
            let key = self.string()?;
            if !self.eat(':') {
                return None;
            }
            match key.as_str() {
                "networking" => saved.networking = switch_token(&self.string()?),
                "egress" => saved.egress = egress_token(&self.string()?),
                "hold" => saved.hold = hold_token(&self.string()?),
                "always_on" => saved.always_on = switch_token(&self.string()?),
                "privacy_filtering" => saved.privacy_filtering = switch_token(&self.string()?),
                "replace_privacy_filter" => saved.replace_privacy_filter = self.boolean()?,
                "privacy_filter" => saved.privacy_filter = self.string_array()?,
                _ => {
                    if !self.skip_value() {
                        return None;
                    }
                }
            }
            if self.eat('}') {
                return Some(saved);
            }
            if !self.eat(',') {
                return None;
            }
        }
    }

    fn skip_value(&mut self) -> bool {
        self.skip();
        match self.peek() {
            Some('"') => self.string().is_some(),
            Some('[') => self.skip_collection('[', ']'),
            Some('{') => self.skip_collection('{', '}'),
            Some('t') => self.eat_word("true"),
            Some('f') => self.eat_word("false"),
            Some('n') => self.eat_word("null"),
            Some('-' | '0'..='9') => self.skip_number(),
            _ => false,
        }
    }

    fn skip_collection(&mut self, open: char, close: char) -> bool {
        if !self.eat(open) {
            return false;
        }
        if self.eat(close) {
            return true;
        }
        loop {
            if !self.skip_value() {
                return false;
            }
            if self.eat(close) {
                return true;
            }
            if !self.eat(',') {
                return false;
            }
        }
    }

    fn skip_number(&mut self) -> bool {
        self.skip();
        if self.peek() == Some('-') {
            self.bump();
        }
        if !self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            return false;
        }
        while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
            self.bump();
        }
        if self.peek() == Some('.') {
            self.bump();
            while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                self.bump();
            }
        }
        if self.peek().is_some_and(|ch| ch == 'e' || ch == 'E') {
            self.bump();
            if self.peek().is_some_and(|ch| ch == '+' || ch == '-') {
                self.bump();
            }
            if !self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                return false;
            }
            while self.peek().is_some_and(|ch| ch.is_ascii_digit()) {
                self.bump();
            }
        }
        true
    }
}

fn switch_token(value: &str) -> DesiredSwitch {
    match value {
        "enabled" => DesiredSwitch::Enabled,
        "disabled" => DesiredSwitch::Disabled,
        _ => DesiredSwitch::Unspecified,
    }
}

fn hold_token(value: &str) -> ProfileHoldKind {
    match value {
        "automatic" => ProfileHoldKind::Automatic,
        "manual_disconnect" => ProfileHoldKind::ManualDisconnect,
        "paused_until" => ProfileHoldKind::PausedUntil,
        _ => ProfileHoldKind::Unspecified,
    }
}

fn egress_token(value: &str) -> EgressIntent {
    match value {
        "local_direct" => EgressIntent::LocalDirect,
        "block" => EgressIntent::Block,
        _ => EgressIntent::Unspecified,
    }
}

fn egress_name(value: EgressIntent) -> &'static str {
    match value {
        EgressIntent::LocalDirect => "local_direct",
        EgressIntent::Block => "block",
        EgressIntent::Unspecified => "unspecified",
    }
}

fn switch_name(value: DesiredSwitch) -> &'static str {
    match value {
        DesiredSwitch::Enabled => "enabled",
        DesiredSwitch::Disabled => "disabled",
        DesiredSwitch::Unspecified => "unspecified",
    }
}

fn hold_name(value: ProfileHoldKind) -> &'static str {
    match value {
        ProfileHoldKind::Automatic => "automatic",
        ProfileHoldKind::ManualDisconnect => "manual_disconnect",
        ProfileHoldKind::PausedUntil => "paused_until",
        ProfileHoldKind::Unspecified => "unspecified",
    }
}

fn push_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
}
