use std::{
    collections::HashSet,
    fs, io,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM},
    System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
    UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
        IsWindowVisible, SW_RESTORE, SetForegroundWindow, ShowWindow,
    },
};

use crate::{
    build::{self, Build},
    windows::documents_directory,
};

const APP_TITLE: &str = "Path of Building (PoE2)";
const MAX_SETTINGS: u64 = 1024 * 1024;
const MAX_CHARACTER_EXPORT: u64 = 16 * 1024 * 1024;

pub fn selected_build() -> io::Result<Build> {
    let (path, runtime) = selected_save()?;
    let path = path
        .to_str()
        .ok_or_else(|| invalid("This build file path is not valid Unicode."))?;
    Build::import(path, Some(&runtime))
}

pub fn selected_save() -> io::Result<(PathBuf, PathBuf)> {
    let windows = pob_windows();
    let mut open = windows
        .iter()
        .filter_map(|window| Some((build_names(&window.title)?, &window.root)));
    let (names, runtime) = open.next().ok_or_else(|| {
        if windows.is_empty() {
            invalid("Open a saved build in Path of Building 2 first.")
        } else {
            invalid("Open a build and show its name in the PoB2 title bar, or use Browse.")
        }
    })?;
    if open.next().is_some() {
        return Err(invalid(
            "More than one PoB2 build is open. Use Browse to choose the build.",
        ));
    }

    let docs = documents_directory()?.join(APP_TITLE);
    let mut folders = Vec::new();
    for dir in [&docs, runtime] {
        folders.push(dir.join("Builds"));
        if let Some(path) = configured_build_folder(dir) {
            folders.push(path);
        }
    }
    let path = find_saved(&folders, &names)?;
    Ok((path, runtime.clone()))
}

pub fn show_pob() -> io::Result<()> {
    if let Some(window) = pob_windows().first() {
        unsafe {
            if IsIconic(window.handle) != 0 {
                ShowWindow(window.handle, SW_RESTORE);
            }
            SetForegroundWindow(window.handle);
        }
        return Ok(());
    }
    let exe = build::pob_root()
        .map(|root| root.join("Path of Building-PoE2.exe"))
        .filter(|exe| exe.is_file())
        .ok_or_else(|| invalid("Open Path of Building 2 to import the character."))?;
    std::process::Command::new(&exe)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .spawn()?;
    Ok(())
}

fn pob_windows() -> Vec<PobWindow> {
    let mut windows: Vec<PobWindow> = Vec::new();
    unsafe {
        EnumWindows(
            Some(collect_window),
            (&mut windows as *mut Vec<PobWindow>) as LPARAM,
        )
    };
    windows
}

pub struct CharacterSkill {
    pub names: Vec<String>,
    pub supports: Vec<String>,
}

pub fn imported_skills(character: &str) -> Option<(SystemTime, Vec<CharacterSkill>)> {
    if character.is_empty() {
        return None;
    }
    let mut folders: HashSet<_> = build::pob_root().into_iter().collect();
    folders.extend(pob_windows().into_iter().map(|window| window.root));
    if let Ok(documents) = documents_directory() {
        folders.insert(documents.join(APP_TITLE));
    }
    folders
        .into_iter()
        .filter_map(|folder| {
            let path = folder.join("poe_api_response.json");
            let metadata = path.metadata().ok()?;
            if metadata.len() > MAX_CHARACTER_EXPORT {
                return None;
            }
            let bytes = fs::read(path).ok()?;
            let skills = parse_character_skills(&bytes, character)?;
            Some((
                metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                skills,
            ))
        })
        .max_by_key(|(written, _)| *written)
}

fn parse_character_skills(bytes: &[u8], expected: &str) -> Option<Vec<CharacterSkill>> {
    let response: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let character = &response["character"];
    if character["name"].as_str()?.to_lowercase() != expected.to_lowercase() {
        return None;
    }
    let skills = character["skills"].as_array()?;
    let names = |gem: &serde_json::Value| {
        ["typeLine", "baseType"]
            .into_iter()
            .filter_map(|field| gem[field].as_str().filter(|name| !name.trim().is_empty()))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    Some(
        skills
            .iter()
            .filter(|skill| skill["support"].as_bool() != Some(true))
            .map(|skill| CharacterSkill {
                names: names(skill),
                supports: skill["socketedItems"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|gem| gem["support"].as_bool() == Some(true))
                    .flat_map(names)
                    .collect(),
            })
            .collect(),
    )
}

struct PobWindow {
    root: PathBuf,
    title: String,
    handle: HWND,
}

unsafe extern "system" fn collect_window(window: HWND, arg: LPARAM) -> i32 {
    unsafe {
        if IsWindowVisible(window) == 0 {
            return 1;
        }
        let length = GetWindowTextLengthW(window);
        if !(1..=1024).contains(&length) {
            return 1;
        }
        let mut title = vec![0; length as usize + 1];
        let length = GetWindowTextW(window, title.as_mut_ptr(), title.len() as i32);
        let title = String::from_utf16_lossy(&title[..length as usize]);
        if !title.ends_with(APP_TITLE) {
            return 1;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return 1;
        }
        let mut buffer = vec![0; 32768];
        let mut length = buffer.len() as u32;
        let found = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut length);
        CloseHandle(process);
        if found != 0 {
            let exe = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length as usize]));
            let is_pob2 = exe
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("Path of Building-PoE2.exe"));
            if let Some(root) = exe.parent().filter(|_| is_pob2) {
                (*(arg as *mut Vec<PobWindow>)).push(PobWindow {
                    root: root.to_owned(),
                    title,
                    handle: window,
                });
            }
        }
        1
    }
}

