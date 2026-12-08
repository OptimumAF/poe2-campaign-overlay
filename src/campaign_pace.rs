use serde::{Deserialize, Serialize};

use crate::client_log::{Area, Event, character_name};

pub const MANUAL_MESSAGE: usize = 0x4361_5402;
pub const TARGETS: [(Option<u8>, &str); 5] = [
    (None, "Off"),
    (Some(0), "Match the area level"),
    (Some(2), "Within 2 levels"),
    (Some(4), "Within 4 levels"),
    (Some(6), "Within 6 levels"),
];

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Settings {
    pub show: bool,
    pub estimate_055: bool,
    pub target: Option<u8>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Level {
    pub character: String,
    pub number: u8,
}

impl Level {
    pub fn valid(&self) -> bool {
        character_name(&self.character)
            && self.character.chars().count() <= 40
            && (1..=100).contains(&self.number)
    }
}

#[derive(Default)]
pub struct Session {
    logged: Option<Level>,
    manual: Option<Level>,
    pub area: Option<Area>,
}

impl Session {
    pub fn observe(&mut self, event: &Event) {
        match event {
            Event::Login => *self = Self::default(),
            Event::Area(area) => self.area = Some(area.clone()),
            Event::Character(name, level) => {
                if self
                    .manual
                    .as_ref()
                    .or(self.logged.as_ref())
                    .is_some_and(|prior| prior.character.to_lowercase() != name.to_lowercase())
                {
                    self.area = None;
                }
                self.manual = None;
                self.logged = Some(Level {
                    character: name.clone(),
                    number: *level,
                });
            }
            Event::Reward { .. } => {}
        }
    }

    pub fn use_manual(&mut self, manual: Option<Level>) -> bool {
        if manual.as_ref().is_some_and(|level| {
            !level.valid()
                || self.logged.as_ref().is_some_and(|logged| {
                    logged.character.to_lowercase() != level.character.to_lowercase()
                })
        }) {
            return false;
        }
        self.manual = manual;
        true
    }

    pub fn has_evidence(&self) -> bool {
        self.area.is_some() || self.logged.is_some() || self.manual.is_some()
    }

    pub fn report(&self, stale: bool, campaign_055: bool) -> Report {
        if stale {
            return Report {
                stale,
                ..Report::default()
            };
        }
        Report {
            character: self.manual.as_ref().or(self.logged.as_ref()).cloned(),
            manual: self.manual.is_some(),
            area: self.area.as_ref().map(|area| area.level),
            town: self.area.as_ref().is_some_and(Area::is_town),
            campaign_055,
            stale,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Report {
    pub character: Option<Level>,
    pub manual: bool,
    pub area: Option<u16>,
    pub town: bool,
    pub campaign_055: bool,
    pub stale: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Xp {
    Off,
    Stale,
    Town,
    MissingLevels,
    Unsupported,
    Estimated { tenths: u16, outside: i32, band: u8 },
}

fn estimate(character: u8, area: u16) -> Xp {
    // The community-measured campaign curve is scoped to low levels.
    if !(1..=65).contains(&character) || !(1..=65).contains(&area) {
        return Xp::Unsupported;
    }
    let band = 3 + character / 16;
    let area_minus_character = i32::from(area) - i32::from(character);
    let excess = (area_minus_character.abs() - i32::from(band)).max(0);
    let base = f64::from(character) + 5.0;
    let share = (base / (base + f64::from(excess).powf(2.5)))
        .powf(1.3)
        .max(0.01);
    Xp::Estimated {
        tenths: (share * 1000.0).round() as u16,
        outside: excess * area_minus_character.signum(),
        band,
    }
}

impl Report {
    fn levels(&self) -> (String, String) {
        if self.stale {
            return ("Char stale".into(), "Area stale".into());
        }
        let character = self.character.as_ref().map_or_else(
            || "Char unknown".into(),
            |level| {
                format!(
                    "Char {} ({})",
                    level.number,
                    if self.manual { "manual" } else { "log" }
                )
            },
        );
        let area = self.area.map_or_else(
            || "Area unknown".into(),
            |level| format!("Area {level}{}", if self.town { " (town)" } else { "" }),
        );
        (character, area)
    }

    fn difference(&self) -> Option<i32> {
        let (character, area) = self.character.as_ref().zip(self.area)?;
        Some(i32::from(character.number) - i32::from(area))
    }

    fn xp(&self, settings: Settings) -> Xp {
        if !settings.estimate_055 {
            return Xp::Off;
        }
        if self.stale {
            return Xp::Stale;
        }
        if self.town {
            return Xp::Town;
        }
        let Some((character, area)) = self.character.as_ref().zip(self.area) else {
            return Xp::MissingLevels;
        };
        if !self.campaign_055 {
            return Xp::Unsupported;
        }
        estimate(character.number, area)
    }

    pub fn compact(&self, settings: Settings) -> String {
        let (character, area) = self.levels();
        let mut line = format!("{character} · {area}");
        if let Some(diff) = self.difference() {
            let raw = if diff == 0 {
                "0 even".into()
            } else {
                format!(
                    "{}{} {}",
                    if diff < 0 { "−" } else { "+" },
                    diff.abs(),
                    if diff < 0 { "under" } else { "over" }
                )
            };
            line.push_str(&format!(" · {raw}"));
        }
        match self.xp(settings) {
            Xp::Off => {}
            Xp::Estimated { tenths, .. } => {
                line.push_str(&format!(
                    " · XP ~{}.{:01}% (0.5.5)",
                    tenths / 10,
                    tenths % 10
                ));
            }
            _ => line.push_str(" · XP unavailable"),
        }
        line
    }

    pub fn details(&self, settings: Settings) -> String {
        let (character, area) = self.levels();
        let difference = match self.difference() {
            Some(0) => "Character and area are the same level.".into(),
            Some(diff) => format!(
                "Character {} level{} {} area ({diff:+}).",
                diff.abs(),
                if diff.abs() == 1 { "" } else { "s" },
                if diff < 0 { "under" } else { "over" }
            ),
            None if self.stale => "Waiting for fresh log evidence.".into(),
            None if self.area.is_some() => "Waiting for a character level.".into(),
            None if self.character.is_some() => "Waiting for the current area level.".into(),
            None => "Waiting for a character level and area level.".into(),
        };
        let xp = match self.xp(settings) {
            Xp::Off => "Kill XP estimate is off.".into(),
            Xp::Stale => "Kill XP estimate unavailable · Waiting for fresh evidence.".into(),
            Xp::Town => "Kill XP estimate unavailable in town.".into(),
            Xp::MissingLevels => "Kill XP estimate unavailable · Both levels are needed.".into(),
            Xp::Unsupported => {
                "Kill XP estimate unavailable for this area, level or route revision.".into()
            }
            Xp::Estimated {
                tenths,
                band,
                outside,
            } => {
                let extent = if outside == 0 {
                    "Area is inside the full-XP band.".into()
                } else {
                    format!(
                        "Area is {} level{} {} the band.",
                        outside.abs(),
                        if outside.abs() == 1 { "" } else { "s" },
                        if outside > 0 { "above" } else { "below" }
                    )
                };
                format!(
                    "Estimated kill XP · {}.{:01}% · 0.5.5 model (ExileDB)\r\nFull-XP band ±{band} around the character. {extent}",
                    tenths / 10,
                    tenths % 10
                )
            }
        };
        let target = match (settings.target, self.area) {
            (None, _) => "Personal target is off.".into(),
            (Some(gap), Some(area)) if !self.town && (1..=100).contains(&area) => {
                let min = area.saturating_sub(u16::from(gap)).max(1);
                let max = (area + u16::from(gap)).min(100);
                let state = match self.character.as_ref().map(|level| u16::from(level.number)) {
                    Some(level) if level < min => "Below your target.",
                    Some(level) if level > max => "Above your target.",
                    Some(_) => "Within your target.",
                    None => "Character level needed.",
                };
                format!("Personal target · Character level {min}–{max}. {state}")
            }
            (Some(_), _) => "Personal target · Waiting for a combat area.".into(),
        };
        format!("{character}  ·  {area}\r\n{difference}\r\n\r\n{xp}\r\n\r\n{target}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: Settings = Settings {
        show: true,
        estimate_055: true,
        target: Some(2),
    };

    #[test]
    fn campaign_model_reproduces_the_edges_and_distinguishes_both_signs() {
        for (area, tenths, outside) in [
            (25, 1000, 0),
            (33, 1000, 0),
            (24, 963, -1),
            (34, 963, 1),
            (23, 819, -2),
            (35, 819, 2),
        ] {
            assert_eq!(
                estimate(29, area),
                Xp::Estimated {
                    tenths,
                    outside,
                    band: 4
                }
            );
        }
        assert_eq!(
            estimate(15, 19),
            Xp::Estimated {
                tenths: 939,
                outside: 1,
                band: 3
            }
        );
        assert_eq!(
            estimate(16, 20),
            Xp::Estimated {
                tenths: 1000,
                outside: 0,
                band: 4
            }
        );
        assert_eq!(estimate(29, 66), Xp::Unsupported);
        assert_eq!(estimate(66, 65), Xp::Unsupported);
        assert_eq!(
            estimate(1, 65),
            Xp::Estimated {
                tenths: 10,
                outside: 61,
                band: 3
            }
        );
    }

    #[test]
    fn area_login_and_character_evidence_keep_manual_levels_scoped() {
        let mut session = Session::default();
        let area = |id: &str, level| {
            Event::Area(Area {
                id: id.into(),
                level,
            })
        };
        let named = |name: &str, number| Level {
            character: name.into(),
            number,
        };
        session.observe(&area("G3_6_2", 35));
        assert_eq!(session.report(false, true).xp(SETTINGS), Xp::MissingLevels);
        session.observe(&Event::Character("Fixture_Ranger".into(), 29));
        let report = session.report(false, true);
        assert_eq!(report.difference(), Some(-6));
        assert!(report.compact(SETTINGS).contains("−6 under"));
        assert!(report.compact(SETTINGS).contains("81.9%"));
        assert!(report.details(SETTINGS).contains("Character level 33–37"));

        assert!(!session.use_manual(Some(named("Fixture_Monk", 30))));
        assert!(session.use_manual(Some(named("Fixture_Ranger", 31))));
        assert!(
            session
                .report(false, true)
                .compact(SETTINGS)
                .contains("31 (manual)")
        );
        assert!(session.use_manual(Some(named("Fixture_Ranger", 32))));
        assert_eq!(session.report(false, true).difference(), Some(-3));
        session.observe(&Event::Character("Fixture_Ranger".into(), 33));
        assert!(
            session
                .report(false, true)
                .compact(SETTINGS)
                .contains("33 (log)")
        );
        assert!(
            session
                .report(true, true)
                .compact(SETTINGS)
                .contains("Char stale")
        );

        session.observe(&Event::Login);
        session.observe(&area("G1_town", 2));
        let town = session.report(false, false);
        assert!(town.character.is_none());
        assert_eq!(town.area, Some(2));
        assert_eq!(town.xp(SETTINGS), Xp::Town);
        assert!(session.use_manual(Some(named("Fixture_Monk", 12))));
        session.observe(&area("G1_4", 5));
        assert_eq!(session.report(false, true).difference(), Some(7));
        session.observe(&Event::Character("Fixture_Ranger".into(), 34));
        let switched = session.report(false, true);
        assert_eq!(switched.character.unwrap().number, 34);
        assert_eq!(switched.area, None);

        session.observe(&area("G2_8", 23));
        let off_revision = session.report(false, false);
        assert_eq!(off_revision.difference(), Some(11));
        assert_eq!(off_revision.xp(SETTINGS), Xp::Unsupported);
        assert!(!off_revision.compact(Settings::default()).contains("XP"));
    }
}
