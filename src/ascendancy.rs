use std::{collections::BTreeMap, fs::OpenOptions, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{campaign_edition::paired_file, storage};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    Sekhemas,
    Chaos,
}

impl Trial {
    pub const ALL: [Self; 2] = [Self::Sekhemas, Self::Chaos];

    pub fn title(self) -> &'static str {
        match self {
            Self::Sekhemas => "Act 2 · Trial of the Sekhemas",
            Self::Chaos => "Act 3 · Trial of Chaos",
        }
    }

    fn details(self) -> &'static str {
        match self {
            Self::Sekhemas => {
                "Finish the first floor by defeating Rattlecage. Use the Altar of Ascendancy in the reward room. Choose your class there if this is your first Ascendancy."
            }
            Self::Chaos => {
                "Finish all four quest rounds. Use the Ascendancy altar in the reward room after the final boss. In a party, you need to be in the instance when that boss dies."
            }
        }
    }

    fn next(self, stage: Stage, deferred: bool) -> &'static str {
        if deferred {
            return match (self, stage) {
                (Self::Sekhemas, Stage::Seeking) => {
                    "When ready, return to the Traitor's Passage waypoint to find Balbala."
                }
                (Self::Chaos, Stage::Seeking) => {
                    "When ready, return to the Chimeral Wetlands waypoint to find Xyclucian."
                }
                (Self::Sekhemas, _) => {
                    "When ready, use the Trial of the Sekhemas waypoint, or travel there from the Ardura Caravan's Desert Map."
                }
                (Self::Chaos, _) => {
                    "When ready, return to the Temple of Chaos waypoint. In 0.5.5 a run you left can resume in the same room."
                }
            };
        }
        match (self, stage) {
            (Self::Sekhemas, Stage::Seeking) => {
                "Defeat Balbala in Traitor's Passage and collect Balbala's Barya."
            }
            (Self::Chaos, Stage::Seeking) => {
                "Defeat Xyclucian in Chimeral Wetlands and collect the Chimeral Inscribed Ultimatum."
            }
            (Self::Sekhemas, Stage::Token) => {
                "Speak to Zarka at the Ardura Caravan if needed. Use the Desert Map, place the Barya in the Relic Altar and speak to Balbala."
            }
            (Self::Chaos, Stage::Token) => {
                "Enter the Temple of Chaos from Chimeral Wetlands. Place the Chimeral Inscribed Ultimatum in the Temple Offering."
            }
            (_, Stage::Attempting) => {
                "Finish the trial, use the Ascendancy altar and verify your new point total before recording it here."
            }
            (Self::Sekhemas, Stage::Retry) => {
                "Return to the Sekhemas waypoint. If your quest Barya is missing, ask Balbala at the entrance for another."
            }
            (Self::Chaos, Stage::Retry) => {
                "Return to the Temple of Chaos waypoint. Ask the Trialmaster at the entrance to replace your failed quest Ultimatum."
            }
            (_, Stage::Claimed) => {
                "Choose the other campaign trial if its token still shows a point reward."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[default]
    Seeking,
    Token,
    Attempting,
    Retry,
    Claimed,
}

impl Stage {
    fn label(self) -> &'static str {
        match self {
            Self::Seeking => "Looking for token",
            Self::Token => "Token ready",
            Self::Attempting => "Trial started",
            Self::Retry => "Retry needed",
            Self::Claimed => "Claim recorded",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct Progress {
    pub trial: Option<Trial>,
    pub deferred: bool,
    sekhemas: Stage,
    chaos: Stage,
    pub points: Option<u8>,
}

#[derive(Clone, Copy)]
pub enum Change {
    Choose(Trial),
    Advance(Option<u8>),
    Fail,
    ToggleDeferred,
    Correct(Option<u8>),
}

pub const TOTALS: [Option<u8>; 6] = [None, Some(0), Some(2), Some(4), Some(6), Some(8)];

impl Progress {
    pub fn stage(self) -> Stage {
        match self.trial {
            Some(Trial::Sekhemas) => self.sekhemas,
            Some(Trial::Chaos) => self.chaos,
            None => Stage::Seeking,
        }
    }

    pub fn can_attempt(self) -> bool {
        self.trial.is_some() && self.stage() != Stage::Claimed && self.points.is_none_or(|n| n < 4)
    }

    pub fn report(self) -> String {
        if self.points.is_some_and(|n| n >= 4) {
            return "The campaign pairs are covered. Use Later trial tiers to review the remaining points, or correct the total below.".into();
        }
        let Some(trial) = self.trial else {
            return "Choose a trial to plan your first campaign attempt. If you've already earned points, record the total from your Passive Skill Tree.".into();
        };
        let stage = self.stage();
        let state = if self.deferred {
            "Deferred"
        } else {
            stage.label()
        };
        let next = trial.next(stage, self.deferred);
        if stage == Stage::Claimed {
            return format!("{state}  ·  {}\r\n\r\nNext · {next}", trial.title());
        }
        format!(
            "{state}  ·  {}\r\n\r\nNext · {next}\r\n\r\n{}\r\n\r\nBefore entering, check that your token says the trial grants Ascendancy Skill Points.",
            trial.title(),
            trial.details(),
        )
    }

    fn apply(&mut self, change: Change) -> Result<&'static str, &'static str> {
        match change {
            Change::Choose(trial) => {
                if self.trial != Some(trial) {
                    self.trial = Some(trial);
                    self.deferred = false;
                }
                return Ok("Trial selection saved.");
            }
            Change::Correct(points) if TOTALS.contains(&points) => {
                let marked_paths = [self.sekhemas, self.chaos]
                    .into_iter()
                    .filter(|stage| *stage == Stage::Claimed)
                    .count() as u8;
                if points.unwrap_or(0) < marked_paths * 2 {
                    for stage in [&mut self.sekhemas, &mut self.chaos] {
                        if *stage == Stage::Claimed {
                            *stage = Stage::Seeking;
                        }
                    }
                }
                self.points = points;
                return Ok("Point total saved from your correction.");
            }
            _ => {}
        }
        if !self.can_attempt() {
            return Err("Choose a campaign trial with a point reward before recording an attempt.");
        }
        if matches!(change, Change::ToggleDeferred) {
            self.deferred = !self.deferred;
            return Ok(if self.deferred {
                "Trial deferred. Your current step is saved."
            } else {
                "Trial resumed."
            });
        }
        if self.deferred {
            return Err("Resume the deferred trial first.");
        }
        let stage = match self.trial {
            Some(Trial::Sekhemas) => &mut self.sekhemas,
            Some(Trial::Chaos) => &mut self.chaos,
            None => return Err("Choose a trial first."),
        };
        let (next, message) = match (change, *stage) {
            (Change::Advance(_), Stage::Seeking | Stage::Retry) => {
                (Stage::Token, "Trial token recorded.")
            }
            (Change::Advance(_), Stage::Token) => (Stage::Attempting, "Trial attempt recorded."),
            (Change::Fail, Stage::Attempting) => (
                Stage::Retry,
                "Failed attempt recorded. See the retry step above.",
            ),
            (Change::Advance(Some(total @ (2 | 4))), Stage::Attempting)
                if self.points.is_none_or(|current| total == current + 2) =>
            {
                self.points = Some(total);
                (
                    Stage::Claimed,
                    "Altar claim recorded from the total you entered.",
                )
            }
            (Change::Advance(_), Stage::Attempting) => {
                return Err(
                    "After the altar grants points, select the new total. If no points were granted, leave the recorded total as it is.",
                );
            }
            _ => return Err("That action is unavailable at this trial step."),
        };
        *stage = next;
        Ok(message)
    }
}

pub const LATER: &str = "Later tiers · Early Access 0.5.5\r\n\r\n    Second pair by the same route · A two-floor Djinn Barya or a seven-round Inscribed Ultimatum can qualify.\r\n\r\n    Points 5–6 · Complete three Sekhemas floors or ten Chaos rounds with an eligible regular token.\r\n\r\n    Points 7–8 · Complete four Sekhemas floors or defeat the Trialmaster behind the door that takes all three Fate fragments. In 0.5.5, continue an eligible ten-round Chaos run for Fate fragments.\r\n\r\n    Read the token tooltip for eligibility and use the altar after a qualifying run. Record your actual total in the Passive Skill Tree.";

#[derive(Default, Deserialize, Serialize)]
#[serde(transparent)]
struct Profiles(BTreeMap<String, Progress>);

impl Profiles {
    fn read(path: &Path) -> io::Result<Self> {
        let profiles: Self = storage::read(path)?.unwrap_or_default();
        if profiles
            .0
            .values()
            .any(|record| !TOTALS.contains(&record.points))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid saved Ascendancy point total.",
            ));
        }
        Ok(profiles)
    }
}

