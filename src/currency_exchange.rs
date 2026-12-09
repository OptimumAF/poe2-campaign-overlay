use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io::{self, Read},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::FileTimeToSystemTime,
};

use crate::{
    public_http::{self, Service},
    storage,
};

pub const HOUR: u64 = 3600;
const SCALE: u64 = 100_000_000;
const MAX_INPUT: u64 = 1_000_000_000 * SCALE;
const MIN_VOLUME: u64 = 5;
const CACHE_HOURS: usize = 8;
const MAX_REPLY: usize = 8 * 1024 * 1024;
const MAX_CACHE: usize = 32 * 1024 * 1024;
const CACHE: &str = "currency-exchange-cache.json";
const MANUAL: &str = "currency-quotes.json";

// Base identities are exact. A Greater Chaos Orb is a separate market.
pub const COMMON: [(&str, &str); 8] = [
    (
        "Exalted Orb",
        "Metadata/Items/Currency/CurrencyAddModToRare",
    ),
    ("Divine Orb", "Metadata/Items/Currency/CurrencyModValues"),
    ("Chaos Orb", "Metadata/Items/Currency/CurrencyRerollRare"),
    (
        "Greater Chaos Orb",
        "Metadata/Items/Currency/CurrencyRerollRare2",
    ),
    (
        "Greater Exalted Orb",
        "Metadata/Items/Currency/CurrencyAddModToRare2",
    ),
    (
        "Perfect Exalted Orb",
        "Metadata/Items/Currency/CurrencyAddModToRare3",
    ),
    ("Vaal Orb", "Metadata/Items/Currency/CurrencyCorrupt"),
    (
        "Orb of Annulment",
        "Metadata/Items/Currency/CurrencyRemoveMod",
    ),
];

fn base_id(name: &str) -> Option<&str> {
    COMMON
        .iter()
        .find_map(|(label, id)| label.eq_ignore_ascii_case(name).then_some(*id))
        .or_else(|| name.starts_with("Metadata/Items/").then_some(name))
}

fn name_of(id: &str) -> &str {
    COMMON
        .iter()
        .find_map(|(label, base)| (*base == id).then_some(*label))
        .unwrap_or(id)
}

pub(crate) fn market_eq(a: &str, b: &str) -> bool {
    match (base_id(a), base_id(b)) {
        (Some(left), Some(right)) => left == right,
        (None, None) => a.eq_ignore_ascii_case(b),
        _ => false,
    }
}

fn bounded_text(value: &str, max: usize, error: &str) -> io::Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > max || value.chars().any(char::is_control) {
        return Err(invalid(error));
    }
    Ok(value.to_owned())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

fn bounded_read<T: DeserializeOwned + Default>(path: &Path, limit: usize) -> io::Result<T> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::other(
            "The local currency file exceeds its size limit.",
        ));
    }
    Ok(serde_json::from_slice(&bytes)?)
}

fn lock(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn hour_boundary(time: u64) -> u64 {
    time - time % HOUR
}

pub fn utc(time: u64) -> String {
    let ticks = time
        .checked_add(11_644_473_600)
        .and_then(|time| time.checked_mul(10_000_000));
    if let Some(ticks) = ticks {
        let file = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        let mut date = SYSTEMTIME::default();
        if unsafe { FileTimeToSystemTime(&file, &mut date) } != 0 {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02} UTC",
                date.wYear, date.wMonth, date.wDay, date.wHour, date.wMinute
            );
        }
    }
    "Time unavailable".into()
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Units(u64);

