use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose};
use flate2::read::ZlibDecoder;
use roxmltree::{Document, Node};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::storage;

const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub character: String,
    pub fallback_level: Option<u8>,
    pub build: Option<Build>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Build {
    pub name: String,
    pub skills: Vec<Skill>,
    pub planner: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tree_version: Option<String>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub gem: Gem,
    pub supports: Vec<Gem>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Gem {
    pub name: String,
    pub id: String,
}

#[derive(Default)]
struct Catalog {
    gems: HashMap<String, Gem>,
}

impl Catalog {
    fn load(root: Option<&Path>) -> Self {
        let mut catalog = Self::default();
        if let Some(source) =
            root.and_then(|root| read_text(&root.join("Data").join("Gems.lua")).ok())
        {
            let mut key = None;
            let mut name = None;
            for line in source.lines() {
                if let Some(entry) = line
                    .strip_prefix("\t[\"")
                    .and_then(|line| line.split_once("\"]"))
                {
                    key = Some(entry.0);
                    name = None;
                } else if let Some(value) = lua_string(line, "\t\tname = \"") {
                    name = Some(value);
                } else if let Some(id) = lua_string(line, "\t\tgameId = \"")
                    && let (Some(key), Some(name)) = (key, name)
                {
                    let gem = Gem {
                        name: name.into(),
                        id: id.into(),
                    };
                    catalog.gems.insert(key.into(), gem.clone());
                    catalog.gems.insert(id.into(), gem);
                }
            }
        }
        catalog
    }

    fn gem(&self, id: &str, name: Option<&str>) -> Gem {
        if let Some(gem) = self.gems.get(id) {
            return Gem {
                name: name
                    .filter(|name| !name.is_empty())
                    .unwrap_or(&gem.name)
                    .into(),
                id: gem.id.clone(),
            };
        }
        Gem {
            name: name
                .filter(|name| !name.is_empty())
                .map_or_else(|| readable_id(id), str::to_owned),
            id: id.into(),
        }
    }
}

fn lua_string<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix)?.strip_suffix("\",")
}

pub fn pob_root() -> Option<PathBuf> {
    let root =
        PathBuf::from(std::env::var_os("APPDATA")?).join("Path of Building Community (PoE2)");
    root.join("TreeData").is_dir().then_some(root)
}

impl Link {
    pub fn load(path: Option<&Path>) -> io::Result<Self> {
        path.map(storage::read)
            .transpose()
            .map(Option::flatten)
            .map(Option::unwrap_or_default)
    }

    pub fn save(&self, path: Option<&Path>) -> io::Result<()> {
        path.map_or(Ok(()), |path| storage::write(path, self))
    }

    #[cfg(windows)]
    pub fn planner_title(&self, selected: Option<&str>, log_path: &Path) -> io::Result<String> {
        use windows_sys::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};

        let name = if self.character.is_empty() {
            selected.unwrap_or("")
        } else {
            &self.character
        };
        Self::validate_character(name)?;
        let level = match crate::client_log::ClientLog::new(log_path.to_path_buf()).level_for(name)
        {
            Ok(observed) => observed.or(self.fallback_level),
            Err(_) if self.fallback_level.is_some() => self.fallback_level,
            Err(error) => return Err(error),
        }
        .ok_or_else(|| invalid("Enter your current level if it is absent from the game log."))?;
        let mut now = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut now) };
        let timestamp = format!(
            "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
            now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond
        );
        Ok(format!("{name} - Lv {level} - {timestamp}"))
    }

    pub fn validate_character(name: &str) -> io::Result<()> {
        if name.is_empty()
            || name.chars().count() > 64
            || !name
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err(invalid("Enter the exact in-game character name."));
        }
        Ok(())
    }
}

impl Build {
    pub fn import(source: &str, pob: Option<&Path>) -> io::Result<Self> {
        let source = source.trim().trim_start_matches('\u{feff}').trim_start();
        if source.is_empty() {
            return Err(invalid(
                "Choose a .xml or .build file, or paste a PoB2 export code.",
            ));
        }
        let path = Path::new(source);
        let label = path.file_stem().and_then(|stem| stem.to_str());
        let catalog = Catalog::load(pob);
        if source.starts_with('{') {
            Self::native(source, &catalog)
        } else if source.starts_with('<') {
            Self::xml(source, None, pob, &catalog)
        } else if source.len() < 1024 && path.is_file() {
            let text = read_text(path)?;
            if text
                .trim_start_matches('\u{feff}')
                .trim_start()
                .starts_with('{')
            {
                Self::native(&text, &catalog)
            } else {
                Self::xml(&text, label, pob, &catalog)
            }
        } else if source.contains("://") {
            Err(invalid(
                "Open the link in PoB2 and paste its export code, or choose its saved XML.",
            ))
        } else if source.ends_with(".xml") || source.ends_with(".build") {
            Err(invalid(
                "Build file not found. Select Browse to choose a saved PoB2 build.",
            ))
        } else {
            Self::xml(&decode(source)?, None, pob, &catalog)
        }
    }