fn build_names(title: &str) -> Option<Vec<&str>> {
    let name = title.strip_suffix(APP_TITLE)?.strip_suffix(" - ")?.trim();
    if name.is_empty() {
        return None;
    }
    let mut names = Vec::new();
    if let Some((base, _)) = name
        .strip_suffix(')')
        .and_then(|name| name.rsplit_once(" ("))
    {
        names.push(base);
    }
    names.push(name);
    Some(names)
}

fn configured_build_folder(base: &Path) -> Option<PathBuf> {
    let path = base.join("Settings.xml");
    if path.metadata().ok()?.len() > MAX_SETTINGS {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let settings = roxmltree::Document::parse(text.trim_start_matches('\u{feff}')).ok()?;
    // Read only the library location. Other settings are not used.
    let value = settings
        .root_element()
        .children()
        .find(|node| node.has_tag_name("Misc"))?
        .attribute("buildPath")?;
    let configured = Path::new(value);
    Some(base.join(configured))
}

fn find_saved(folders: &[PathBuf], names: &[&str]) -> io::Result<PathBuf> {
    let mut queue = folders.to_vec();
    let mut visited = HashSet::new();
    let mut matches = vec![HashSet::new(); names.len()];
    while let Some(directory) = queue.pop() {
        let Ok(directory) = directory.canonicalize() else {
            continue;
        };
        if !visited.insert(directory.clone()) {
            continue;
        }
        if visited.len() > 4096 {
            return Err(invalid(
                "The PoB2 build library is too large to search safely. Use Browse.",
            ));
        }
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                queue.push(path);
                continue;
            }
            if !path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
            {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            for (name, files) in names.iter().zip(&mut matches) {
                if stem.to_lowercase() == name.to_lowercase()
                    && let Ok(path) = path.canonicalize()
                {
                    files.insert(path);
                }
            }
        }
    }
    let Some(files) = matches.into_iter().find(|files| !files.is_empty()) else {
        return Err(invalid(
            "Save the open build in the PoB2 library, or use Browse to choose its saved XML.",
        ));
    };
    if files.len() != 1 {
        return Err(invalid(
            "More than one saved build matches the open title. Use Browse to choose the XML.",
        ));
    }
    Ok(files.into_iter().next().unwrap())
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_parentheses_in_the_build_name_and_removes_the_class_suffix() {
        let title = "My Ranger (Act 1) (Deadeye) - Path of Building (PoE2)";
        assert_eq!(
            build_names(title).unwrap(),
            ["My Ranger (Act 1)", "My Ranger (Act 1) (Deadeye)"]
        );
        assert!(build_names("Path of Building (PoE2)").is_none());
        assert!(build_names("Some build - Path of Building").is_none());
    }

    #[test]
    fn accepts_only_the_named_character_and_preserves_socket_ownership() {
        let bytes = br#"{"character":{"name":"CurrentRanger","skills":[
            {"typeLine":"Lightning Arrow","socketedItems":[{"baseType":"Rapid Attacks I","support":true}]},
            {"typeLine":"Lightning Rod","socketedItems":[{"baseType":"Concentrated Area","support":true},
                {"baseType":"Active gem in a meta socket","support":false}]}
        ]}}"#;
        assert!(parse_character_skills(bytes, "DifferentRanger").is_none());
        assert!(parse_character_skills(br#"{"characters":[]}"#, "CurrentRanger").is_none());
        let skills = parse_character_skills(bytes, "currentranger").unwrap();
        assert_eq!(skills[0].names, ["Lightning Arrow"]);
        assert_eq!(skills[0].supports, ["Rapid Attacks I"]);
        assert_eq!(skills[1].supports, ["Concentrated Area"]);
    }
}
