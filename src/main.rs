#![cfg_attr(windows, windows_subsystem = "windows")]

mod build;
#[cfg(windows)]
mod build_screen;
mod client_log;
mod guide;
#[cfg(windows)]
mod log_setup;
#[cfg(windows)]
mod open_pob;
#[cfg(windows)]
mod passive;
#[cfg(windows)]
mod preferences;
#[cfg(windows)]
mod quest_choices;
mod reward_log;
#[cfg(windows)]
mod rewards;
#[cfg(windows)]
mod rewards_window;
mod storage;
#[cfg(windows)]
mod windows;

use std::path::PathBuf;

use guide::{Guide, Tracker};

struct Options {
    preview: bool,
    rewards: bool,
    log: Option<PathBuf>,
    route: Option<PathBuf>,
    state: Option<PathBuf>,
}

impl Options {
    fn parse() -> Result<Self, Box<dyn std::error::Error>> {
        let mut args = std::env::args_os().skip(1);
        let (mut preview, mut rewards) = (false, false);
        let (mut log, mut route) = (None, None);
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--preview") => preview = true,
                Some("--rewards") => rewards = true,
                Some("--log") => {
                    log = Some(PathBuf::from(args.next().ok_or("--log needs a path")?))
                }
                Some("--route") => {
                    route = Some(PathBuf::from(args.next().ok_or("--route needs a path")?))
                }
                _ => return Err(format!("Unrecognized argument: {}", arg.to_string_lossy()).into()),
            }
        }
        if preview && rewards {
            return Err(
                "--rewards opens the saved checklist. Use --preview for a temporary session."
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
    let log = options.log.or_else(|| {
        (!options.preview)
            .then(|| {
                log_setup::configured(options.state.as_deref())
                    .ok()
                    .flatten()
                    .filter(|path| path.is_file())
                    .or_else(log_setup::detect)
            })
            .flatten()
    });
    if options.preview
        && let Ok(exe) = std::env::current_exe()
        && let Ok(preferences) =
            preferences::Preferences::load(Some(&exe.with_file_name("overlay-settings.json")))
    {
        preferences.save(None)?;
    }
    if options.rewards {
        let path = std::env::current_exe()?.with_file_name("rewards.json");
        return Ok(rewards_window::run(path, log.unwrap_or_default())?);
    }
    let guide = Guide::load(options.route.as_deref())?;
    let progress = options
        .state
        .as_deref()
        .map(storage::read)
        .transpose()?
        .flatten();
    let tracker = Tracker::new(guide, progress);
    windows::run(
        options.preview,
        options.state,
        client_log::ClientLog::new(log.unwrap_or_default()),
        tracker,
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
