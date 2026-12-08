use serde::Deserialize;

#[derive(Deserialize)]
pub struct Landmark {
    pub destination: String,
    pub cue: String,
    pub recovery: String,
    pub patch: String,
    pub evidence: Vec<String>,
    #[serde(default)]
    pub wrong_exits: Vec<String>,
}

impl Landmark {
    pub fn valid(&self) -> bool {
        let valid_line = |text: &str, limit| {
            !text.trim().is_empty()
                && text.chars().count() <= limit
                && !text.chars().any(char::is_control)
        };
        valid_line(&self.cue, 185)
            && valid_line(&self.recovery, 215)
            && valid_line(&self.patch, 16)
            && self
                .patch
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte == b'.')
            && !self.evidence.is_empty()
            && self.evidence.len() <= 4
            && self.evidence.iter().all(|url| {
                valid_line(url, 250)
                    && url
                        .strip_prefix("https://")
                        .is_some_and(|host| !host.is_empty())
            })
    }
}

pub struct Context<'a> {
    pub id: &'a str,
    pub cue: &'a Landmark,
    pub destination: &'a str,
    pub returning: bool,
    pub patch_matches: bool,
}

pub struct Detail<'a> {
    pub direction: &'a str,
    pub destination: Option<&'a str>,
    pub scope: String,
}

impl<'a> Context<'a> {
    pub fn detail(&self, fallback: bool) -> Detail<'a> {
        if !self.patch_matches {
            return Detail {
                direction: "Use the current quest marker or a labeled exit. If the route differs, return to the last waypoint or checkpoint and explore from there.",
                destination: None,
                scope: format!("General search · Cue reviewed for {} only", self.cue.patch),
            };
        }
        Detail {
            direction: if fallback || self.returning {
                &self.cue.recovery
            } else {
                &self.cue.cue
            },
            destination: Some(self.destination),
            scope: format!("Early Access {} references · Layouts vary", self.cue.patch),
        }
    }
}