    fn native(source: &str, catalog: &Catalog) -> io::Result<Self> {
        let planner: Value = serde_json::from_str(source.trim_start_matches('\u{feff}'))?;
        let name = planner["name"]
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .ok_or_else(|| invalid("The .build file has no build name."))?
            .to_owned();
        let skills: Vec<_> = array(&planner["skills"])
            .filter_map(|entry| {
                let gem = catalog.gem(entry_id(entry)?, None);
                let supports = array(&entry["support_skills"])
                    .filter_map(|entry| Some(catalog.gem(entry_id(entry)?, None)))
                    .collect();
                Some(Skill { gem, supports })
            })
            .collect();
        if skills.is_empty() && array(&planner["passives"]).all(|entry| entry_id(entry).is_none()) {
            return Err(invalid("The .build file has no usable skills or passives."));
        }
        Ok(Self {
            name,
            skills,
            planner,
            tree_version: None,
        })
    }

    fn xml(
        source: &str,
        label: Option<&str>,
        pob: Option<&Path>,
        catalog: &Catalog,
    ) -> io::Result<Self> {
        let doc =
            Document::parse(source.trim_start_matches('\u{feff}')).map_err(io::Error::other)?;
        let root = doc.root_element();
        if !root.has_tag_name("PathOfBuilding2") && !root.has_tag_name("PathOfBuilding") {
            return Err(invalid("Expected a Path of Building 2 export."));
        }
        let build = child(root, "Build");
        let skills = child(root, "Skills").map_or_else(Vec::new, |parent| {
            let active = parent.attribute("activeSkillSet").unwrap_or("1");
            let set = parent
                .children()
                .find(|node| node.has_tag_name("SkillSet") && node.attribute("id") == Some(active))
                .or_else(|| child(parent, "SkillSet"))
                .unwrap_or(parent);
            set.children()
                .filter(|node| node.has_tag_name("Skill") && enabled(*node))
                .filter_map(|group| {
                    let gems: Vec<_> = group
                        .children()
                        .filter(|node| node.has_tag_name("Gem") && enabled(*node))
                        .filter_map(|node| {
                            let id = node.attribute("gemId")?;
                            Some(catalog.gem(id, node.attribute("nameSpec")))
                        })
                        .collect();
                    let gem = gems
                        .iter()
                        .find(|gem| gem.id.contains("/SkillGem"))?
                        .clone();
                    let supports = gems
                        .into_iter()
                        .filter(|gem| gem.id.contains("/SupportGem"))
                        .collect();
                    Some(Skill { gem, supports })
                })
                .collect()
        });
        let spec = child(root, "Tree").and_then(|tree| {
            let index = tree
                .attribute("activeSpec")
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(1);
            tree.children()
                .filter(|node| node.has_tag_name("Spec"))
                .nth(index.saturating_sub(1))
        });
        let class_name = build
            .and_then(|node| node.attribute("className"))
            .unwrap_or("PoE 2");
        let name = label.map(str::to_owned).unwrap_or_else(|| {
            spec.and_then(|spec| spec.attribute("title"))
                .filter(|title| !title.is_empty())
                .map_or_else(
                    || format!("{class_name} Build"),
                    |title| format!("{class_name} · {title}"),
                )
        });
        let mut planner = json!({
            "name": name,
            "skills": skills.iter().map(|skill| json!({
                "id": skill.gem.id,
                "support_skills": skill.supports.iter().map(|gem| &gem.id).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        });
        if let Some(spec) = spec {
            if let Some(ascendancy) = spec
                .attribute("ascendancyInternalId")
                .filter(|id| !id.is_empty() && *id != "nil")
            {
                planner["ascendancy"] = json!(ascendancy);
            }
            planner["passives"] = json!(passives(spec, pob)?);
        }
        if skills.is_empty() && array(&planner["passives"]).next().is_none() {
            return Err(invalid(
                "The active PoB2 loadout has no usable skills or passives.",
            ));
        }
        Ok(Self {
            name,
            skills,
            planner,
            tree_version: spec
                .and_then(|spec| spec.attribute("treeVersion"))
                .map(str::to_owned),
        })
    }

    #[cfg(windows)]
    pub fn export_to(&self, target: &Path, name: &str) -> io::Result<()> {
        if !target
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("build"))
        {
            return Err(invalid("Use a .build filename for Path of Exile 2."));
        }
        let mut planner = self.planner.clone();
        planner
            .as_object_mut()
            .ok_or_else(|| {
                invalid("The linked build has no planner data. Reconnect a valid build.")
            })?
            .insert("name".into(), json!(name));
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)?;
        }
        storage::write_new(target, &planner)
    }
}