impl Units {
    pub fn parse(text: &str) -> io::Result<Self> {
        let error = || {
            invalid(
                "Enter a non-negative amount up to 1,000,000,000 with up to eight decimal places.",
            )
        };
        let (whole, fraction) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
        if (whole.is_empty() && fraction.is_empty())
            || fraction.len() > 8
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|byte| byte.is_ascii_digit())
        {
            return Err(error());
        }
        let whole: u64 = if whole.is_empty() {
            0
        } else {
            whole.parse().map_err(|_| error())?
        };
        let fraction_value: u64 = if fraction.is_empty() {
            0
        } else {
            fraction.parse().map_err(|_| error())?
        };
        let scaled = whole
            .checked_mul(SCALE)
            .and_then(|whole| {
                whole.checked_add(fraction_value * 10_u64.pow(8 - fraction.len() as u32))
            })
            .filter(|&value| value <= MAX_INPUT)
            .ok_or_else(error)?;
        Ok(Self(scaled))
    }

    pub fn text(self) -> String {
        Self::total_text(self.scaled())
    }

    pub fn scaled(self) -> u128 {
        self.0.into()
    }

    pub fn total_text(scaled: u128) -> String {
        format_ratio(scaled, SCALE.into())
    }

    pub fn normalize(count: u32, given: u128, received: u128) -> u128 {
        let numerator = u128::from(count) * received * u128::from(SCALE);
        // Round once per recorded line. Keep a positive value distinguishable
        // from zero even below the precision used for budgets.
        ((numerator + given / 2) / given).max(1)
    }
}

