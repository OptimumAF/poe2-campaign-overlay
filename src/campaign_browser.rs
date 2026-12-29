use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    campaign_edition::{Config, Edition, is_full_release, paired_file},
    guide::{Resume, Tracker},
    reward_cleanup, rewards,
    route_preferences::Profiles,
    storage,
};

#[derive(Deserialize)]
pub struct Lookup {
    pub quest: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub related: Vec<String>,
}

impl Lookup {
    pub fn valid(&self) -> bool {
        let valid_text = |text: &str| {
            !text.trim().is_empty()
                && text.chars().count() <= 100
                && !text.chars().any(char::is_control)
        };
        valid_text(&self.quest)
            && self.aliases.len() <= 12
            && self.aliases.iter().all(|alias| valid_text(alias))
            && self.related.len() <= 12
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Entry {
    pub key: String,
    pub act: u8,
    pub area: String,
    pub title: String,
    pub zone: bool,
    pub area_id: String,
    pub terms: String,
    pub detail: String,
}

impl Entry {
    pub fn caption(&self) -> String {
        if self.zone {
            format!("Act {} · {}", self.act, self.area)
        } else {
            format!("Act {} · {} · {}", self.act, self.area, self.title)
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Current {
    pub act: u8,
    pub area: String,
    pub mode: String,
    pub target: Option<String>,
    pub area_id: Option<String>,
    pub task: String,
    pub masked_task: String,
    pub destination: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Snapshot {
    pub family: String,
    pub edition: String,
    pub version: String,
    pub character: Option<String>,
    pub spoiler_light: bool,
    pub current: Current,
    pub resume: Option<Resume>,
    pub entries: Vec<Entry>,
}

pub struct ReportTarget {
    pub route: String,
    pub version: String,
    pub kind: &'static str,
    pub id: String,
    pub area: String,
    pub area_id: String,
}

impl ReportTarget {
    pub fn draft(&self, correction: &str) -> String {
        format!(
            "Campaign hint correction\r\nGuide · {} · {}\r\n{} ID · {}\r\nArea · {} ({})\r\n\r\nCorrection\r\n{}",
            self.route,
            self.version,
            self.kind,
            self.id,
            self.area,
            self.area_id,
            if correction.trim().is_empty() {
                "Enter your correction above."
            } else {
                correction.trim()
            },
        )
    }
}

impl Snapshot {
    pub fn report_target(&self, selected: Option<&Entry>) -> Option<ReportTarget> {
        let (kind, id, area, area_id) = if let Some(entry) = selected {
            (
                if entry.zone { "Page" } else { "Objective" },
                &entry.key,
                &entry.area,
                &entry.area_id,
            )
        } else {
            (
                "Objective",
                self.current.target.as_ref()?,
                &self.current.area,
                self.current.area_id.as_ref()?,
            )
        };
        Some(ReportTarget {
            route: format!("{}/{}", self.family, self.edition),
            version: self.version.clone(),
            kind,
            id: id.clone(),
            area: area.clone(),
            area_id: area_id.clone(),
        })
    }
}

fn normalized(value: &str) -> String {
    let value: String = value
        .chars()
        .filter(|ch| *ch != '\'' && *ch != '’')
        .flat_map(char::to_lowercase)
        .collect();
    value
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Snapshot {
    pub fn search(&self, query: &str, act: Option<u8>, revealed: bool) -> Vec<usize> {
        if self.spoiler_light && !revealed {
            return Vec::new();
        }
        let query = normalized(query);
        // Let a pasted area caption ("Act 6 · …") work just like the act picker.
        let mut words = query.splitn(3, ' ');
        let (query, act) = if words.next() == Some("act")
            && let Some(number) = words.next().and_then(|value| value.parse::<u8>().ok())
        {
            if act.is_some_and(|filter| filter != number) {
                return Vec::new();
            }
            (words.next().unwrap_or_default(), Some(number))
        } else {
            (query.as_str(), act)
        };
        let terms: Vec<_> = query.split_whitespace().collect();
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| act.is_none_or(|act| act == entry.act))
            .filter_map(|(index, entry)| {
                if terms.is_empty() {
                    return entry.zone.then_some((0, index));
                }
                let title = normalized(&entry.title);
                let area = normalized(&entry.area);
                let index_terms = normalized(&entry.terms);
                let matches = terms.iter().all(|term| {
                    title.contains(term) || index_terms.contains(term) || area.contains(term)
                });
                matches.then_some((
                    if title == query {
                        0
                    } else if title.contains(query) {
                        1
                    } else if entry.zone {
                        2
                    } else {
                        3
                    },
                    index,
                ))
            })
            .collect();
        matches.sort_unstable();
        matches.into_iter().map(|(_, index)| index).collect()
    }
}

pub fn offline(path: Option<&Path>, character: Option<&str>) -> io::Result<Snapshot> {
    let mut edition = Edition::EarlyAccess;
    let mut league = String::new();
    if let Some(path) = path {
        if is_full_release(path) {
            edition = Edition::FullRelease;
        }
        if let Some(root) = path.parent()
            && let Some(selection) = Config::load(root)?.active
            && selection.file(root, "progress") == path
        {
            league = selection.league;
        }
    }
    let progress = path.map(storage::read).transpose()?.flatten();
    #[cfg(windows)]
    let guide = crate::guide_update::local(path.and_then(Path::parent), edition).guide;
    #[cfg(not(windows))]
    let guide = crate::guide::Guide::bundled(edition)?;
    let mut tracker = Tracker::new(guide, progress);
    tracker.select_profile(character.map(str::to_owned));
    tracker.set_league(&league);
    tracker.sync_route_profiles(Profiles::load(path)?);
    if let Some(path) = path {
        tracker.sync_manual_rewards(rewards::load_manual_for_hud(&paired_file(path, "rewards"))?);
        tracker.sync_cleanup(reward_cleanup::Plans::load(path)?);
    }
    Ok(tracker.campaign_snapshot(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn act_search_respects_the_picker_and_spoiler_guard() -> io::Result<()> {
        let route = crate::guide::Guide::bundled(Edition::FullRelease)?;
        let mut guide = Tracker::new(route, None).campaign_snapshot(false);
        guide.spoiler_light = false;
        for act in 1..=6 {
            let indices = guide.search(&format!("Act {act}"), None, false);
            assert!(!indices.is_empty(), "missing Act {act} in the index");
            assert_eq!(indices, guide.search("", Some(act), false));
            let page = &guide.entries[indices[0]];
            assert!(page.zone);
            assert!(
                guide
                    .search(&page.caption(), Some(act), false)
                    .contains(&indices[0])
            );
        }
        assert!(guide.search("Act 6", Some(5), false).is_empty());
        guide.spoiler_light = true;
        assert!(guide.search("Act 6", None, false).is_empty());
        assert!(!guide.search("Act 6", None, true).is_empty());
        Ok(())
    }
}