fn passives(spec: Node<'_, '_>, pob: Option<&Path>) -> io::Result<Vec<Value>> {
    let ids: Vec<_> = node_ids(spec).collect();
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let version = spec
        .attribute("treeVersion")
        .filter(|version| {
            !version.is_empty()
                && version.len() < 12
                && version.bytes().all(|b| b.is_ascii_digit() || b == b'_')
        })
        .ok_or_else(|| invalid("The PoB2 build has no valid passive tree version."))?;
    let path = pob
        .ok_or_else(|| {
            invalid(
                "Install PoB2 to link XML with passives, or import a .build exported from PoB2.",
            )
        })?
        .join("TreeData")
        .join(version)
        .join("tree.json");
    let tree: Value = serde_json::from_str(&read_text(&path).map_err(|_| {
        invalid(format!(
            "PoB2 tree {version} is unavailable. Update PoB2 or import a .build file."
        ))
    })?)?;
    let weapons: HashMap<_, _> = [("WeaponSet1", 1), ("WeaponSet2", 2)]
        .into_iter()
        .flat_map(|(tag, weapon)| {
            child(spec, tag)
                .into_iter()
                .flat_map(node_ids)
                .map(move |node| (node, weapon))
        })
        .collect();
    let mut result = Vec::new();
    for id in ids {
        let node = &tree["nodes"][id];
        if is_class_start(node) || node["isAscendancyStart"].as_bool() == Some(true) {
            continue;
        }
        let stable = node["stringId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| {
                invalid(format!(
                    "Passive {id} could not be mapped using PoB2 tree {version}."
                ))
            })?;
        result.push(json!({ "id": stable, "weapon_set": weapons.get(id).unwrap_or(&0) }));
    }
    Ok(result)
}

pub(crate) fn is_class_start(node: &Value) -> bool {
    node["classStartIndex"].is_number()
        || node["isClassStartNode"].as_bool() == Some(true)
        || node["classesStart"]
            .as_array()
            .is_some_and(|classes| !classes.is_empty())
}

fn node_ids<'a, 'input>(node: Node<'a, 'input>) -> impl Iterator<Item = &'a str> {
    node.attribute("nodes")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|id| id.parse::<u16>().is_ok())
}

fn entry_id(entry: &Value) -> Option<&str> {
    entry
        .as_str()
        .or_else(|| entry["id"].as_str())
        .filter(|id| !id.is_empty())
}

