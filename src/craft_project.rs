use std::{fs::OpenOptions, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    currency_exchange::{self as exchange, Cache, Pair, Units, Workspace},
    item_inspection::ItemSnapshot,
    storage,
};

const MAX_PROJECTS: usize = 12;
const MAX_ATTEMPTS: usize = 100;
const MAX_STEPS: usize = 12;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn name(text: &str, caption: &str) -> io::Result<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 120 || text.chars().any(char::is_control) {
        return Err(invalid(format!("Enter {caption} in 1–120 characters.")));
    }
    Ok(text.into())
}

pub fn item(text: &str) -> io::Result<ItemSnapshot> {
    ItemSnapshot::parse(text).map_err(|error| invalid(error.to_string()))
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Material {
    name: String,
    count: u32,
}

fn materials(text: &str) -> io::Result<Vec<Material>> {
    let mut result: Vec<Material> = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let (count, label) = line.split_once(char::is_whitespace).ok_or_else(|| {
            invalid("Use one quantity and material per line, for example 2 Exalted Orb.")
        })?;
        let count = count
            .parse::<u32>()
            .ok()
            .filter(|count| (1..=1_000_000).contains(count))
            .ok_or_else(|| invalid("Use a whole material quantity from 1 to 1,000,000."))?;
        let label = name(label, "a material name")?;
        if result.len() >= 20
            || result
                .iter()
                .any(|entry| exchange::market_eq(&entry.name, &label))
        {
            return Err(invalid(
                "Enter up to 20 different materials. Combine repeated names.",
            ));
        }
        result.push(Material { name: label, count });
    }
    Ok(result)
}