fn format_ratio(numerator: u128, denominator: u128) -> String {
    let mut whole = numerator / denominator;
    let mut rest = numerator % denominator;
    let mut fraction = 0;
    // Divide before carrying each digit. Multiplying the original numerator
    // by the display scale can overflow even for supported market volumes.
    for _ in 0..8 {
        rest *= 10;
        fraction = fraction * 10 + rest / denominator;
        rest %= denominator;
    }
    if rest >= denominator.div_ceil(2) {
        fraction += 1;
        if fraction == u128::from(SCALE) {
            whole += 1;
            fraction = 0;
        }
    }
    if fraction == 0 {
        if whole == 0 && numerator != 0 {
            "<0.00000001".into()
        } else {
            whole.to_string()
        }
    } else {
        format!("{whole}.{:08}", fraction)
            .trim_end_matches('0')
            .into()
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pair {
    pub league: String,
    pub give: String,
    pub receive: String,
}

impl Pair {
    pub fn new(league: &str, give: &str, receive: &str) -> io::Result<Self> {
        let league = bounded_text(league, 120, "Choose or enter the exact PoE 2 league.")?;
        let give = bounded_text(give, 256, "Enter the currency you give.")?;
        let receive = bounded_text(receive, 256, "Enter the currency you receive.")?;
        if market_eq(&give, &receive) {
            return Err(invalid("Choose two different currencies."));
        }
        Ok(Self {
            league,
            give,
            receive,
        })
    }

    fn direction(&self, other: &Self) -> Option<bool> {
        if !self.league.eq_ignore_ascii_case(&other.league) {
            None
        } else if market_eq(&self.give, &other.give) && market_eq(&self.receive, &other.receive) {
            Some(false)
        } else if market_eq(&self.give, &other.receive) && market_eq(&self.receive, &other.give) {
            Some(true)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Source {
    #[default]
    Manual,
    History,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Form {
    pub league: String,
    pub give: String,
    pub receive: String,
    pub quantity: String,
    pub source: Source,
    pub selected_hour: Option<u64>,
}

impl Default for Form {
    fn default() -> Self {
        Self {
            league: String::new(),
            give: "Exalted Orb".into(),
            receive: "Divine Orb".into(),
            quantity: "1".into(),
            source: Source::Manual,
            selected_hour: None,
        }
    }
}

impl Form {
    pub fn pair(&self) -> io::Result<Pair> {
        Pair::new(&self.league, &self.give, &self.receive)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ManualQuote {
    pub pair: Pair,
    pub given: Units,
    pub received: Units,
    pub note: String,
    pub at: u64,
}

impl ManualQuote {
    pub fn new(pair: Pair, given: &str, received: &str, note: &str, at: u64) -> io::Result<Self> {
        let given = Units::parse(given)?;
        let received = Units::parse(received)?;
        if given.0 == 0 || received.0 == 0 {
            return Err(invalid(
                "A manual quote needs a positive amount on each side.",
            ));
        }
        let note = if note.trim().is_empty() {
            "Player entered".into()
        } else {
            bounded_text(note, 100, "Use a short source label for the manual quote.")?
        };
        Ok(Self {
            pair,
            given,
            received,
            note,
            at,
        })
    }

    pub fn amounts(&self, pair: &Pair) -> Option<(Units, Units)> {
        let inverted = pair.direction(&self.pair)?;
        Some(if inverted {
            (self.received, self.given)
        } else {
            (self.given, self.received)
        })
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Workspace {
    pub form: Form,
    quotes: Vec<ManualQuote>,
}

impl Workspace {
    pub fn load(root: Option<&Path>) -> io::Result<Self> {
        root.map_or_else(
            || Ok(Self::default()),
            |root| bounded_read(&root.join(MANUAL), 512 * 1024),
        )
    }

    pub fn record(
        &mut self,
        root: Option<&Path>,
        form: Form,
        quote: Option<ManualQuote>,
    ) -> io::Result<()> {
        if let Some(root) = root {
            let path = root.join(MANUAL);
            let _guard = lock(&path)?;
            let mut saved = Self::load(Some(root))?;
            saved.apply(form, quote);
            storage::write(&path, &saved)?;
            *self = saved;
        } else {
            self.apply(form, quote);
        }
        Ok(())
    }

    fn apply(&mut self, form: Form, quote: Option<ManualQuote>) {
        self.form = form;
        if let Some(quote) = quote {
            self.quotes
                .retain(|other| quote.pair.direction(&other.pair).is_none());
            self.quotes.insert(0, quote);
            self.quotes.truncate(100);
        }
    }

    pub fn manual(&self, pair: &Pair) -> Option<&ManualQuote> {
        self.quotes
            .iter()
            .find(|quote| pair.direction(&quote.pair).is_some())
    }
}

fn conversions(pair: &Pair, quantity: Units, given: u64, received: u64) -> String {
    format!(
        "{} × {} ≈ {} × {}\r\n\r\n1 {} ≈ {} × {}\r\n1 {} ≈ {} × {}",
        quantity.text(),
        pair.give,
        format_ratio(
            u128::from(quantity.0) * u128::from(received),
            u128::from(SCALE) * u128::from(given)
        ),
        pair.receive,
        pair.give,
        format_ratio(received.into(), given.into()),
        pair.receive,
        pair.receive,
        format_ratio(given.into(), received.into()),
        pair.give,
    )
}

pub fn manual_report(
    pair: &Pair,
    quantity: Units,
    quote: Option<&ManualQuote>,
    time: u64,
) -> String {
    let Some(quote) = quote else {
        return "Enter both sides of a quote and choose Save manual quote. The result will show the value in both directions.".into();
    };
    let Some((given, received)) = quote
        .amounts(pair)
        .filter(|(given, received)| given.0 > 0 && received.0 > 0)
    else {
        return "The saved manual quote is invalid. Enter a new positive quote for this pair."
            .into();
    };
    let age = if time.saturating_sub(quote.at) >= 24 * HOUR {
        " · older than 24 hours"
    } else {
        ""
    };
    format!(
        "Manual quote · PoE 2 · {}{age}\r\n{} · Recorded {}\r\n{} × {} for {} × {}\r\n\r\n{}",
        pair.league,
        quote.note,
        utc(quote.at),
        given.text(),
        pair.give,
        received.text(),
        pair.receive,
        conversions(pair, quantity, given.0, received.0),
    )
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Market {
    league: String,
    currencies: [String; 2],
    volumes: [Option<u64>; 2],
}

#[derive(Deserialize)]
struct MarketResponse {
    league: String,
    market_pair: [String; 2],
    volume_traded: BTreeMap<String, u64>,
}

#[derive(Deserialize)]
struct HourResponse {
    next_change_id: u64,
    markets: Vec<MarketResponse>,
}

#[derive(Deserialize, Serialize)]
pub struct Hour {
    markets: Vec<Market>,
}

impl Hour {
    fn parse(bytes: &[u8], requested: u64) -> io::Result<Option<Self>> {
        let parsed: HourResponse = serde_json::from_slice(bytes)?;
        if parsed.next_change_id == requested {
            return Ok(None);
        }
        if parsed.next_change_id != requested + HOUR {
            return Err(invalid(
                "GGG returned a different hour. That hour may be outside its retained history.",
            ));
        }

        let mut seen = BTreeSet::new();
        let mut markets = Vec::with_capacity(parsed.markets.len());
        for row in parsed.markets {
            let [first, second] = row.market_pair;
            bounded_text(&row.league, 120, "GGG returned an invalid league name.")?;
            if first == second
                || [&first, &second].iter().any(|id| {
                    !id.starts_with("Metadata/Items/")
                        || id.len() > 256
                        || id.chars().any(char::is_control)
                })
            {
                return Err(invalid("GGG returned an invalid market identity."));
            }
            let (lower, upper) = if first < second {
                (&first, &second)
            } else {
                (&second, &first)
            };
            if !seen.insert((row.league.to_lowercase(), lower.clone(), upper.clone())) {
                return Err(invalid(
                    "GGG returned duplicate rows for a league and currency pair.",
                ));
            }
            markets.push(Market {
                league: row.league,
                volumes: [
                    row.volume_traded.get(&first).copied(),
                    row.volume_traded.get(&second).copied(),
                ],
                currencies: [first, second],
            });
        }
        Ok(Some(Self { markets }))
    }

    pub fn leagues(&self) -> Vec<&str> {
        self.markets
            .iter()
            .map(|row| row.league.as_str())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub fn currencies(&self, league: &str) -> Vec<&str> {
        self.markets
            .iter()
            .filter(|row| row.league.eq_ignore_ascii_case(league.trim()))
            .flat_map(|row| row.currencies.iter().map(|id| name_of(id)))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn volumes(&self, pair: &Pair) -> Result<(Option<u64>, Option<u64>), &'static str> {
        let (Some(give), Some(receive)) = (base_id(&pair.give), base_id(&pair.receive)) else {
            return Err("Choose a listed currency or enter its exact GGG base ID.");
        };
        let mut league_present = false;
        for market in &self.markets {
            if market.league.eq_ignore_ascii_case(&pair.league) {
                league_present = true;
                let [first, second] = market.currencies.each_ref();
                let [a, b] = market.volumes;
                if (first.as_str(), second.as_str()) == (give, receive) {
                    return Ok((a, b));
                }
                if (first.as_str(), second.as_str()) == (receive, give) {
                    return Ok((b, a));
                }
            }
        }
        if league_present {
            Err("This pair has no market row in the selected hour.")
        } else {
            Err(
                "This hour has no market data for the selected league. Check its name or load another completed hour.",
            )
        }
    }

    pub fn supported_volumes(&self, pair: &Pair) -> Option<(u64, u64)> {
        match self.volumes(pair).ok()? {
            (Some(given), Some(received)) if given.min(received) >= MIN_VOLUME => {
                Some((given, received))
            }
            _ => None,
        }
    }

    pub fn report(&self, hour: u64, pair: &Pair, quantity: Units, time: u64) -> String {
        let age = if time.saturating_sub(hour.saturating_add(HOUR)) >= 2 * HOUR {
            " · Stale"
        } else {
            ""
        };
        let title = format!(
            "GGG completed-hour average{age} · PoE 2 · {}\r\nHour starting {}",
            pair.league,
            utc(hour)
        );
        let details = match self.volumes(pair) {
            Err(error) => format!("Unavailable · {error}"),
            Ok((Some(given), Some(received))) => {
                let volume = format!(
                    "Traded volume · {given} × {} and {received} × {}",
                    pair.give, pair.receive
                );
                if given == 0 || received == 0 {
                    format!("{volume}\r\nUnavailable · At least one side has zero volume.")
                } else if given.min(received) < MIN_VOLUME {
                    format!(
                        "{volume}\r\nUnavailable · Thin market. Each side needs at least {MIN_VOLUME} traded units."
                    )
                } else {
                    format!(
                        "{volume}\r\nHistorical volume ratio for reference\r\n\r\n{}",
                        conversions(pair, quantity, given, received)
                    )
                }
            }
            Ok(_) => "Unavailable · GGG did not provide traded volume for both currencies.".into(),
        };
        format!("{title}\r\n{details}")
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Cache {
    hours: BTreeMap<u64, Hour>,
    retry_at: u64,
    pause_reason: String,
    failures: u8,
}

impl Cache {
    pub fn load(root: Option<&Path>) -> io::Result<Self> {
        root.map_or_else(
            || Ok(Self::default()),
            |root| bounded_read(&root.join(CACHE), MAX_CACHE),
        )
    }

    pub fn hour(&self, key: u64) -> Option<&Hour> {
        self.hours.get(&key)
    }

    pub fn hours(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.hours.keys().copied()
    }

    pub fn fetch(root: &Path, requested: u64) -> io::Result<String> {
        Self::fetch_with(root, requested, now(), |hour| {
            public_http::get(
                Service::CurrencyExchange,
                &format!("/api/currency-exchange/poe2/{hour}"),
                MAX_REPLY,
            )
        })
    }

    fn fetch_with(
        root: &Path,
        requested: u64,
        time: u64,
        get: impl FnOnce(u64) -> io::Result<public_http::Response>,
    ) -> io::Result<String> {
        if !requested.is_multiple_of(HOUR) || requested >= hour_boundary(time) {
            return Err(invalid("Choose an hour that has already ended."));
        }
        let path = root.join(CACHE);
        let _guard = lock(&path)?;
        let mut cache = Self::load(Some(root))?;
        if cache.hours.contains_key(&requested) {
            return Ok("Loaded the completed hour from the local cache.".into());
        }
        if cache.retry_at > time {
            return Err(invalid(format!(
                "{} Try again after {}.",
                cache.pause_reason,
                utc(cache.retry_at)
            )));
        }
        match get(requested) {
            Ok(reply) if reply.status == 200 => match Hour::parse(&reply.body, requested) {
                Ok(Some(hour)) => {
                    cache.hours.insert(requested, hour);
                    if cache.hours.len() > CACHE_HOURS
                        && let Some(oldest) =
                            cache.hours.keys().copied().find(|&hour| hour != requested)
                    {
                        cache.hours.remove(&oldest);
                    }
                    cache.retry_at = time.saturating_add(5);
                    cache.pause_reason = "A completed hour was just loaded.".into();
                    cache.failures = 0;
                    let bytes = serde_json::to_vec(&cache)?;
                    if bytes.len() > MAX_CACHE {
                        return Err(invalid(
                            "This hour would exceed the local cache size limit.",
                        ));
                    }
                    storage::write_bytes(&path, &bytes)?;
                    Ok("Completed hour loaded and saved locally.".into())
                }
                Ok(None) => {
                    cache.retry_at = hour_boundary(time) + HOUR;
                    cache.pause_reason =
                        "GGG has reached the end of its completed-hour stream.".into();
                    storage::write(&path, &cache)?;
                    Err(invalid(format!(
                        "{} Try again after {}.",
                        cache.pause_reason,
                        utc(cache.retry_at)
                    )))
                }
                Err(error) => cache.failed(
                    &path,
                    time,
                    None,
                    format!("Could not read the completed hour. {error}"),
                ),
            },
            Ok(reply) => {
                let reason = match reply.status {
                    404 => "That hour is unavailable in GGG's retained history.".to_owned(),
                    429 => "GGG is rate limiting exchange requests.".to_owned(),
                    status => format!("GGG did not return the requested hour (HTTP {status})."),
                };
                cache.failed(&path, time, reply.retry_after, reason)
            }
            Err(error) => cache.failed(
                &path,
                time,
                None,
                format!("Could not reach the GGG exchange. {error}"),
            ),
        }
    }

    fn failed(
        &mut self,
        path: &Path,
        time: u64,
        retry_after: Option<u64>,
        reason: String,
    ) -> io::Result<String> {
        let local_wait = 30 * (1_u64 << self.failures.min(5));
        self.failures = self.failures.saturating_add(1);
        self.retry_at = time.saturating_add(local_wait.max(retry_after.unwrap_or_default()));
        self.pause_reason = reason;
        storage::write(path, self)?;
        Err(invalid(format!(
            "{} Try again after {}.",
            self.pause_reason,
            utc(self.retry_at)
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    const SAMPLE_HOUR: u64 = 1_796_763_600;

    fn with_directory(test: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("poe2-currency-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&path)?;
        let result = test(&path);
        // Remove only files made by this fixture.
        for filename in [
            CACHE,
            MANUAL,
            "currency-exchange-cache.lock",
            "currency-quotes.lock",
        ] {
            let file = path.join(filename);
            if file.exists() {
                std::fs::remove_file(file)?;
            }
        }
        std::fs::remove_dir(&path)?;
        result
    }

    fn pair(league: &str) -> Pair {
        Pair::new(league, COMMON[0].0, COMMON[1].0).unwrap()
    }

    fn row(league: &str, left: usize, right: usize, given: u64, received: Option<u64>) -> Value {
        let give = COMMON[left].1;
        let receive = COMMON[right].1;
        let mut volumes = BTreeMap::from([(give, given)]);
        volumes.extend(received.map(|units| (receive, units)));
        json!({ "league": league, "market_pair": [give, receive], "volume_traded": volumes })
    }

    fn response(timestamp: u64, markets: Vec<Value>) -> public_http::Response {
        public_http::Response {
            status: 200,
            retry_after: None,
            body: json!({ "next_change_id": timestamp, "markets": markets })
                .to_string()
                .into_bytes(),
        }
    }

    #[test]
    fn manual_quotes_are_exact_until_display_and_persist_per_league_and_pair() -> io::Result<()> {
        with_directory(|path| {
            let form = Form {
                league: "Fixture League".into(),
                quantity: "12".into(),
                ..Form::default()
            };
            let pair = form.pair()?;
            let quote = ManualQuote::new(pair.clone(), "7", "2", "Fixture quote", SAMPLE_HOUR)?;
            Workspace::default().record(Some(path), form, Some(quote))?;
            let saved = Workspace::load(Some(path))?;
            let units = Units::parse(&saved.form.quantity)?;
            let observed = manual_report(&pair, units, saved.manual(&pair), SAMPLE_HOUR);
            assert!(observed.contains("12 × Exalted Orb ≈ 3.42857143 × Divine Orb"));
            assert!(observed.contains("1 Divine Orb ≈ 3.5 × Exalted Orb"));
            assert!(observed.contains("Fixture quote · Recorded 2026-12-08 21:00 UTC"));
            let inverse = Pair::new("fixture league", COMMON[1].0, COMMON[0].1)?;
            let observed = manual_report(
                &inverse,
                units,
                saved.manual(&inverse),
                SAMPLE_HOUR + 24 * HOUR,
            );
            assert!(observed.contains("12 × Divine Orb ≈ 42 ×"));
            assert!(observed.contains("older than 24 hours"));
            assert!(
                saved
                    .manual(&Pair::new("Other League", COMMON[0].0, COMMON[1].0)?)
                    .is_none()
            );
            assert!(ManualQuote::new(pair, "0", "10", "", SAMPLE_HOUR).is_err());
            Ok(())
        })
    }

    #[test]
    fn validates_amounts_and_never_rounds_an_intermediate() {
        for value in ["", ".", "-1", "1,000", "0.000000001", "1000000000.01"] {
            assert!(Units::parse(value).is_err(), "{value}");
        }
        assert_eq!(Units::parse(".002").unwrap().text(), "0.002");
        assert_eq!(Units::parse("1000000000").unwrap().text(), "1000000000");
        assert_eq!(format_ratio(1, 1_000_000_000), "<0.00000001");
        assert_eq!(format_ratio(99_999_999_999, 100_000_000_000), "1");
        assert_eq!(format_ratio(0, 3), "0");
        assert_eq!(
            format_ratio(
                u128::from(MAX_INPUT) * u128::from(u64::MAX),
                u128::from(SCALE)
            ),
            "18446744073709551615000000000"
        );
    }

    #[test]
    fn history_handles_inverse_variants_and_only_the_exact_league() -> io::Result<()> {
        let bytes = response(
            SAMPLE_HOUR + HOUR,
            vec![
                row("Fixture League", 0, 1, 70, Some(20)),
                row("Fixture League", 3, 1, 90, Some(30)),
                row("Fixture Hardcore", 0, 1, 40, Some(20)),
                row("Fixture Thin", 0, 1, 40, Some(4)),
                row("Fixture Zero", 0, 1, 0, Some(50)),
                row("Fixture Partial", 0, 1, 40, None),
            ],
        )
        .body;
        let hour = Hour::parse(&bytes, SAMPLE_HOUR)?.unwrap();
        let units = Units::parse("12")?;
        let now = SAMPLE_HOUR + HOUR;
        let report = |pair: &Pair, time| hour.report(SAMPLE_HOUR, pair, units, time);
        let standard = report(&pair("Fixture League"), now);
        assert!(standard.contains("12 × Exalted Orb ≈ 3.42857143 × Divine Orb"));
        assert!(standard.contains("Traded volume · 70 × Exalted Orb and 20 × Divine Orb"));
        assert!(!standard.contains("Stale"));
        let reversed = Pair::new("Fixture League", COMMON[1].0, COMMON[0].0)?;
        let reverse = report(&reversed, now + 2 * HOUR);
        assert!(reverse.contains("12 × Divine Orb ≈ 42 × Exalted Orb"));
        assert!(reverse.contains("Stale"));
        assert!(report(&pair("Fixture Hardcore"), now).contains("≈ 6 × Divine Orb"));
        assert!(report(&pair("Fixture Thin"), now).contains("Unavailable · Thin market"));
        assert!(report(&pair("Fixture Zero"), now).contains("zero volume"));
        assert!(report(&pair("Fixture Partial"), now).contains("did not provide traded volume"));
        assert!(
            report(&pair("Fixture New"), now).contains("no market data for the selected league")
        );
        assert!(
            report(&Pair::new("Fixture League", COMMON[2].0, COMMON[1].0)?, now)
                .contains("no market row")
        );
        assert!(
            report(&Pair::new("Fixture League", COMMON[3].0, COMMON[1].0)?, now)
                .contains("≈ 4 × Divine Orb")
        );
        assert!(!hour.currencies("Fixture League").contains(&COMMON[2].0));
        Ok(())
    }

    #[test]
    fn persists_completed_hours_and_honors_retry_after_and_end_of_stream() -> io::Result<()> {
        with_directory(|path| {
            let now = SAMPLE_HOUR + HOUR + 10;
            Cache::fetch_with(path, SAMPLE_HOUR, now, |key| {
                assert_eq!(key, SAMPLE_HOUR);
                Ok(response(
                    key + HOUR,
                    vec![row("Fixture League", 0, 1, 70, Some(20))],
                ))
            })?;
            let report = |key| -> io::Result<String> {
                let cache = Cache::load(Some(path))?;
                Ok(cache.hour(key).unwrap().report(
                    key,
                    &pair("Fixture League"),
                    Units::parse("12")?,
                    now,
                ))
            };
            let saved = report(SAMPLE_HOUR)?;
            Cache::fetch_with(path, SAMPLE_HOUR, now, |_| {
                panic!("cached hours use no request")
            })?;
            assert!(
                Cache::fetch_with(path, SAMPLE_HOUR + HOUR, now, |_| panic!("unfinished hour"))
                    .is_err()
            );
            let older = SAMPLE_HOUR - HOUR;
            let limited = Cache::fetch_with(path, older, now + 5, |_| {
                Ok(public_http::Response {
                    status: 429,
                    retry_after: Some(120),
                    body: vec![],
                })
            })
            .unwrap_err();
            assert!(limited.to_string().contains("rate limiting"));
            assert!(
                Cache::fetch_with(path, older, now + 124, |_| panic!("retry delay active"))
                    .is_err()
            );
            let at_end = Cache::fetch_with(path, older, now + 125, |key| Ok(response(key, vec![])))
                .unwrap_err();
            assert!(
                at_end
                    .to_string()
                    .contains("end of its completed-hour stream")
            );
            assert!(
                Cache::fetch_with(path, older, SAMPLE_HOUR + 2 * HOUR - 1, |_| panic!(
                    "stream paused"
                ))
                .is_err()
            );
            assert_eq!(report(SAMPLE_HOUR)?, saved);
            let form = Form {
                league: "Fixture League".into(),
                ..Form::default()
            };
            let quote = ManualQuote::new(form.pair()?, "11", "2", "", now)?;
            Workspace::default().record(Some(path), form, Some(quote))?;
            assert_eq!(report(SAMPLE_HOUR)?, saved);
            assert!(
                Workspace::load(Some(path))?
                    .manual(&pair("Fixture League"))
                    .is_some()
            );
            Ok(())
        })
    }
}
