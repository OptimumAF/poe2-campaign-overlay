use std::{collections::BTreeMap, fmt::Write};

pub const INPUT_LIMIT: usize = 4096;
pub const EMPTY: &str = "Skill:\nQuest Spirit:\nGear Spirit:\nOther Spirit:\nTotal Spirit:\nReserved Spirit:\nBase cost:\nIn-game cost:\nFlat adjustment:\nCost multiplier %:\nIncreased reservation %:\nMore reservation %:\nIncreased efficiency %:\nMore efficiency %:\nAttributes:\nRequired attributes:\nWeapon types:\nAllowed weapons:\nSupport status:\nUnverified interaction:";
pub const MODEL: &str = "0.5.5 flat reservation · PoB2 formula";

const SCALE: i128 = 10_000;
const MAX_AMOUNT: i64 = 1_000_000;
const ATTRIBUTES: [&str; 3] = ["Strength", "Dexterity", "Intelligence"];

#[derive(Default)]
pub struct SetDraft {
    current: Option<String>,
    trial: Option<String>,
    previewing: bool,
}

impl SetDraft {
    pub fn text(&self) -> &str {
        let draft = if self.previewing {
            &self.trial
        } else {
            &self.current
        };
        draft.as_deref().unwrap_or(EMPTY)
    }

    pub fn previewing(&self) -> bool {
        self.previewing
    }

    pub fn save(&mut self, text: String) {
        let draft = if self.previewing {
            &mut self.trial
        } else {
            &mut self.current
        };
        *draft = Some(text);
    }