fn materials_text(materials: &[Material]) -> String {
    materials
        .iter()
        .map(|material| format!("{} {}", material.count, material.name))
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Step {
    name: String,
    materials: Vec<Material>,
    success: Option<usize>,
    retry: Option<usize>,
}

fn steps(text: &str) -> io::Result<Vec<Step>> {
    let rows: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if !(1..=MAX_STEPS).contains(&rows.len()) {
        return Err(invalid("Enter 1–12 recipe steps."));
    }
    rows.iter().enumerate().map(|(index, line)| {
        let error = || invalid(format!(
            "Step {} needs four fields: action | materials | success | retry. Use a step number or Done for each branch.",
            index + 1
        ));
        let fields = line.split('|').map(str::trim).collect::<Vec<_>>();
        let [action, input, success, retry] = fields.as_slice() else {
            return Err(error());
        };
        let branch = |label: &str| {
            if label.eq_ignore_ascii_case("Done") {
                Ok(None)
            } else {
                label.parse::<usize>().ok()
                    .and_then(|position| position.checked_sub(1))
                    .filter(|&position| position < rows.len())
                    .map(Some).ok_or_else(error)
            }
        };
        let used = if *input == "-" {
            Vec::new()
        } else {
            materials(&input.replace(',', "\n"))?
        };
        if used.is_empty() && *input != "-" {
            return Err(invalid(format!(
                "Step {} needs material quantities. Use - for a step with no materials.", index + 1
            )));
        }
        Ok(Step {
            name: name(action, "a step name")?,
            materials: used,
            success: branch(success)?,
            retry: branch(retry)?,
        })
    }).collect()
}

fn branch_name(branch: Option<usize>) -> String {
    branch.map_or_else(|| "Done".into(), |index| (index + 1).to_string())
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum QuoteSource {
    #[default]
    Manual,
    Exchange(u64),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Valuation {
    value: u128,
    source: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CostLine {
    material: Material,
    quote: Option<Valuation>,
}

#[derive(Default)]
pub struct Quotes {
    manual: Workspace,
    cache: Cache,
}

impl Quotes {
    pub fn load(root: Option<&Path>) -> (Self, Option<String>) {
        let manual = Workspace::load(root);
        let cache = Cache::load(root);
        let error = match (manual.is_err(), cache.is_err()) {
            (true, true) => Some("Could not load saved quotes or exchange hours."),
            (true, false) => Some("Could not load saved manual quotes."),
            (false, true) => Some("Could not load cached exchange hours."),
            _ => None,
        };
        (
            Self {
                manual: manual.unwrap_or_default(),
                cache: cache.unwrap_or_default(),
            },
            error.map(str::to_string),
        )
    }

    pub fn hours(&self) -> impl Iterator<Item = u64> + '_ {
        self.cache.hours().rev()
    }

    fn value(&self, plan: &Plan, material: &Material) -> Option<Valuation> {
        let budget = plan.budget.as_ref()?;
        if exchange::market_eq(&material.name, &budget.unit) {
            return Some(Valuation {
                value: Units::normalize(material.count, 1, 1),
                source: "Budget currency".into(),
            });
        }
        let pair = Pair::new(&budget.league, &material.name, &budget.unit).ok()?;
        let (given, received, source) = match budget.source {
            QuoteSource::Manual => {
                let quote = self.manual.manual(&pair)?;
                let (given, received) = quote.amounts(&pair)?;
                (
                    given.scaled(),
                    received.scaled(),
                    format!(
                        "Manual · {} · {} · {}",
                        quote.pair.league,
                        exchange::utc(quote.at),
                        quote.note
                    ),
                )
            }
            QuoteSource::Exchange(hour) => {
                let (given, received) = self.cache.hour(hour)?.supported_volumes(&pair)?;
                (
                    given.into(),
                    received.into(),
                    format!(
                        "GGG completed hour · {} · {}",
                        pair.league,
                        exchange::utc(hour)
                    ),
                )
            }
        };
        (given > 0 && received > 0).then(|| Valuation {
            value: Units::normalize(material.count, given, received),
            source,
        })
    }

    fn costs(&self, plan: &Plan, materials: Vec<Material>) -> Vec<CostLine> {
        materials
            .into_iter()
            .map(|material| CostLine {
                quote: self.value(plan, &material),
                material,
            })
            .collect()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Budget {
    league: String,
    unit: String,
    cap: Units,
    base_paid: Option<Units>,
    candidate: Option<(String, Units)>,
    source: QuoteSource,
}

#[derive(Default)]
pub struct Form {
    pub target: String,
    pub base: String,
    pub recipe: String,
    pub owned: String,
    pub trade: bool,
    pub league: String,
    pub unit: String,
    pub cap: String,
    pub base_paid: String,
    pub offer: String,
    pub price: String,
    pub source: QuoteSource,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Plan {
    target: String,
    base: String,
    steps: Vec<Step>,
    owned: Vec<Material>,
    budget: Option<Budget>,
}

fn optional_units(text: &str) -> io::Result<Option<Units>> {
    if text.trim().is_empty() {
        Ok(None)
    } else {
        Units::parse(text).map(Some)
    }
}

impl Plan {
    fn from_form(form: Form) -> io::Result<Self> {
        let budget = if form.trade {
            let candidate = if form.offer.trim().is_empty() && form.price.trim().is_empty() {
                None
            } else {
                Some((
                    name(&form.offer, "the comparable item or listing")?,
                    Units::parse(&form.price)?,
                ))
            };
            Some(Budget {
                league: name(&form.league, "the exact PoE 2 league")?,
                unit: name(&form.unit, "the budget currency")?,
                cap: Units::parse(&form.cap)
                    .map_err(|error| invalid(format!("Spend cap. {error}")))?,
                base_paid: optional_units(&form.base_paid)?,
                candidate,
                source: form.source,
            })
        } else {
            None
        };
        let target = name(&form.target, "a project target")?;
        Ok(Self {
            target,
            base: item(&form.base)?.raw().into(),
            steps: steps(&form.recipe)?,
            owned: materials(&form.owned)?,
            budget,
        })
    }

    pub fn budget_unit(&self) -> Option<&str> {
        self.budget.as_ref().map(|budget| budget.unit.as_str())
    }

    pub fn is_trade(&self) -> bool {
        self.budget.is_some()
    }

    pub fn form(&self) -> Form {
        let mut form = Form {
            target: self.target.clone(),
            base: self.base.clone(),
            owned: materials_text(&self.owned),
            recipe: self
                .steps
                .iter()
                .map(|step| {
                    let inputs = if step.materials.is_empty() {
                        "-".into()
                    } else {
                        materials_text(&step.materials).replace('\n', ", ")
                    };
                    format!(
                        "{} | {} | {} | {}",
                        step.name,
                        inputs,
                        branch_name(step.success),
                        branch_name(step.retry)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n"),
            ..Form::default()
        };
        if let Some(budget) = &self.budget {
            form.trade = true;
            form.league.clone_from(&budget.league);
            form.unit.clone_from(&budget.unit);
            form.cap = budget.cap.text();
            form.base_paid = budget.base_paid.map(Units::text).unwrap_or_default();
            if let Some((label, price)) = &budget.candidate {
                form.offer.clone_from(label);
                form.price = price.text();
            }
            form.source = budget.source;
        }
        form
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub enum Outcome {
    Success,
    Retry,
}

impl Outcome {
    fn label(self) -> &'static str {
        match self {
            Self::Success => "Success",
            Self::Retry => "Retry",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Attempt {
    step: usize,
    after: String,
    outcome: Outcome,
    next: Option<usize>,
    spent: Option<Units>,
    used: Vec<CostLine>,
    at: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Project {
    pub plan: Plan,
    attempts: Vec<Attempt>,
}

impl Project {
    pub fn title(&self) -> &str {
        &self.plan.target
    }

    fn next(&self) -> Option<usize> {
        self.attempts.last().map_or(Some(0), |attempt| attempt.next)
    }

    pub fn active(&self) -> bool {
        self.next().is_some()
    }

    pub fn has_attempts(&self) -> bool {
        !self.attempts.is_empty()
    }

    fn current(&self) -> &str {
        self.attempts
            .last()
            .map_or(&self.plan.base, |attempt| &attempt.after)
    }

    pub fn default_inputs(&self) -> String {
        self.next()
            .and_then(|index| self.plan.steps.get(index))
            .map(|step| materials_text(&step.materials))
            .unwrap_or_default()
    }

    fn record(
        &mut self,
        after: &str,
        inputs: &str,
        spent: &str,
        outcome: Outcome,
        quotes: &Quotes,
    ) -> io::Result<()> {
        let index = self.next().ok_or_else(|| invalid("This recipe is complete. Undo the last record to correct it, or start a new project."))?;
        let step = self
            .plan
            .steps
            .get(index)
            .ok_or_else(|| invalid("The saved next step is invalid."))?;
        if self.attempts.len() >= MAX_ATTEMPTS {
            return Err(invalid(
                "This project has 100 attempts. Start a new project from the resulting item to continue.",
            ));
        }
        let previous = item(self.current())?;
        let result = item(after)?;
        let same_base = match (&previous.base, &result.base) {
            (Some(before), Some(after)) => before.value.eq_ignore_ascii_case(&after.value),
            _ => true,
        };
        if !same_base || previous.class.value != result.class.value {
            return Err(invalid(
                "The copied result belongs to a different item class or base. Copy the item from this attempt.",
            ));
        }
        let consumed = if inputs.trim() == "-" {
            Vec::new()
        } else if inputs.trim().is_empty() {
            return Err(invalid(
                "Enter the materials actually consumed. Use - if you consumed none.",
            ));
        } else {
            materials(inputs)?
        };
        let spent = if self.plan.budget.is_some() {
            optional_units(spent)?
        } else {
            None
        };
        self.attempts.push(Attempt {
            step: index,
            after: result.raw().into(),
            outcome,
            next: match outcome {
                Outcome::Success => step.success,
                Outcome::Retry => step.retry,
            },
            spent,
            used: quotes.costs(&self.plan, consumed),
            at: exchange::now(),
        });
        Ok(())
    }

    pub fn report(&self, quotes: &Quotes) -> String {
        let mut report = vec![self.title().to_string()];
        let next = self
            .next()
            .and_then(|index| self.plan.steps.get(index).map(|step| (index, step)));
        if let Some((index, step)) = next {
            report.push(format!(
                "NEXT · Step {}: {}\nSuccess → {}   |   Retry → {}",
                index + 1,
                step.name,
                branch_name(step.success),
                branch_name(step.retry)
            ));
        } else {
            report.push("RECIPE COMPLETE".into());
        }
        report.push(format!("Current item · {}", item_name(self.current())));
        if let Some(latest) = self.attempts.last() {
            report.push(format!(
                "Last recorded · Step {} · {}",
                latest.step + 1,
                latest.outcome.label()
            ));
        }
        let needs = next.map(|(_, step)| {
            step.materials
                .iter()
                .filter_map(|entry| {
                    let owned = self
                        .plan
                        .owned
                        .iter()
                        .find(|owned| exchange::market_eq(&owned.name, &entry.name))
                        .map_or(0, |owned| owned.count);
                    let count = entry.count.saturating_sub(owned);
                    (count > 0).then(|| Material {
                        count,
                        name: entry.name.clone(),
                    })
                })
                .collect::<Vec<_>>()
        });
        if let Some(budget) = &self.plan.budget {
            self.budget_report(&mut report, budget, needs.as_deref(), quotes);
        } else {
            report
                .push("\nSSF · Planning and recorded consumption use material quantities.".into());
        }
        report.push(format!(
            "\nCURRENTLY OWNED · {}\nUpdate these quantities in Plan & Budget after your inventory changes.",
            material_summary(&self.plan.owned)
        ));
        if let Some((_, step)) = next {
            report.push(format!(
                "Next attempt uses · {}",
                material_summary(&step.materials)
            ));
            report.push(format!(
                "Still needed for next attempt · {}",
                material_summary(needs.as_deref().unwrap_or_default())
            ));
        }
        let mut totals: Vec<Material> = Vec::new();
        for line in self.attempts.iter().flat_map(|attempt| &attempt.used) {
            let material = &line.material;
            if let Some(entry) = totals
                .iter_mut()
                .find(|entry| exchange::market_eq(&entry.name, &material.name))
            {
                entry.count += material.count;
            } else {
                totals.push(material.clone());
            }
        }
        report.push(format!(
            "Recorded materials consumed · {}",
            material_summary(&totals)
        ));
        report.push("\nATTEMPT HISTORY · MOST RECENT FIRST".into());
        if self.attempts.is_empty() {
            report.push(
                "No attempts recorded. Copy the resulting item after you craft in PoE 2.".into(),
            );
        }
        for (index, attempt) in self.attempts.iter().enumerate().rev() {
            let step = self
                .plan
                .steps
                .get(attempt.step)
                .map_or("Unknown step", |step| &step.name);
            report.push(format!(
                "\n#{} · {} · {} · {}\nResult · {}",
                index + 1,
                attempt.outcome.label(),
                step,
                exchange::utc(attempt.at),
                item_name(&attempt.after)
            ));
            if let Some(budget) = &self.plan.budget {
                report.push(format!(
                    "Actual paid · {}",
                    price(attempt.spent.map(Units::scaled), &budget.unit)
                ));
                report.extend(cost_details(&attempt.used, &budget.unit));
            } else {
                report.push(format!(
                    "Used · {}",
                    material_summary(
                        &attempt
                            .used
                            .iter()
                            .map(|line| line.material.clone())
                            .collect::<Vec<_>>()
                    )
                ));
            }
        }
        report.push(format!("\nCURRENT ITEM COPY\n{}", self.current()));
        report.join("\n")
    }

    fn budget_report(
        &self,
        report: &mut Vec<String>,
        budget: &Budget,
        needs: Option<&[Material]>,
        quotes: &Quotes,
    ) {
        let unit = &budget.unit;
        let cap = budget.cap.scaled();
        let mut paid = [budget.base_paid]
            .into_iter()
            .chain(self.attempts.iter().map(|attempt| attempt.spent));
        let outlay = paid.try_fold(0, |total, entry| entry.map(|units| total + units.scaled()));
        let missing = usize::from(budget.base_paid.is_none())
            + self
                .attempts
                .iter()
                .filter(|attempt| attempt.spent.is_none())
                .count();
        let recorded_total = budget
            .base_paid
            .into_iter()
            .chain(self.attempts.iter().filter_map(|attempt| attempt.spent))
            .map(Units::scaled)
            .sum::<u128>();
        let remaining = outlay.map(|amount| cap.saturating_sub(amount));
        report.push(format!(
            "\nBUDGET · {} · Cap {}",
            budget.league,
            price(Some(cap), unit)
        ));
        if let Some(actual) = outlay {
            report.push(format!("Actual outlay · {}", price(Some(actual), unit)));
            if actual > cap {
                report.push(format!(
                    "Over your cap by {}",
                    price(Some(actual - cap), unit)
                ));
            }
        } else {
            report.push(format!(
                "Actual outlay incomplete · {} recorded; {missing} unknown payment(s)",
                price(Some(recorded_total), unit)
            ));
        }
        report.push(format!("Remaining budget · {}", price(remaining, unit)));
        let next_costs = needs.map(|needs| {
            let lines = quotes.costs(&self.plan, needs.to_vec());
            let cost = lines.iter().try_fold(0, |total, line| {
                line.quote.as_ref().map(|quote| total + quote.value)
            });
            report.push(format!(
                "Estimated next attempt · buying what’s still needed: {}",
                price(cost, unit)
            ));
            if let (Some(outlay), Some(cost)) = (outlay, cost) {
                report.push(format!("Next attempt · {}", cap_status(cap, outlay, cost)));
            }
            lines
        });
        if let Some((label, asking)) = &budget.candidate {
            let asking = asking.scaled();
            report.push(format!(
                "Buy alternative · {label} · {}",
                price(Some(asking), unit)
            ));
            if let Some(outlay) = outlay {
                report.push(format!(
                    "Buy alternative · {}",
                    cap_status(cap, outlay, asking)
                ));
            }
        }
        if let Some(lines) = next_costs {
            report.extend(cost_details(&lines, unit));
        }
        report.push(
            "Comparison uses cash still needed for one attempt and the listed asking price. Retry odds, later steps, and sale proceeds are unknown; no total finishing cost is assumed.".into()
        );
    }
}

fn cap_status(cap: u128, outlay: u128, cost: u128) -> &'static str {
    if outlay + cost > cap {
        "Exceeds remaining budget"
    } else {
        "Fits remaining budget"
    }
}

fn material_summary(materials: &[Material]) -> String {
    if materials.is_empty() {
        "None".into()
    } else {
        materials_text(materials).replace('\n', " · ")
    }
}

fn cost_details(lines: &[CostLine], unit: &str) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let Material { name, count } = &line.material;
            match &line.quote {
                Some(quote) => format!(
                    "{count} {name} · {} · {}",
                    price(Some(quote.value), unit),
                    quote.source
                ),
                None => format!("{count} {name} · No matching quote"),
            }
        })
        .collect()
}

fn price(value: Option<u128>, unit: &str) -> String {
    value.map_or_else(
        || "Unknown".into(),
        |value| format!("{} {unit}", Units::total_text(value)),
    )
}

pub fn item_name(raw: &str) -> String {
    item(raw).map_or_else(
        |_| "Item unavailable".into(),
        |item| match item.base {
            Some(base) if base.value != item.name.value => {
                format!("{} · {}", item.name.value, base.value)
            }
            _ => item.name.value,
        },
    )
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Book {
    revision: u64,
    pub active: Option<usize>,
    pub projects: Vec<Project>,
}

impl Book {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        match path {
            Some(path) => Ok(storage::read(path)?.unwrap_or_default()),
            None => Ok(Self::default()),
        }
    }

    fn change(
        &mut self,
        path: Option<&Path>,
        edit: impl FnOnce(&mut Self) -> io::Result<()>,
    ) -> io::Result<()> {
        let path =
            path.ok_or_else(|| invalid("Open a campaign profile before saving projects."))?;
        let lock = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        if Self::load(Some(path))?.revision != self.revision {
            return Err(invalid(
                "Projects changed in another window. Reopen Settings to load the latest ledger.",
            ));
        }
        let mut changed = self.clone();
        edit(&mut changed)?;
        changed.revision += 1;
        storage::write(path, &changed)?;
        *self = changed;
        Ok(())
    }

    pub fn save(
        &mut self,
        path: Option<&Path>,
        index: Option<usize>,
        form: Form,
    ) -> io::Result<usize> {
        let plan = Plan::from_form(form)?;
        let position = index.unwrap_or(self.projects.len());
        self.change(path, |book| {
            if let Some(index) = index {
                let project = &mut book.projects[index];
                let context = |plan: &Plan| plan.budget.as_ref().map(|budget| (budget.league.clone(), budget.unit.clone()));
                if project.has_attempts()
                    && (project.plan.base != plan.base || project.plan.steps != plan.steps || context(&project.plan) != context(&plan))
                {
                    return Err(invalid("The base, recipe, league and budget currency are fixed after an attempt. Start another project to change them."));
                }
                project.plan = plan;
            } else {
                if book.projects.len() >= MAX_PROJECTS {
                    return Err(invalid("This profile already has 12 projects."));
                }
                book.projects.push(Project { plan, attempts: Vec::new() });
            }
            book.active = Some(position);
            Ok(())
        })?;
        Ok(position)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        path: Option<&Path>,
        index: usize,
        after: &str,
        inputs: &str,
        spent: &str,
        outcome: Outcome,
        quotes: &Quotes,
    ) -> io::Result<()> {
        self.change(path, |book| {
            book.projects[index].record(after, inputs, spent, outcome, quotes)?;
            book.active = Some(index);
            Ok(())
        })
    }

    pub fn undo(&mut self, path: Option<&Path>, index: usize) -> io::Result<()> {
        self.change(path, |book| {
            book.projects[index]
                .attempts
                .pop()
                .ok_or_else(|| invalid("There is no attempt to undo."))?;
            book.active = Some(index);
            Ok(())
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::currency_exchange::ManualQuote;

    pub const BASE: &str =
        "Item Class: Bows\nRarity: Normal\nFixture Longbow\n--------\nItem Level: 72";
    pub const AFTER: &str = "Item Class: Bows\nRarity: Rare\nFixture Storm\nFixture Longbow\n--------\nItem Level: 72\n--------\nAdds 1 to 4 Cold Damage";
    pub const RECIPE: &str =
        "Add modifier | 2 Chaos Orb | Done | 2\nFinish | 2 Chaos Orb | Done | 2";

    pub fn manual(root: &Path, rate: &str, note: &str) -> io::Result<()> {
        let pair = Pair::new("Fixture League", "Exalted Orb", "Chaos Orb")?;
        let quote = ManualQuote::new(pair, rate, "1", note, 1_800_000_000)?;
        Workspace::load(Some(root))?.record(Some(root), exchange::Form::default(), Some(quote))
    }

    #[test]
    fn restores_failed_attempt_prices_and_input_and_reverses_records() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!(
            "craft-ledger-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_nanos()
        ));
        std::fs::create_dir(&root)?;
        let path = root.join("projects.json");
        manual(&root, "2", "First fixture quote")?;
        let quotes = Quotes::load(Some(&root)).0;
        let mut book = Book::load(Some(&path))?;
        let stale = book.clone();
        let form = Form {
            target: "Fixture cold bow".into(),
            base: BASE.into(),
            recipe: RECIPE.into(),
            owned: "1 Chaos Orb".into(),
            trade: true,
            league: "Fixture League".into(),
            unit: "Exalted Orb".into(),
            cap: "10".into(),
            base_paid: "3".into(),
            offer: "Fixture alternative bow".into(),
            price: "6".into(),
            ..Form::default()
        };
        let index = book.save(Some(&path), None, form)?;
        let mut stale = stale;
        assert!(stale.change(Some(&path), |_| Ok(())).is_err());
        book.record(
            Some(&path),
            index,
            AFTER,
            "2 Chaos Orb",
            "2",
            Outcome::Retry,
            &quotes,
        )?;
        let mut restored = Book::load(Some(&path))?;
        assert_eq!(restored.active, Some(index));
        let project = &restored.projects[index];
        assert_eq!(project.next(), Some(1));
        assert_eq!(project.current(), AFTER);
        let report = project.report(&quotes);
        assert!(report.contains("Actual outlay · 5 Exalted Orb"));
        assert!(report.contains("Remaining budget · 5 Exalted Orb"));
        assert!(report.contains("Still needed for next attempt · 1 Chaos Orb"));
        assert!(report.contains("buying what’s still needed: 2 Exalted Orb"));
        assert!(report.contains("Next attempt · Fits remaining budget"));
        assert!(report.contains("Buy alternative · Exceeds remaining budget"));
        assert!(report.contains("2 Chaos Orb · 4 Exalted Orb · Manual · Fixture League"));
        assert!(report.contains("First fixture quote"));
        manual(&root, "3", "Changed fixture quote")?;
        let quotes = Quotes::load(Some(&root)).0;
        let report = project.report(&quotes);
        assert!(report.contains("buying what’s still needed: 3 Exalted Orb"));
        assert!(report.contains("2 Chaos Orb · 4 Exalted Orb · Manual"));
        assert!(report.contains("First fixture quote"));
        assert!(report.contains("Changed fixture quote"));
        assert!(
            restored
                .record(
                    Some(&path),
                    index,
                    "not an item",
                    "3 Chaos Orb",
                    "0",
                    Outcome::Success,
                    &quotes
                )
                .is_err()
        );
        assert_eq!(restored.projects[index].attempts.len(), 1);
        restored.undo(Some(&path), index)?;
        let restored = Book::load(Some(&path))?;
        assert_eq!(restored.projects[index].current(), BASE);
        assert_eq!(restored.projects[index].next(), Some(0));
        assert!(
            restored.projects[index]
                .report(&quotes)
                .contains("Actual outlay · 3 Exalted Orb")
        );
        std::fs::remove_file(&path)?;
        std::fs::remove_file(path.with_extension("lock"))?;
        std::fs::remove_file(root.join("currency-quotes.json"))?;
        std::fs::remove_file(root.join("currency-quotes.lock"))?;
        std::fs::remove_dir(root)
    }

    #[test]
    fn distinguishes_unknown_inputs_and_offline_ssf_progress() -> io::Result<()> {
        let quotes = Quotes::default();
        let form = Form {
            target: "Fixture cold bow".into(),
            base: BASE.into(),
            recipe: RECIPE.into(),
            trade: true,
            league: "Fixture League".into(),
            unit: "Exalted Orb".into(),
            cap: "10".into(),
            ..Form::default()
        };
        let mut project = Project {
            plan: Plan::from_form(form)?,
            attempts: Vec::new(),
        };
        project.record(AFTER, "1 Chaos Orb", "", Outcome::Retry, &quotes)?;
        let report = project.report(&quotes);
        assert!(report.contains("Actual outlay incomplete · 0 Exalted Orb recorded; 2 unknown"));
        assert!(report.contains("Remaining budget · Unknown"));
        assert!(report.contains("buying what’s still needed: Unknown"));
        assert!(report.contains("No matching quote"));
        let mut form = project.plan.form();
        form.trade = false;
        form.recipe = "Reroll | 1 Chaos Orb | 2 | 1\nReview result | - | Done | Done".into();
        project.plan = Plan::from_form(form)?;
        project.attempts.clear();
        project.record(AFTER, "1 Chaos Orb", "", Outcome::Success, &quotes)?;
        assert!(project.report(&quotes).contains("SSF · Planning"));
        assert!(
            project
                .report(&quotes)
                .contains("Recorded materials consumed · 1 Chaos Orb")
        );
        project.record(AFTER, "-", "", Outcome::Success, &quotes)?;
        assert!(!project.active());
        assert!(project.report(&quotes).contains("RECIPE COMPLETE"));
        assert!(!project.report(&quotes).contains("Exalted Orb"));
        assert!(steps("Reroll | 1 Chaos Orb | 3 | 1").is_err());
        assert!(materials("2 Chaos Orb\n3 chaos orb").is_err());
        assert_eq!(cap_status(5, 6, 0), "Exceeds remaining budget");
        Ok(())
    }

    #[test]
    fn uses_the_selected_completed_hour_and_league() -> io::Result<()> {
        let hour = 1_800_000_000;
        let snapshot = serde_json::json!({
            "hours": { hour.to_string(): { "markets": [{
                "league": "Fixture League",
                "currencies": [exchange::COMMON[0].1, exchange::COMMON[2].1],
                "volumes": [12, 6]
            }] }}
        });
        let quotes = Quotes {
            cache: serde_json::from_value(snapshot)?,
            ..Quotes::default()
        };
        let mut plan = Plan::from_form(Form {
            target: "Fixture bow".into(),
            base: BASE.into(),
            recipe: RECIPE.into(),
            trade: true,
            league: "Fixture League".into(),
            unit: "Exalted Orb".into(),
            cap: "6".into(),
            base_paid: "0".into(),
            source: QuoteSource::Exchange(hour),
            ..Form::default()
        })?;
        let material = Material {
            name: "Chaos Orb".into(),
            count: 2,
        };
        let value = quotes.value(&plan, &material).unwrap();
        assert_eq!(Units::total_text(value.value), "4");
        assert!(value.source.contains("GGG completed hour · Fixture League"));
        let budget = plan.budget.as_mut().unwrap();
        budget.league = "Different Fixture League".into();
        assert!(quotes.value(&plan, &material).is_none());
        Ok(())
    }
}