fn array(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn child<'a, 'input>(parent: Node<'a, 'input>, tag: &str) -> Option<Node<'a, 'input>> {
    parent.children().find(|node| node.has_tag_name(tag))
}

fn enabled(node: Node<'_, '_>) -> bool {
    node.attribute("enabled") != Some("false")
}

fn readable_id(id: &str) -> String {
    let name = id.rsplit('/').next().unwrap_or(id);
    let name = ["SkillGem", "SupportGem", "MetaGem"]
        .iter()
        .find_map(|prefix| name.strip_prefix(prefix))
        .unwrap_or(name);
    let mut output = String::new();
    for (index, ch) in name.chars().enumerate() {
        if index > 0 && ch.is_ascii_uppercase() {
            output.push(' ');
        }
        output.push(ch);
    }
    output
}

fn decode(code: &str) -> io::Result<String> {
    if code.len() as u64 > LIMIT {
        return Err(invalid("This build code is too large."));
    }
    let code: String = code.chars().filter(|ch| !ch.is_whitespace()).collect();
    let code = code.trim_end_matches('=');
    let binary = general_purpose::URL_SAFE_NO_PAD
        .decode(code)
        .or_else(|_| general_purpose::STANDARD_NO_PAD.decode(code))
        .map_err(|_| invalid("Invalid PoB2 export code. Paste a new export from PoB2 or select Browse for a saved build."))?;
    let mut xml = String::new();
    ZlibDecoder::new(binary.as_slice())
        .take(LIMIT + 1)
        .read_to_string(&mut xml)
        .map_err(|_| invalid("This is not a readable PoB2 export code."))?;
    if xml.len() as u64 > LIMIT {
        return Err(invalid("The expanded build is too large."));
    }
    Ok(xml)
}

fn read_text(path: &Path) -> io::Result<String> {
    let mut text = String::new();
    File::open(path)?
        .take(LIMIT + 1)
        .read_to_string(&mut text)?;
    if text.len() as u64 > LIMIT {
        return Err(invalid("The build or PoB2 data file is too large."));
    }
    Ok(text)
}

fn invalid(description: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, description.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_only_the_active_skill_set_and_uses_display_names() {
        let xml = r#"<PathOfBuilding2>
            <Build className="Ranger" level="14"/>
            <Skills activeSkillSet="2">
                <SkillSet id="1"><Skill><Gem gemId="Metadata/Items/Gems/SkillGemIceShot"/></Skill></SkillSet>
                <SkillSet id="2"><Skill>
                    <Gem gemId="Metadata/Items/Gem/SkillGemLightningRod" nameSpec="Lightning Rod"/>
                    <Gem gemId="Metadata/Items/Gems/SupportGemMartialTempo" nameSpec="Rapid Attacks I"/>
                    <Gem gemId="Metadata/Items/Gems/SupportGemIgnored" enabled="false"/>
                </Skill></SkillSet>
            </Skills>
        </PathOfBuilding2>"#;
        let build = Build::import(xml, None).unwrap();
        assert_eq!(build.skills.len(), 1);
        assert_eq!(build.skills[0].gem.name, "Lightning Rod");
        assert_eq!(build.skills[0].supports[0].name, "Rapid Attacks I");
        assert_eq!(build.skills[0].supports.len(), 1);
    }

    #[test]
    fn native_import_preserves_intervals_and_inventory() {
        let raw = json!({
            "name": "Ranger",
            "passives": [{"id":"projectiles14", "level_interval":[2,14], "weapon_set":2}],
            "inventory_slots":[{"inventory_id":"Weapon1","additional_text":"Use a bow."}],
            "skills": [{"id":"Metadata/Items/Gem/SkillGemLightningRod","support_skills":["Metadata/Items/Gem/SupportGemMartialTempo"]}]
        });
        let build = Build::import(&raw.to_string(), None).unwrap();
        assert_eq!(build.planner, raw);
        assert_eq!(build.skills[0].gem.name, "Lightning Rod");
    }

    #[test]
    fn planner_routes_exclude_class_and_ascendancy_start_markers() -> io::Result<()> {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("planner-start-markers-{stamp}"));
        let tree_folder = folder.join("TreeData").join("0_5");
        fs::create_dir_all(&tree_folder)?;
        let tree_path = tree_folder.join("tree.json");
        fs::write(
            &tree_path,
            json!({
                "nodes": {
                    "1": {"stringId":"modern-start","classesStart":["Ranger","Huntress"]},
                    "2": {"stringId":"legacy-start","classStartIndex":2},
                    "3": {"stringId":"ascendancy-start","isAscendancyStart":true},
                    "4": {"stringId":"projectiles2","classesStart":[]},
                    "5": {"stringId":"increased-evasion"},
                    "6": {"stringId":"boolean-start","isClassStartNode":true}
                }
            })
            .to_string(),
        )?;
        let xml = r#"<PathOfBuilding2><Build className="Ranger"/><Tree>
            <Spec treeVersion="0_5" nodes="1,2,3,4,5,6"><WeaponSet2 nodes="5"/></Spec>
            </Tree></PathOfBuilding2>"#;
        let built = Build::import(xml, Some(&folder));
        fs::remove_file(tree_path)?;
        fs::remove_dir(&tree_folder)?;
        fs::remove_dir(folder.join("TreeData"))?;
        fs::remove_dir(folder)?;
        assert_eq!(
            built?.planner["passives"],
            json!([
                {"id":"projectiles2","weapon_set":0},
                {"id":"increased-evasion","weapon_set":2}
            ])
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn planner_export_round_trips_and_cannot_overwrite_an_existing_file() -> io::Result<()> {
        use std::time::{SystemTime, UNIX_EPOCH};
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("planner-export-{stamp}"));
        let target = folder.join("Example_Ranger.build");
        let plan = json!({
            "name": "Fixture",
            "skills": [{"id": "Metadata/Items/Gem/SkillGemLightningRod"}],
            "passives": [{"id": "fixture-passive", "level_interval": [2, 14]}]
        });
        let build = Build::import(&plan.to_string(), None)?;
        build.export_to(&target, "Example_Ranger - Lv 14")?;
        let output = fs::read_to_string(&target)?;
        let reimported = Build::import(&output, None)?;
        assert_eq!(reimported.name, "Example_Ranger - Lv 14");
        assert_eq!(reimported.planner["passives"], plan["passives"]);
        let error = build.export_to(&target, "Other plan").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&target)?, output);
        assert_eq!(fs::read_dir(&folder)?.count(), 1);
        fs::remove_file(target)?;
        fs::remove_dir(folder)
    }
}
