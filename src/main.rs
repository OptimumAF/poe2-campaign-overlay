#![cfg_attr(windows, windows_subsystem = "windows")]

mod ascendancy;
mod boss_prep;
mod build;
#[cfg(windows)]
mod build_screen;
mod campaign_browser;
mod campaign_edition;
#[cfg(windows)]
mod campaign_pace;
#[cfg(windows)]
mod campaign_timer;
#[cfg(windows)]
mod character_review;
mod client_log;
mod craft_check;
#[cfg(windows)]
mod craft_eligibility;
#[cfg(windows)]
mod craft_project;
#[cfg(windows)]
mod craft_window;
#[cfg(windows)]
mod currency_exchange;
#[cfg(windows)]
mod filter_protection;
#[cfg(windows)]
mod gear_compare;
mod guide;
mod guide_progress;
#[cfg(windows)]
mod guide_update;
#[cfg(windows)]
mod guide_updates_http;
#[cfg(windows)]
mod item_clipboard;
#[cfg(windows)]
mod item_decision;
mod item_inspection;
mod landmarks;
#[cfg(windows)]
mod log_setup;
#[cfg(windows)]
mod loot_filter;
#[cfg(windows)]
mod native_layout;
#[cfg(windows)]
mod open_pob;
#[cfg(windows)]
mod passive;
#[cfg(windows)]
mod preferences;
#[cfg(windows)]
mod profile_backup;
#[cfg(windows)]
mod public_http;
#[cfg(windows)]
mod quest_choices;
mod reward_catalog;
mod reward_cleanup;
mod reward_log;
#[cfg(windows)]
mod rewards;
#[cfg(windows)]
mod rewards_window;
mod route_preferences;
mod smart_rolling;
#[cfg(windows)]
mod spirit_check;
mod storage;
#[cfg(windows)]
mod tool_hub;
mod town_errands;
#[cfg(windows)]
mod trade_search;
#[cfg(windows)]
mod waystone_check;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;

use guide::{Guide, Tracker};

struct Options {
    preview: bool,
    rewards: bool,
    tools: bool,
    settings: bool,
    smart_rolling: bool,
    log: Option<PathBuf>,
    route: Option<PathBuf>,
    state: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self, Box<dyn std::error::Error>> {
        let mut args = std::env::args_os().skip(1);
        let (mut preview, mut rewards, mut tools, mut settings) = (false, false, false, false);
        let mut smart_rolling = false;
        let (mut log, mut route) = (None, None);
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--preview") => preview = true,
                Some("--rewards") => rewards = true,
                Some("--tools") => tools = true,
                Some("--settings") => settings = true,
                Some("--smart-rolling") => smart_rolling = true,
                Some("--log") => {
                    log = Some(PathBuf::from(args.next().ok_or("--log needs a path")?))
                }
                Some("--route") => {
                    route = Some(PathBuf::from(args.next().ok_or("--route needs a path")?))
                }
                _ => return Err(format!("Unrecognized argument: {}", arg.to_string_lossy()).into()),
            }
        }
        if [preview, rewards, tools, settings, smart_rolling]
            .into_iter()
            .filter(|on| *on)
            .count()
            > 1
        {
            return Err(
                "Choose one mode: --preview, --rewards, --tools, --settings or --smart-rolling."
                    .into(),
            );
        }
        let state = if preview {
            None
        } else {
            Some(std::env::current_exe()?.with_file_name("progress.json"))
        };
        Ok(Self {
            preview,
            rewards,
            tools,
            settings,
            smart_rolling,
            log,
            route,
            state,
        })
    }
}

#[cfg(windows)]
fn main() {
    if let Err(error) = run() {
        windows::show_error(&error.to_string());
        std::process::exit(1);
    }
}

