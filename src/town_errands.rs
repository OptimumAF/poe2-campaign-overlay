use std::{fs::OpenOptions, io, path::Path};

use serde::{Deserialize, Serialize};

pub const NAME_LIMIT: usize = 40;
pub const SEARCH_LIMIT: usize = crate::smart_rolling::COMPAT_GAME_LIMIT;
#[cfg(windows)]
pub const CONFIRM_MESSAGE: usize = 0x4361_4500;

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Errand {
    pub id: String,
    pub action: String,
    pub contact: Option<String>,
    pub optional: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Visit {
    pub area: String,
    pub title: String,
    pub act: u8,
    pub character: Option<String>,
    pub errands: Vec<Errand>,
    pub next: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub struct Confirmation {
    pub area: String,
    pub character: Option<String>,
    pub objective: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum Scope {
    Act(u8),
    Build(String),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Search {
    character: String,
    scope: Scope,
    pub name: String,
    pub text: String,
    pub deferred: bool,
}

#[derive(Default, Deserialize, Serialize)]
pub struct Searches {
    entries: Vec<Search>,
}

impl Searches {
    pub fn load(path: &Path) -> io::Result<Self> {
        Ok(crate::storage::read(path)?.unwrap_or_default())
    }

    pub fn update(path: &Path, edit: impl FnOnce(&mut Self) -> io::Result<()>) -> io::Result<Self> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        let mut searches = Self::load(path)?;
        edit(&mut searches)?;
        crate::storage::write(path, &searches)?;
        Ok(searches)
    }

    pub fn entries(&self, character: &str, scope: &Scope) -> Vec<Search> {
        let character = character.to_lowercase();
        let mut matches = self
            .entries
            .iter()
            .filter(|search| search.character == character && &search.scope == scope)
            .cloned()
            .collect::<Vec<_>>();
        matches.sort_by_key(|search| (search.deferred, search.name.to_lowercase()));
        matches
    }

    pub fn save(
        &mut self,
        character: &str,
        scope: Scope,
        name: &str,
        text: &str,
    ) -> io::Result<()> {
        let name = name.trim();
        if !crate::client_log::character_name(character) {
            return Err(io::Error::other(
                "Choose a character in Permanent Rewards, or enter town with the tracked character.",
            ));
        }
        if name.is_empty()
            || name.encode_utf16().count() > NAME_LIMIT
            || name.chars().any(char::is_control)
        {
            return Err(io::Error::other(
                "Enter a search name of up to 40 characters.",
            ));
        }
        if text.trim().is_empty()
            || crate::smart_rolling::game_size(text) > SEARCH_LIMIT
            || text.chars().any(char::is_control)
        {
            return Err(io::Error::other(
                "Enter a single-line vendor search of up to 50 characters, including quotes and spaces.",
            ));
        }
        let character = character.to_lowercase();
        if let Some(saved) = self.find_mut(&character, &scope, name) {
            saved.name = name.to_owned();
            saved.text = text.to_owned();
        } else {
            self.entries.push(Search {
                character,
                scope,
                name: name.to_owned(),
                text: text.to_owned(),
                deferred: false,
            });
        }
        Ok(())
    }

    pub fn set_deferred(
        &mut self,
        character: &str,
        scope: &Scope,
        name: &str,
        deferred: bool,
    ) -> io::Result<()> {
        let search = self
            .find_mut(&character.to_lowercase(), scope, name)
            .ok_or_else(|| {
                io::Error::other(
                    "The saved search changed. Reopen Town Errands and select it again.",
                )
            })?;
        search.deferred = deferred;
        Ok(())
    }

    fn find_mut(&mut self, character: &str, scope: &Scope, name: &str) -> Option<&mut Search> {
        let key = name.to_lowercase();
        self.entries.iter_mut().find(|search| {
            search.character == character
                && &search.scope == scope
                && search.name.to_lowercase() == key
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_keep_exact_text_and_deferred_state_in_their_own_scope() -> io::Result<()> {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("overlay-vendor-search-{stamp}.json"));
        let query = r#" "attack speed|lightning" "#;
        let act = Scope::Act(2);
        let build = Scope::Build("fixture-build-key".into());
        Searches::update(&path, |book| {
            book.save("Fixture_Ranger", act.clone(), "Vendor bases", query)?;
            book.save(
                "Fixture_Ranger",
                build.clone(),
                "Vendor bases",
                "support gem",
            )?;
            book.save("Fixture_Monk", act.clone(), "Vendor bases", "quarterstaff")?;
            book.set_deferred("fixture_ranger", &act, "vendor bases", true)
        })?;
        let saved = Searches::load(&path)?;
        let deferred = saved.entries("Fixture_Ranger", &act);
        assert_eq!(deferred.len(), 1);
        assert!(deferred[0].deferred);
        assert_eq!(deferred[0].text, query);
        assert_eq!(
            saved.entries("Fixture_Ranger", &build)[0].text,
            "support gem"
        );
        assert_eq!(saved.entries("Fixture_Monk", &act)[0].text, "quarterstaff");
        assert!(saved.entries("Fixture_Ranger", &Scope::Act(4)).is_empty());
        let error = Searches::update(&path, |book| {
            book.save(
                "Fixture_Ranger",
                act.clone(),
                "Vendor bases",
                "invalid\nline",
            )
        });
        assert!(error.is_err());
        let restored = Searches::update(&path, |book| {
            book.set_deferred("Fixture_Ranger", &act, "Vendor bases", false)
        })?;
        assert!(!restored.entries("Fixture_Ranger", &act)[0].deferred);
        assert_eq!(restored.entries("Fixture_Ranger", &act)[0].text, query);
        std::fs::remove_file(&path)?;
        std::fs::remove_file(path.with_extension("lock"))
    }
}