pub fn load(profile: &Path, actor: &str) -> io::Result<Progress> {
    let path = paired_file(profile, "ascendancy");
    Ok(Profiles::read(&path)?
        .0
        .get(&actor.to_lowercase())
        .copied()
        .unwrap_or_default())
}

pub fn edit(profile: &Path, actor: &str, change: Change) -> io::Result<(Progress, &'static str)> {
    if actor.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Choose a character first.",
        ));
    }
    let path = paired_file(profile, "ascendancy");
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.lock()?;
    let mut profiles = Profiles::read(&path)?;
    let record = profiles.0.entry(actor.to_lowercase()).or_default();
    let status = record
        .apply(change)
        .map_err(|message| io::Error::new(io::ErrorKind::InvalidInput, message))?;
    let result = *record;
    storage::write(&path, &profiles)?;
    Ok((result, status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_explicit_new_grant_advances_the_campaign_total() {
        let mut progress = Progress::default();
        progress.apply(Change::Correct(Some(0))).unwrap();
        progress.apply(Change::Choose(Trial::Sekhemas)).unwrap();
        assert!(
            progress.apply(Change::Advance(Some(2))).is_ok(),
            "record token"
        );
        assert_eq!(progress.points, Some(0));
        progress.apply(Change::Advance(None)).unwrap();
        assert!(
            progress.apply(Change::Advance(Some(0))).is_err(),
            "ineligible clear"
        );
        assert!(
            progress.apply(Change::Advance(Some(4))).is_err(),
            "skip a pair"
        );
        progress.apply(Change::Fail).unwrap();
        assert_eq!(progress.points, Some(0));
        assert!(progress.report().contains("ask Balbala"));
        progress.apply(Change::ToggleDeferred).unwrap();
        assert!(progress.report().contains("waypoint"));
        assert!(progress.apply(Change::Advance(Some(2))).is_err());
        progress.apply(Change::ToggleDeferred).unwrap();
        progress.apply(Change::Advance(None)).unwrap();
        progress.apply(Change::Advance(None)).unwrap();
        progress.apply(Change::Advance(Some(2))).unwrap();
        assert_eq!(progress.points, Some(2));
        assert_eq!(progress.stage(), Stage::Claimed);
        assert!(
            progress.apply(Change::Advance(Some(4))).is_err(),
            "repeat claim"
        );

        progress.apply(Change::Choose(Trial::Chaos)).unwrap();
        progress.apply(Change::Advance(None)).unwrap();
        progress.apply(Change::Advance(None)).unwrap();
        progress.apply(Change::Advance(Some(4))).unwrap();
        assert_eq!(progress.points, Some(4));
        assert!(!progress.can_attempt());

        progress.apply(Change::Correct(Some(0))).unwrap();
        assert_eq!(progress.stage(), Stage::Seeking);
        assert_eq!(progress.points, Some(0));
        assert!(progress.can_attempt());
    }
}