#[cfg(windows)]
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse()?;
    let detached = options.rewards || options.tools || options.settings || options.smart_rolling;
    let log = options.log.or_else(|| {
        (!options.preview)
            .then(|| {
                log_setup::configured(options.state.as_deref())
                    .ok()
                    .flatten()
                    .or_else(log_setup::detect)
            })
            .flatten()
    });
    if !detached && windows::focus_existing(options.preview) {
        return Ok(());
    }
    let root = options.state.as_deref().and_then(std::path::Path::parent);
    let selection = match root {
        Some(root) if detached => campaign_edition::Config::load(root)?.active,
        Some(root) if options.route.is_none() => match campaign_edition::Config::activate(root) {
            Ok(selection) => selection,
            Err(error) => {
                windows::show_error(&format!(
                    "Could not switch campaign profiles. The current profile will open. {error}"
                ));
                campaign_edition::Config::load(root)?.active
            }
        },
        _ if options.preview => std::env::current_exe()
            .ok()
            .and_then(|exe| campaign_edition::Config::load(exe.parent()?).ok())
            .and_then(|config| config.active),
        _ => None,
    };
    let profile = selection.clone().unwrap_or_default();
    if options.preview
        && let Ok(exe) = std::env::current_exe()
        && let Ok(preferences) =
            preferences::Preferences::load(Some(&campaign_edition::profile_sidecar(
                &profile.file(
                    exe.parent().unwrap_or_else(|| std::path::Path::new(".")),
                    "progress",
                ),
                "overlay-settings",
            )))
    {
        preferences.save(None)?;
    }
    if detached {
        let root = root.ok_or("Could not find the application folder.")?;
        let open = if options.smart_rolling {
            rewards_window::run_smart_rolling
        } else if options.tools {
            rewards_window::run_tools
        } else if options.settings {
            rewards_window::run_settings
        } else {
            rewards_window::run
        };
        return Ok(open(
            profile.file(root, "rewards"),
            log.unwrap_or_default(),
        )?);
    }
    let exe = std::env::current_exe()?;
    let guide = match options.route.as_deref() {
        Some(path) => Guide::load(Some(path))?,
        None => guide_update::local(exe.parent(), profile.edition).guide,
    };
    let state = root.map(|root| profile.file(root, "progress"));
    let progress = state.as_deref().map(storage::read).transpose()?.flatten();
    let mut tracker = Tracker::new(guide, progress);
    if !profile.run.is_empty() {
        tracker.bind_run(&profile.character);
    }
    let mut log = client_log::ClientLog::new(log.unwrap_or_default());
    if profile.scoped() || !profile.character.is_empty() {
        tracker.use_live_log();
        log = log.live_only();
    }
    windows::run(
        options.preview,
        state,
        log,
        tracker,
        selection,
        options.route.is_none(),
    )?;
    Ok(())
}

#[cfg(windows)]
fn show_rewards_error(error: &std::io::Error) {
    windows::show_error(&format!(
        "Could not open the permanent rewards checklist. {error}"
    ));
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Campaign Overlay requires Windows.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn upgrades_a_v010_file_after_an_interrupted_write_and_keeps_unmatched_entries()
    -> Result<(), Box<dyn std::error::Error>> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let dir = std::env::temp_dir().join(format!("campaign-migration-{stamp}"));
        std::fs::create_dir(&dir)?;
        let path = dir.join("progress.json");
        let unfinished = dir.join("progress-interrupted.tmp");
        let original = r#"{
            "area":"G4_8B",
            "follow":false,
            "completed":{"":["test_area:Unmatched check."]},
            "sessions":{"test_ranger":{"area":"old_test_area"}}
        }"#;
        std::fs::write(&path, original)?;
        std::fs::write(&unfinished, r#"{"schema":1,"routes":["#)?;
        let migrate = || -> Result<Tracker, Box<dyn std::error::Error>> {
            Ok(Tracker::new(Guide::load(None)?, storage::read(&path)?))
        };
        let tracker = migrate()?;
        assert!(tracker.upgraded);
        assert_eq!(tracker.guide.pages[tracker.page].title, "Arastas");
        assert!(!tracker.follow);
        assert!(tracker.progress_review().contains("old_test_area"));
        assert!(tracker.progress_review().contains("Unmatched check."));
        assert_eq!(std::fs::read_to_string(&path)?, original);
        let retry = migrate()?;
        assert_eq!(retry.progress_review(), tracker.progress_review());
        storage::write(&path, &retry.progress())?;
        let restarted = migrate()?;
        assert!(!restarted.upgraded);
        assert_eq!(restarted.progress_review(), tracker.progress_review());
        assert_eq!(restarted.page, tracker.page);
        assert!(unfinished.is_file());
        std::fs::remove_file(path)?;
        std::fs::remove_file(unfinished)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn saves_latest_page_and_follow_mode_on_windows() -> Result<(), Box<dyn std::error::Error>> {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let path = std::env::temp_dir().join(format!("campaign-progress-{stamp}.json"));
        let mut tracker = Tracker::new(Guide::load(None)?, None);
        storage::write(&path, &tracker.progress())?;
        tracker.manual(2);
        tracker.tasks_locked = true;
        storage::write(&path, &tracker.progress())?;
        let restored = Tracker::new(Guide::load(None)?, storage::read(&path)?);
        assert_eq!(restored.page, 2);
        assert!(!restored.follow);
        assert!(restored.tasks_locked);
        std::fs::remove_file(path)?;
        Ok(())
    }
}
