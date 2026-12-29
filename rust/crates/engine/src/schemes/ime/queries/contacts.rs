//! Contact lookup, annotation and removal of duplicate dictionary rows.

use super::CandidateQueries;
use crate::local::mention::{mention_annotation, usable_mentions};
use crate::types::{CandidateSource, MentionEntry, WordItem};

impl CandidateQueries {
    /// Keeps the entries `@` mode can use and drops the rest.
    pub fn set_mentions(&mut self, entries: &[MentionEntry]) {
        self.mentions = usable_mentions(entries);
    }

    /// 联系人按姓名、姓名加手机号成对置顶；完整匹配先于前缀，同名词典行替换为联系人来源。
    pub fn append_contact_candidates(&self, prefix: &str, candidates: &mut Vec<WordItem>) {
        if self.mentions.is_empty()
            || prefix.is_empty()
            || !prefix
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'\'')
        {
            return;
        }
        let prefix = prefix.replace('\'', "");
        if prefix.is_empty() {
            return;
        }
        let mut contacts = Vec::new();
        // 每个联系人占两行，完整匹配优先，不让较早导入的长姓名抢占精确姓名。
        for exact in [true, false] {
            for entry in &self.mentions {
                if !matches_contact(entry, &prefix, exact) {
                    continue;
                }
                append_contact_pair(&mut contacts, entry);
                if contacts.len() >= 18 {
                    break;
                }
            }
            if contacts.len() >= 18 {
                break;
            }
        }
        candidates.retain(|item| !contacts.iter().any(|contact| contact.word == item.word));
        candidates.splice(0..0, contacts);
    }

    /// Turns the embedded places of `@` mode on or off.
    pub fn set_mention_places(
        &mut self,
        enabled: bool,
        mode: crate::types::LocalInputMode,
    ) -> bool {
        self.mention_places = enabled;
        mode == crate::types::LocalInputMode::Mention
    }

    /// The annotation of an `@` row: a place's parent division, empty for the user's own entries.
    pub fn mention_annotation(&self, text: &str, key: &str) -> &'static str {
        if !self.mention_places {
            return "";
        }
        mention_annotation(text, key, &self.mentions)
    }
}

fn matches_contact(entry: &MentionEntry, prefix: &str, exact: bool) -> bool {
    if entry.phone.is_empty() || entry.key.is_empty() {
        return false;
    }
    let compact = entry.key.replace('\'', "");
    let initials: String = entry
        .key
        .split('\'')
        .filter_map(|syllable| syllable.chars().next())
        .collect();
    let matches = compact.starts_with(prefix) || initials.starts_with(prefix);
    let is_exact = compact == prefix || initials == prefix;
    matches && is_exact == exact
}

fn append_contact_pair(contacts: &mut Vec<WordItem>, entry: &MentionEntry) {
    for text in [
        entry.text.clone(),
        format!("{} {}", entry.text, entry.phone),
    ] {
        if contacts.iter().any(|item: &WordItem| item.word == text) {
            continue;
        }
        contacts.push(WordItem::new(
            entry.key.clone(),
            text,
            0,
            CandidateSource::Contact,
            entry.key.clone(),
        ));
    }
}