    pub fn toggle_preview(&mut self) {
        if !self.previewing && self.trial.is_none() {
            self.trial = Some(
                self.text()
                    .lines()
                    .map(|line| {
                        if line
                            .split_once(':')
                            .is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case("In-game cost"))
                        {
                            "In-game cost:"
                        } else {
                            line
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        self.previewing = !self.previewing;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cost {
    rounded: i64,
    rounded_up: i64,
}

#[derive(Debug, Default)]
struct Adjustments {
    flat: i64,
    multiplier: Option<i128>,
    increased: i128,
    more: i128,
    efficiency: i128,
    efficiency_more: i128,
}

impl Adjustments {
    fn estimate(&self, base: i64) -> Cost {
        let combined = i128::from((base + self.flat).max(0));
        // Unit percent factors use hundredths of a percent. Keep the quotient
        // exact through the final whole-Spirit rounding.
        let numerator = combined
            * self.multiplier.unwrap_or(SCALE)
            * (SCALE + self.increased)
            * (SCALE + self.more);
        let denominator = SCALE * (SCALE + self.efficiency) * (SCALE + self.efficiency_more);
        Cost {
            rounded: ((numerator + denominator / 2) / denominator) as i64,
            rounded_up: ((numerator + denominator - 1) / denominator) as i64,
        }
    }
}

#[derive(Debug)]
pub struct Inputs {
    skill: String,
    sources: [Option<i64>; 3],
    total: Option<i64>,
    reserved: Option<i64>,
    reservations: Vec<(String, i64)>,
    base: Option<i64>,
    in_game: Option<i64>,
    adjustments: Adjustments,
    attributes: Option<[i64; 3]>,
    required_attributes: Option<[i64; 3]>,
    weapon: String,
    allowed_weapons: String,
    support: String,
    interaction: String,
}

fn optional_amount(value: Option<&str>, min: i64) -> Result<Option<i64>, &'static str> {
    value
        .map(|text| {
            text.parse::<i64>()
                .ok()
                .filter(|value| (min..=MAX_AMOUNT).contains(value))
                .ok_or("Enter a whole Spirit amount in range, or leave the field blank.")
        })
        .transpose()
}

fn percent(value: Option<&str>, min: i128) -> Result<Option<i128>, &'static str> {
    value
        .map(|text| {
            let negative = text.starts_with('-');
            let unsigned = text.trim_start_matches(['-', '+']);
            if text.len() - unsigned.len() > 1 {
                return Err("Enter a percentage with up to two decimal places.");
            }
            let (whole, fractional) = unsigned.split_once('.').unwrap_or((unsigned, ""));
            if fractional.len() > 2
                || !whole.bytes().all(|c| c.is_ascii_digit())
                || !fractional.bytes().all(|c| c.is_ascii_digit())
                || whole.is_empty() && fractional.is_empty()
            {
                return Err("Enter a percentage with up to two decimal places.");
            }
            let whole = if whole.is_empty() {
                0
            } else {
                whole
                    .parse::<i128>()
                    .ok()
                    .filter(|v| *v <= 1_000)
                    .ok_or("Percentage is outside the supported range.")?
            };
            let fraction = fractional.parse::<i128>().unwrap_or(0)
                * if fractional.len() == 1 { 10 } else { 1 };
            let result = (whole * 100 + fraction) * if negative { -1 } else { 1 };
            if (min..=100_000).contains(&result) {
                Ok(result)
            } else {
                Err("Percentage is outside the supported range.")
            }
        })
        .transpose()
}

fn triple(value: Option<&str>) -> Result<Option<[i64; 3]>, &'static str> {
    value
        .map(|row| {
            let values = row
                .split(|c: char| c.is_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .map(|s| {
                    s.parse::<i64>()
                        .ok()
                        .filter(|value| (0..=MAX_AMOUNT).contains(value))
                })
                .collect::<Option<Vec<_>>>();
            values
                .and_then(|values| values.try_into().ok())
                .ok_or("Enter Strength, Dexterity, Intelligence as three whole numbers.")
        })
        .transpose()
}

fn support_state(text: &str) -> String {
    text.split_once(',')
        .map_or(text, |(state, _)| state)
        .trim()
        .to_ascii_lowercase()
}

impl Inputs {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.encode_utf16().take(INPUT_LIMIT + 1).count() > INPUT_LIMIT {
            return Err("Spirit notes exceed 4,096 characters.".into());
        }
        let mut fields = BTreeMap::new();
        let mut reservations = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let number = i + 1;
            let (key, value) = line
                .split_once(':')
                .ok_or_else(|| format!("Line {number} needs a field name followed by a colon."))?;
            let key = key.trim().to_ascii_lowercase();
            if key == "reserved" {
                let (name, amount) = value.rsplit_once('=').ok_or_else(|| {
                    format!("Line {number}. Enter Reserved: skill name = amount.")
                })?;
                let name = name.trim();
                let amount = optional_amount(Some(amount.trim()), 0)
                    .map_err(|error| format!("Line {number} · {error}"))?
                    .expect("an entered amount is present");
                if name.is_empty() {
                    return Err(format!(
                        "Line {number}. Enter a skill name for this reservation."
                    ));
                }
                reservations.push((name.to_owned(), amount));
                continue;
            }
            if !EMPTY
                .lines()
                .any(|known| known.trim_end_matches(':').eq_ignore_ascii_case(&key))
            {
                return Err(format!("Line {number} uses an unknown field."));
            }
            if fields.insert(key, value.trim()).is_some() {
                return Err(format!("Line {number} repeats a field."));
            }
        }
        let get = |key: &str| {
            fields
                .get(&key.to_ascii_lowercase())
                .copied()
                .filter(|s| !matches!(*s, "" | "?"))
        };
        let words = |key| get(key).unwrap_or_default().to_owned();
        let amount = |key, min| optional_amount(get(key), min).map_err(|e| format!("{key} · {e}"));
        let pct = |key, min| percent(get(key), min).map_err(|e| format!("{key} · {e}"));
        let attrs = |key| triple(get(key)).map_err(|e| format!("{key} · {e}"));

        let support = words("Support status");
        if !support.is_empty()
            && !matches!(
                support_state(&support).as_str(),
                "compatible" | "incompatible" | "none" | "unverified"
            )
        {
            return Err("Support status · Enter compatible, incompatible, none, or unverified. Add details after a comma.".into());
        }
        for key in ["Weapon types", "Allowed weapons"] {
            if get(key).is_some_and(|types| types.split(',').any(|weapon| weapon.trim().is_empty()))
            {
                return Err(format!(
                    "{key} · Separate each type with a comma and omit empty entries."
                ));
            }
        }
        Ok(Self {
            skill: words("Skill"),
            sources: [
                amount("Quest Spirit", 0)?,
                amount("Gear Spirit", 0)?,
                amount("Other Spirit", 0)?,
            ],
            total: amount("Total Spirit", 0)?,
            reserved: amount("Reserved Spirit", 0)?,
            reservations,
            base: amount("Base cost", 0)?,
            in_game: amount("In-game cost", 0)?,
            adjustments: Adjustments {
                flat: amount("Flat adjustment", -MAX_AMOUNT)?.unwrap_or(0),
                multiplier: pct("Cost multiplier %", 0)?,
                increased: pct("Increased reservation %", -SCALE)?.unwrap_or(0),
                more: pct("More reservation %", -SCALE)?.unwrap_or(0),
                efficiency: pct("Increased efficiency %", 1 - SCALE)?.unwrap_or(0),
                efficiency_more: pct("More efficiency %", 1 - SCALE)?.unwrap_or(0),
            },
            attributes: attrs("Attributes")?,
            required_attributes: attrs("Required attributes")?,
            weapon: words("Weapon types"),
            allowed_weapons: words("Allowed weapons"),
            support,
            interaction: words("Unverified interaction"),
        })
    }

    pub fn report(&self, character: &str, set: usize, preview: bool) -> String {
        let character = if character.trim().is_empty() {
            "Unnamed character"
        } else {
            character.trim()
        };
        let skill = if self.skill.is_empty() {
            "Skill not entered"
        } else {
            &self.skill
        };
        let set = if set == 0 { "I" } else { "II" };
        let mode = if preview {
            "What-if preview"
        } else {
            "Entered setup"
        };
        let mut report = format!("{character} · Weapon set {set} · {mode}\n{skill}\n");

        let sources = self.sources.into_iter().sum::<Option<i64>>();
        let total = self.total.or(sources);
        let listed = (!self.reservations.is_empty()).then(|| {
            self.reservations
                .iter()
                .map(|(_, amount)| amount)
                .sum::<i64>()
        });
        let reserved = self.reserved.or(listed);
        // A skill that is already active is omitted from the other skills' total.
        let available = total
            .zip(reserved)
            .map(|(total, reserved)| total - reserved);
        let estimate = self.base.map(|base| self.adjustments.estimate(base));
        let effective = self.in_game.or(estimate.map(|cost| cost.rounded));
        let headroom = available.zip(effective).map(|(free, cost)| free - cost);
        let rounding_at_limit = self.in_game.is_none()
            && available
                .zip(estimate)
                .is_some_and(|(free, cost)| free >= cost.rounded && free < cost.rounded_up);

        let mut requirements = String::new();
        let (attr_blocked, attr_unknown) = self.attributes_report(&mut requirements);
        let (weapon_blocked, weapon_unknown) = self.weapon_report(&mut requirements);
        let support_state = support_state(&self.support);
        let support_blocked = support_state == "incompatible";
        let support_unknown = matches!(support_state.as_str(), "" | "unverified");
        let _ = writeln!(
            requirements,
            "Support compatibility · {}",
            if self.support.is_empty() {
                "Unknown"
            } else {
                &self.support
            }
        );
        if !self.interaction.is_empty() {
            let _ = writeln!(
                requirements,
                "Unverified interaction · {}",
                self.interaction
            );
        }
        let uncertain =
            attr_unknown || weapon_unknown || support_unknown || !self.interaction.is_empty();
        if attr_blocked || weapon_blocked || support_blocked {
            report.push_str("\nA requirement is unmet. See the checks below.\n");
        }
        match headroom {
            Some(n) if n < 0 && available.is_some_and(|free| free < 0) => report.push_str("\nOther reservations already exceed total Spirit. Verify those values.\n"),
            Some(n) if n < 0 => {
                let basis = if self.in_game.is_some() { "in-game cost" } else { "modeled cost" };
                let _ = writeln!(report, "\nSpirit shortfall · {} using the {basis}", -n);
            }
            Some(_) if rounding_at_limit => report.push_str("\nRounding could decide whether the skill fits. Enter its in-game cost.\n"),
            Some(_) if uncertain => report.push_str("\nThe entered cost fits the budget. Some activation checks need more information.\n"),
            Some(_) => report.push_str("\nThe entered cost fits the Spirit budget.\n"),
            None => report.push_str("\nSpirit budget incomplete. Enter the total, other reservations, and at least one cost.\n"),
        }

        report.push_str("\nSpirit budget\n");
        for (label, value) in ["Quest Spirit", "Gear Spirit", "Other Spirit"]
            .into_iter()
            .zip(self.sources)
        {
            amount_line(&mut report, label, value);
        }
        amount_line(&mut report, "Source sum", sources);
        amount_line(&mut report, "Total used", total);
        if let (Some(entered), Some(sum)) = (self.total, sources)
            && entered != sum
        {
            let _ = writeln!(
                report,
                "Entered total differs from source sum by {:+}.",
                entered - sum
            );
        } else if self.total.is_some() {
            report.push_str("Using the entered total.\n");
        }
        for (name, amount) in &self.reservations {
            amount_line(&mut report, &format!("Reserved by {name}"), Some(*amount));
        }
        amount_line(&mut report, "Other skills already reserved", reserved);
        if let (Some(entered), Some(listed)) = (self.reserved, listed)
            && entered != listed
        {
            let _ = writeln!(
                report,
                "Entered reserved total differs from the listed skills by {:+}.",
                entered - listed
            );
        }
        amount_line(&mut report, "Available before this skill", available);
        amount_line(&mut report, "Headroom after this skill", headroom);

        report.push_str("\nReservation cost\n");
        amount_line(&mut report, "Selected skill base cost", self.base);
        let a = &self.adjustments;
        let _ = writeln!(
            report,
            "Flat adjustment · {:+}\nCost multiplier · {}\nIncreased / more reservation · {} / {}\nIncreased / more efficiency · {} / {}",
            a.flat,
            format_pct(a.multiplier.unwrap_or(SCALE)),
            format_pct(a.increased),
            format_pct(a.more),
            format_pct(a.efficiency),
            format_pct(a.efficiency_more)
        );
        amount_line(&mut report, "Calculated cost", estimate.map(|c| c.rounded));
        amount_line(&mut report, "Entered in-game cost", self.in_game);
        amount_line(&mut report, "Effective cost used", effective);
        if let (Some(observed), Some(calculated)) = (self.in_game, estimate)
            && observed != calculated.rounded
        {
            let _ = writeln!(
                report,
                "Difference · {:+} in-game vs. calculated. Budget uses the in-game value.",
                observed - calculated.rounded
            );
        }
        if let Some(cost) = estimate.filter(|c| c.rounded != c.rounded_up) {
            let _ = writeln!(
                report,
                "Rounding up would cost {}. Check the skill's in-game value near this boundary.",
                cost.rounded_up
            );
        }
        let _ = writeln!(
            report,
            "Model · {MODEL}\nBlank cost adjustments use neutral values."
        );
        let _ = write!(report, "\nActivation checks\n{requirements}");
        report
    }

    fn attributes_report(&self, out: &mut String) -> (bool, bool) {
        let Some((current, required)) = self.attributes.zip(self.required_attributes) else {
            out.push_str("Attributes · Unknown. Enter current and required Str, Dex, Int.\n");
            return (false, true);
        };
        let mut blocked = false;
        for (name, (have, need)) in ATTRIBUTES
            .into_iter()
            .zip(current.into_iter().zip(required))
        {
            let short = if have < need {
                blocked = true;
                format!(" · short by {}", need - have)
            } else {
                String::new()
            };
            let _ = writeln!(out, "{name} · {have} / {need}{short}");
        }
        (blocked, false)
    }

    fn weapon_report(&self, out: &mut String) -> (bool, bool) {
        if self.allowed_weapons.eq_ignore_ascii_case("any") {
            out.push_str("Weapon restriction · None entered for this skill.\n");
            return (false, false);
        }
        if self.weapon.is_empty() || self.allowed_weapons.is_empty() {
            out.push_str("Weapon restriction · Unknown. Enter equipped and allowed types, or Any for no restriction.\n");
            return (false, true);
        }
        let allowed = self
            .allowed_weapons
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let equipped = self
            .weapon
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty());
        let matches = allowed.clone().any(|name| {
            equipped
                .clone()
                .any(|weapon| name.eq_ignore_ascii_case(weapon))
        });
        let verdict = if matches { "Met" } else { "Unmet" };
        let _ = writeln!(
            out,
            "Weapon restriction · {verdict} · equipped {} · allowed {}",
            self.weapon, self.allowed_weapons
        );
        (!matches, false)
    }
}

fn amount_line(report: &mut String, label: &str, amount: Option<i64>) {
    match amount {
        Some(amount) => {
            let _ = writeln!(report, "{label} · {amount}");
        }
        None => {
            let _ = writeln!(report, "{label} · Unknown");
        }
    }
}

fn format_pct(value: i128) -> String {
    let value = (value as f64) / 100.0;
    format!("{value}%")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    // Synthetic 0.5.5 setup reproducing the budget in ticket #35.
    pub(crate) const CASE_055: &str = "Skill: Ghost Dance\nQuest Spirit: 30\nGear Spirit: 33\nOther Spirit: 0\nReserved: Other active skill = 30\nBase cost: 30\nIncreased efficiency %: 8\nMore efficiency %: -20\nRequired attributes: 0 20 20\nAttributes: 30 30 30\nAllowed weapons: Any\nSupport status: none";

    #[test]
    fn reports_thirty_three_free_for_a_thirty_five_spirit_skill() {
        let input = Inputs::parse(CASE_055).unwrap();
        let report = input.report("Test Ranger", 0, false);
        for expected in [
            "Test Ranger · Weapon set I · Entered setup",
            "Spirit shortfall · 2 using the modeled cost",
            "Total used · 63",
            "Reserved by Other active skill · 30",
            "Available before this skill · 33",
            "Selected skill base cost · 30",
            "Calculated cost · 35",
            "Effective cost used · 35",
            "Headroom after this skill · -2",
            MODEL,
        ] {
            assert!(report.contains(expected), "Missing {expected}");
        }
        let edited = CASE_055.replace("More efficiency %: -20", "More efficiency %: 0");
        let what_if = Inputs::parse(&edited)
            .unwrap()
            .report("Test Ranger", 0, true);
        assert!(what_if.contains("Calculated cost · 28"));
        assert!(what_if.contains("Headroom after this skill · 5"));
    }

    #[test]
    fn matches_pob2_rounding_and_reports_a_boundary_sensitive_result() {
        let test = |input: &str| {
            let input = Inputs::parse(input).unwrap();
            input.adjustments.estimate(input.base.unwrap())
        };
        // Confirmed against Ghost Dance in the 0.5.5 PoB2 engine.
        assert_eq!(
            test("Base cost: 30\nIncreased efficiency %: 30"),
            Cost {
                rounded: 23,
                rounded_up: 24
            }
        );
        assert_eq!(
            test("Base cost: 30\nIncreased efficiency %: 20"),
            Cost {
                rounded: 25,
                rounded_up: 25
            }
        );
        assert_eq!(
            test("Base cost: 30\nIncreased reservation %: 15"),
            Cost {
                rounded: 35,
                rounded_up: 35
            }
        );
        assert_eq!(
            test(
                "Base cost: 30\nFlat adjustment: 5\nCost multiplier %: 110.25\nMore reservation %: -20"
            ),
            Cost {
                rounded: 31,
                rounded_up: 31
            }
        );
        let near = Inputs::parse(
            "Total Spirit: 23\nReserved Spirit: 0\nBase cost: 30\nIncreased efficiency %: 30",
        )
        .unwrap()
        .report("", 0, false);
        assert!(near.contains("Rounding could decide whether the skill fits"));
        assert!(near.contains("Rounding up would cost 24"));
    }

    #[test]
    fn distinguishes_requirements_and_an_observed_cost_that_differs() {
        let notes = "Skill: Test Skill\nTotal Spirit: 80\nReserved Spirit: 44\nReserved: Test Buff = 40\nBase cost: 30\nIn-game cost: 31\nAttributes: 50, 19, 12\nRequired attributes: 50, 20, 20\nWeapon types: Wand\nAllowed weapons: Bow, Crossbow\nSupport status: incompatible, Test support requires a melee attack\nUnverified interaction: cost depends on companion count";
        let report = Inputs::parse(notes)
            .unwrap()
            .report("Test Ranger", 1, false);
        for expected in [
            "Weapon set II",
            "Calculated cost · 30",
            "Entered in-game cost · 31",
            "Headroom after this skill · 5",
            "Entered reserved total differs from the listed skills by +4",
            "Difference · +1 in-game vs. calculated",
            "Dexterity · 19 / 20 · short by 1",
            "Intelligence · 12 / 20 · short by 8",
            "Weapon restriction · Unmet · equipped Wand",
            "Support compatibility · incompatible",
            "Unverified interaction · cost depends on companion count",
        ] {
            assert!(report.contains(expected), "Missing {expected}");
        }
        let observed = Inputs::parse("Total Spirit: 40\nReserved Spirit: 10\nIn-game cost: 30")
            .unwrap()
            .report("", 1, false);
        assert!(observed.contains("Headroom after this skill · 0"));
        assert!(observed.contains("Calculated cost · Unknown"));
    }

    #[test]
    fn separates_weapon_set_drafts_and_removes_old_observation_from_a_new_preview() {
        let mut sets: [SetDraft; 2] = Default::default();
        let configured = format!("{CASE_055}\nIn-game cost: 36");
        sets[0].save(configured.clone());
        sets[1].save("Skill: Test Set II\nBase cost: 22".into());
        sets[0].toggle_preview();
        assert!(sets[0].previewing());
        assert!(!sets[0].text().contains("In-game cost: 36"));
        assert!(sets[0].text().contains("In-game cost:"));
        sets[0].save("Skill: Test Preview\nBase cost: 29".into());
        sets[0].toggle_preview();
        assert_eq!(sets[0].text(), configured);
        assert!(sets[1].text().contains("Test Set II"));
        sets[0].toggle_preview();
        assert!(sets[0].text().contains("Test Preview"));
    }

    #[test]
    fn rejects_invalid_values_and_keeps_missing_totals_unknown() {
        for invalid in [
            "More efficiency %: -100",
            "Cost multiplier %: 103.125",
            "Base cost: -1",
            "Reserved: missing number",
            "Support status: unclear",
            "Attributes: 10, 20",
        ] {
            assert!(Inputs::parse(invalid).is_err(), "{invalid}");
        }
        let missing = Inputs::parse("Quest Spirit: 30\nGear Spirit: 0\nBase cost: 30")
            .unwrap()
            .report("", 0, false);
        assert!(missing.contains("Total used · Unknown"));
        assert!(missing.contains("Available before this skill · Unknown"));
    }
}
