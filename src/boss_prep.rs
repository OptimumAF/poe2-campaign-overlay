use serde::Deserialize;

#[derive(Deserialize)]
pub struct Card {
    pub encounter: String,
    pub patch: String,
    pub cue: String,
    pub response: String,
    pub retry: String,
    pub prep: Option<String>,
    pub source: Source,
}

#[derive(Deserialize)]
pub struct Source {
    pub name: String,
    pub url: String,
}

impl Card {
    pub fn valid(&self) -> bool {
        let line = |text: &str, limit| {
            !text.trim().is_empty()
                && text.chars().count() <= limit
                && !text.chars().any(char::is_control)
        };
        line(&self.encounter, 64)
            && line(&self.patch, 16)
            && self
                .patch
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
            && line(&self.cue, 140)
            && line(&self.response, 140)
            && line(&self.retry, 140)
            && self.prep.as_ref().is_none_or(|prep| line(prep, 140))
            && line(&self.source.name, 40)
            && self.source.url.len() <= 250
            && self.source.url.strip_prefix("https://").is_some_and(|url| {
                !url.is_empty() && !url.chars().any(|ch| ch.is_control() || ch.is_whitespace())
            })
    }
}
