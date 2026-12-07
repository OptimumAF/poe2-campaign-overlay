use std::{
    collections::{HashMap, HashSet},
    io,
    ptr::null_mut,
    time::SystemTime,
};

use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::HSTRING,
};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

use crate::{
    build::Build,
    open_pob::{self, CharacterSkill},
    passive::{PassivePath, Target},
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[derive(Clone)]
pub struct Line {
    text: String,
    bounds: Bounds,
    words: Vec<(String, Bounds)>,
}

pub struct Scan {
    lines: Vec<Line>,
    width: i32,
    height: i32,
    point_count: Option<u16>,
    passive_target: Option<Target>,
    available_cards: HashMap<String, Bounds>,
    support_parent: Option<String>,
    imported: Option<Equipped>,
    pub imported_at: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    SkillCutting,
    SupportCutting,
    Skills,
    Passives,
    Other,
}

#[derive(Default)]
pub struct Equipped {
    skills: HashSet<String>,
    supports: HashMap<String, HashSet<String>>,
}

pub struct Hint {
    pub text: String,
    pub target: Option<Bounds>,
}

impl Hint {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            target: None,
        }
    }
}

impl Scan {
    pub fn panel(&self) -> Panel {
        let header: Vec<_> = self
            .lines
            .iter()
            .filter(|line| line.bounds.top < self.height / 5)
            .map(|line| normalize(&line.text))
            .collect();
        let exact = |text: &str| header.iter().any(|line| line == text);
        let starts = |text: &str| header.iter().any(|line| line.starts_with(text));
        let has = |text: &str| header.iter().any(|line| line.contains(text));
        let game_gems = |text: &str| {
            self.lines.iter().any(|line| {
                line.bounds.top < self.height / 10
                    && ((line.bounds.left + line.bounds.right) / 2 - self.width / 2).abs()
                        < self.height / 6
                    && similar(&normalize(&line.text), text, 2)
            })
        };
        let cutting = header.iter().any(|line| {
            ["gemcutting", "gem cutting", "gem engraving"]
                .into_iter()
                .any(|title| similar(line, title, 4))
        });
        let support_tabs =
            exact("recommended") && header.iter().any(|line| similar(line, "all valid", 3));
        let gem_nav = self.lines.iter().any(|line| {
            let text = normalize(&line.text);
            line.bounds.left < self.width * 2 / 5
                && (text == "all gems" || text == "bow" || text == "crossbow")
        });
        if exact("support gem cutting")
            || exact("support gemcutting")
            || exact("support gem engraving")
            || starts("engrave support gem")
            || starts("engrave a support gem")
            || exact("support gem")
            || game_gems("support gems") && (cutting || exact("recommended") || exact("all valid"))
            || cutting && (exact("recommended") || exact("all valid"))
            || support_tabs
                && (cutting
                    || self
                        .lines
                        .iter()
                        .any(|line| normalize(&line.text).ends_with("type keywords here")))
        {
            return Panel::SupportCutting;
        }
        if exact("gemcutting")
            || exact("gem cutting")
            || game_gems("skill gems") && (cutting || gem_nav)
            || exact("skill gemcutting")
            || exact("skill gem cutting")
            || exact("gem engraving")
            || exact("skill gem engraving")
            || exact("skill gem")
            || starts("engrave skill gem")
            || starts("engrave a skill gem")
            || starts("engrave spirit gem")
        {
            return Panel::SkillCutting;
        }
        if exact("skills")
            && (has("support gem capacity")
                || has("weapon set")
                || self.lines.iter().any(|line| {
                    let text = normalize(&line.text);
                    text.starts_with("damage per second")
                        || text.starts_with("damage per use")
                        || text.contains("support gem slot")
                }))
        {
            return Panel::Skills;
        }
        if self.has_passive_tree() {
            return Panel::Passives;
        }
        Panel::Other
    }

    fn points_label(&self) -> Option<&Line> {
        self.lines.iter().find(|line| {
            line.bounds.left > self.width * 3 / 4
                && line.bounds.top < self.height / 8
                && normalize(&line.text).starts_with("skill points")
        })
    }

    fn has_passive_tree(&self) -> bool {
        self.points_label().is_some()
            && self.lines.iter().any(|line| {
                let title = normalize(&line.text);
                line.bounds.top < self.height / 5
                    && (title == "passive skills"
                        || title == "build planner"
                        || title.ends_with("search here"))
            })
    }

    pub fn advise(
        &self,
        build: &Build,
        installed: &mut Option<Equipped>,
        passive_only: bool,
    ) -> Option<Hint> {
        let panel = if passive_only {
            if !self.has_passive_tree() {
                return None;
            }
            Panel::Passives
        } else {
            self.panel()
        };
        Some(match panel {
            Panel::Passives => {
                let points = self.points();
                Hint {
                    text: if let Some(target) = &self.passive_target {
                        if points == Some(0) {
                            format!("Next passive when you gain a point · {}", target.name)
                        } else {
                            format!("Next passive · {}", target.name)
                        }
                    } else if points == Some(0) {
                        "No passive points available. Follow the blue path in Build Planner.".into()
                    } else {
                        "Follow the blue path in Build Planner. Export your build from settings."
                            .into()
                    },
                    target: self.passive_target.as_ref().map(|target| target.bounds),
                }
            }
            Panel::Skills => {
                let equipped = self.equipped(build);
                let count = equipped.skills.len();
                *installed = Some(equipped);
                Hint::text(format!(
                    "{count} build skills visible in your Skills panel. Open Gemcutting and click i again."
                ))
            }
            Panel::SkillCutting => self.skill_hint(build, installed.as_ref()),
            Panel::SupportCutting => self.support_hint(build, installed.as_ref()),
            Panel::Other => {
                Hint::text("Open gemcutting, Skills, or the passive tree, then click i.")
            }
        })
    }

    pub fn points(&self) -> Option<u16> {
        self.point_count.or_else(|| {
            normalize(&self.points_label()?.text)
                .strip_prefix("skill points ")?
                .parse()
                .ok()
        })
    }

    fn mark_available_cards(&mut self, frame: &Frame, build: &Build) {
        let support = match self.panel() {
            Panel::SkillCutting => false,
            Panel::SupportCutting => true,
            _ => return,
        };
        for skill in &build.skills {
            let gems = if support {
                skill.supports.as_slice()
            } else {
                std::slice::from_ref(&skill.gem)
            };
            for gem in gems {
                if let Some(label) = self.card_label(&gem.name)
                    && let Some(bounds) = frame.enabled_card(label)
                {
                    self.available_cards.insert(gem.id.clone(), bounds);
                }
            }
        }
        if support {
            let mut expanded = build.skills.iter().filter(|skill| {
                self.sidebar_label(&skill.gem.name)
                    .is_some_and(|label| frame.expanded_support_row(label))
            });
            if let Some(one) = expanded.next()
                && expanded.next().is_none()
            {
                self.support_parent = Some(one.gem.id.clone());
            }
        }
    }

    fn sidebar_label(&self, name: &str) -> Option<Bounds> {
        let center = self.grid_center();
        let in_sidebar = |at: Bounds| {
            at.left >= center - self.height * 55 / 100
                && at.right <= center - self.height * 32 / 100
                && at.top >= self.height / 9
                && at.bottom <= self.height * 4 / 5
        };
        self.unique_in(name, in_sidebar)
            .or_else(|| self.fuzzy_label(name, in_sidebar))
    }

    fn grid_center(&self) -> i32 {
        self.lines
            .iter()
            .find(|line| {
                let text = normalize(&line.text);
                line.bounds.top < self.height / 10
                    && ["gemcutting", "gem cutting", "skill gems", "support gems"]
                        .iter()
                        .any(|title| similar(&text, title, 3))
            })
            .map_or(self.width / 2, |line| {
                (line.bounds.left + line.bounds.right) / 2
            })
    }

    fn card_label(&self, name: &str) -> Option<Bounds> {
        let center = self.grid_center();
        let in_grid = |rect: Bounds| {
            rect.left > center - self.height * 39 / 100
                && rect.right < center + self.height * 39 / 100
                && rect.top > self.height / 10
                && rect.bottom < self.height * 6 / 7
        };
        self.unique_in(name, in_grid)
            .or_else(|| self.fuzzy_label(name, in_grid))
    }

    fn fuzzy_label(&self, name: &str, in_region: impl Fn(Bounds) -> bool) -> Option<Bounds> {
        let needle = normalize(name);
        if needle.replace(' ', "").len() < 10 {
            return None;
        }
        let tier = |text: &str| match text.split_whitespace().last() {
            Some("i" | "1") => 1,
            Some("ii" | "11") => 2,
            Some("iii" | "111") => 3,
            Some("iv" | "v") => 4,
            _ => 0,
        };
        let mut matches = self.lines.iter().filter(|line| {
            let text = normalize(&line.text);
            in_region(line.bounds) && tier(&needle) == tier(&text) && similar(&text, &needle, 2)
        });
        let one = matches.next()?.bounds;
        matches.next().is_none().then_some(one)
    }

    fn already_owned_card(&self, name: &str) -> bool {
        let Some(label) = self.card_label(name) else {
            return false;
        };
        let center = (label.left + label.right) / 2;
        let allowance = (label.right - label.left).max(self.height / 13);
        self.lines
            .iter()
            .filter(|line| {
                line.bounds.top >= label.bottom - 2
                    && line.bounds.top < label.bottom + self.height / 25
                    && line.bounds.left >= center - allowance
                    && line.bounds.right <= center + allowance
            })
            .any(|line| {
                normalize(&line.text)
                    .split_whitespace()
                    .filter(|word| similar(word, "level", 1))
                    .take(2)
                    .count()
                    == 2
            })
    }

    fn skill_hint(&self, build: &Build, equipped: Option<&Equipped>) -> Hint {
        for skill in &build.skills {
            if self.already_equipped(equipped, |geared| geared.skills.contains(&skill.gem.id))
                || self.already_owned_card(&skill.gem.name)
            {
                continue;
            }
            if let Some(&target) = self.available_cards.get(&skill.gem.id) {
                let mut hint = Hint::text(format!("Select {}", skill.gem.name));
                hint.target = Some(target);
                return hint;
            }
        }
        Hint::text("No available new build skill on this screen.")
    }

    fn support_hint(&self, build: &Build, equipped: Option<&Equipped>) -> Hint {
        let parent = self
            .support_parent
            .as_ref()
            .and_then(|id| build.skills.iter().find(|skill| &skill.gem.id == id));
        let Some(skill) = parent else {
            return Hint::text(
                "Select a skill from your build in the support sidebar, then click i.",
            );
        };
        for support in &skill.supports {
            if self.already_equipped(equipped, |geared| {
                geared
                    .supports
                    .get(&skill.gem.id)
                    .is_some_and(|gems| gems.contains(&support.id))
            }) {
                continue;
            }
            if let Some(&target) = self.available_cards.get(&support.id) {
                let mut hint = Hint::text(format!(
                    "Select {} \u{2192} {}",
                    support.name, skill.gem.name
                ));
                hint.target = Some(target);
                return hint;
            }
        }
        Hint::text(format!(
            "No available new build support for {}.",
            skill.gem.name
        ))
    }

    fn already_equipped(&self, seen: Option<&Equipped>, has: impl Fn(&Equipped) -> bool) -> bool {
        seen.is_some_and(&has) || self.imported.as_ref().is_some_and(has)
    }

    fn equipped(&self, build: &Build) -> Equipped {
        let mut state = Equipped::default();
        let mut rows: Vec<_> = build
            .skills
            .iter()
            .filter_map(|skill| {
                let position = self.unique_in(&skill.gem.name, |at| {
                    at.left < self.height * 2 / 5 && at.top > self.height / 8
                })?;
                Some((position, skill))
            })
            .collect();
        rows.sort_by_key(|(bounds, _)| bounds.top);
        for (i, (row, skill)) in rows.iter().enumerate() {
            state.skills.insert(skill.gem.id.clone());
            let end = rows
                .get(i + 1)
                .map_or(row.top + (self.height / 18).max(32), |(next, _)| next.top);
            let supports = skill
                .supports
                .iter()
                .filter(|gem| {
                    self.unique(&gem.name).is_some_and(|at| {
                        at.top >= row.top - 4 && at.top < end && at.left >= row.left
                    })
                })
                .map(|gem| gem.id.clone())
                .collect();
            state.supports.insert(skill.gem.id.clone(), supports);
        }
        state
    }

    fn unique(&self, text: &str) -> Option<Bounds> {
        self.unique_in(text, |_| true)
    }

    fn unique_in(&self, text: &str, in_region: impl Fn(Bounds) -> bool) -> Option<Bounds> {
        let needle = normalize(text);
        if needle.is_empty() {
            return None;
        }
        let mut results = self
            .lines
            .iter()
            .flat_map(|line| {
                let count = needle.split_whitespace().count();
                let mut matches = Vec::new();
                if normalize(&line.text) == needle {
                    matches.push(line.bounds);
                } else {
                    for (start, words) in line.words.windows(count).enumerate() {
                        let end = start + count - 1;
                        let first = words[0].1;
                        let last = words[count - 1].1;
                        let gap = (first.bottom - first.top).max(8);
                        let left_clear =
                            start == 0 || first.left - line.words[start - 1].1.right >= gap;
                        let right_clear = end + 1 == line.words.len()
                            || line.words[end + 1].1.left - last.right >= gap;
                        let segment = words
                            .iter()
                            .map(|(word, _)| word.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        if left_clear
                            && right_clear
                            && normalize(&segment) == needle
                            && words
                                .windows(2)
                                .all(|pair| pair[1].1.left - pair[0].1.right <= gap * 2)
                        {
                            matches.push(first.union(last));
                        }
                    }
                }
                matches
            })
            .filter(|rect| in_region(*rect));
        let found = results.next()?;
        results.next().is_none().then_some(found)
    }
}

fn match_imported(build: &Build, skills: &[CharacterSkill]) -> Equipped {
    let mut equipped = Equipped::default();
    for skill in &build.skills {
        let goal = normalize(&skill.gem.name);
        for row in skills
            .iter()
            .filter(|row| row.names.iter().any(|name| normalize(name) == goal))
        {
            equipped.skills.insert(skill.gem.id.clone());
            let socketed = equipped.supports.entry(skill.gem.id.clone()).or_default();
            socketed.extend(
                skill
                    .supports
                    .iter()
                    .filter(|gem| {
                        let expected = normalize(&gem.name);
                        row.supports.iter().any(|name| normalize(name) == expected)
                    })
                    .map(|gem| gem.id.clone()),
            );
        }
    }
    equipped
}

fn normalize(value: &str) -> String {
    value
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn similar(a: &str, b: &str, max: usize) -> bool {
    if a == b {
        return true;
    }
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len().abs_diff(b.len()) > max || b.len() > 64 {
        return false;
    }
    let mut costs = [0; 65];
    for (i, cost) in costs[..=b.len()].iter_mut().enumerate() {
        *cost = i;
    }
    for (i, left) in a.iter().enumerate() {
        let mut previous = costs[0];
        costs[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let old = costs[j + 1];
            costs[j + 1] = (costs[j] + 1)
                .min(old + 1)
                .min(previous + usize::from(left != right));
            previous = old;
        }
    }
    costs[b.len()] <= max
}

struct Frame {
    width: i32,
    height: i32,
    pixels: Vec<u8>,
}

pub fn read(
    window: isize,
    game: RECT,
    path: Option<&PassivePath>,
    build: &Build,
    character: Option<&str>,
) -> io::Result<Scan> {
    let foreground =
        || unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() as isize };
    if foreground() != window {
        return Err(io::Error::other(
            "Focus PoE 2 before inspecting its screen.",
        ));
    }
    let frame = capture(game)?;
    if foreground() != window {
        return Err(io::Error::other("PoE 2 lost focus during the scan."));
    }
    // WinRT's OCR work uses an MTA on a dedicated worker. Pixels stay in memory.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(io::Error::other)?;
    let result = recognize(frame, path, build).map_err(io::Error::other);
    unsafe { RoUninitialize() };
    let mut scan = result?;
    if matches!(scan.panel(), Panel::SkillCutting | Panel::SupportCutting)
        && let Some((written, skills)) = character.and_then(open_pob::imported_skills)
    {
        scan.imported = Some(match_imported(build, &skills));
        scan.imported_at = (written != SystemTime::UNIX_EPOCH).then_some(written);
    }
    Ok(scan)
}

fn capture(game: RECT) -> io::Result<Frame> {
    let (width, height) = (game.right - game.left, game.bottom - game.top);
    if width <= 0 || height <= 0 || width > 7680 || height > 4320 {
        return Err(io::Error::other(
            "The visible game window is outside the supported capture size.",
        ));
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(null_mut());
        if screen.is_null() {
            return Err(io::Error::last_os_error());
        }
        let memory = CreateCompatibleDC(screen);
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let frame = if memory.is_null() || bitmap.is_null() || bits.is_null() {
            Err(io::Error::last_os_error())
        } else {
            let previous = SelectObject(memory, bitmap);
            let copied = BitBlt(
                memory, 0, 0, width, height, screen, game.left, game.top, SRCCOPY,
            );
            let frame = if copied != 0 {
                GdiFlush();
                let pixels = std::slice::from_raw_parts(
                    bits.cast::<u8>(),
                    width as usize * height as usize * 4,
                )
                .to_vec();
                Ok(Frame {
                    width,
                    height,
                    pixels,
                })
            } else {
                Err(io::Error::last_os_error())
            };
            SelectObject(memory, previous);
            frame
        };
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !memory.is_null() {
            DeleteDC(memory);
        }
        ReleaseDC(null_mut(), screen);
        frame
    }
}

fn recognize(
    frame: Frame,
    path: Option<&PassivePath>,
    build: &Build,
) -> windows::core::Result<Scan> {
    let english = Language::CreateLanguage(&HSTRING::from("en-US"))?;
    let engine = OcrEngine::TryCreateFromLanguage(&english)?;
    let max = OcrEngine::MaxImageDimension()? as i32;
    let stride = ((frame.width.max(frame.height) + max - 1) / max).max(1);
    let upscale = if frame.height < 900 && frame.width.max(frame.height) <= max / 2 {
        2
    } else {
        1
    };
    let width = frame.width * upscale / stride;
    let height = frame.height * upscale / stride;
    let result = ocr(&engine, width, height, |x, y| {
        frame.gray(x * stride / upscale, y * stride / upscale)
    })?;
    let mut lines = collect_lines(&result, width, height, stride as f32 / upscale as f32, 0, 0)?;
    let top_right = frame.width * 4 / 5;
    let top_height = frame.height / 7;
    let top_width = frame.width - top_right;
    let mini = ocr(&engine, top_width * 2, top_height * 2, |x, y| {
        frame.gray(top_right + x / 2, y / 2)
    })?;
    let more = collect_lines(&mini, top_width * 2, top_height * 2, 0.5, top_right, 0)?;
    for line in more {
        let text = normalize(&line.text);
        if text.starts_with("skill points") || text.ends_with("search here") {
            if let Some(existing) = lines.iter().position(|entry| {
                let prior = normalize(&entry.text);
                (text.starts_with("skill points") && prior.starts_with("skill points"))
                    || (text.ends_with("search here") && prior.ends_with("search here"))
            }) {
                if text.strip_prefix("skill points ").is_some()
                    || line.bounds.top < lines[existing].bounds.top
                {
                    lines[existing] = line;
                }
            } else {
                lines.push(line);
            }
        }
    }
    let mut scan = Scan {
        lines,
        width: frame.width,
        height: frame.height,
        point_count: None,
        passive_target: None,
        available_cards: HashMap::new(),
        support_parent: None,
        imported: None,
        imported_at: None,
    };
    let inactive = scan.lines.iter().any(|line| {
        normalize(&line.text) == "none"
            && line.bounds.left < frame.width / 6
            && line.bounds.top < frame.height / 7
    });
    if scan.has_passive_tree()
        && !inactive
        && let Some(path) = path
    {
        scan.passive_target = path.target(frame.width, frame.height, &frame.pixels);
    }
    if scan.has_passive_tree()
        && scan.points().is_none()
        && let Some(line) = scan.points_label()
    {
        let text_height = (line.bounds.bottom - line.bounds.top).max(12);
        let x = (frame.width - text_height * 5).max(line.bounds.right);
        let y = (line.bounds.top - 3).max(0);
        let width = frame.width - x;
        let height = (line.bounds.bottom + 3).min(frame.height) - y;
        if width > 0 && height > 0 {
            let digits = ocr(&engine, (width + 8) * 3, (height + 8) * 3, |a, b| {
                let (a, b) = (a / 3 - 4, b / 3 - 4);
                if (0..width).contains(&a)
                    && (0..height).contains(&b)
                    && frame.gray(x + a, y + b) >= 120
                {
                    0
                } else {
                    255
                }
            });
            scan.point_count = digits
                .ok()
                .and_then(|result| {
                    result
                        .Text()
                        .ok()?
                        .to_string_lossy()
                        .trim()
                        .parse::<u16>()
                        .ok()
                })
                .or_else(|| {
                    looks_like_zero(&frame, x, y, width - (text_height / 2).max(8), height)
                        .then_some(0)
                });
        }
    }
    scan.mark_available_cards(&frame, build);
    Ok(scan)
}

fn collect_lines(
    result: &windows::Media::Ocr::OcrResult,
    width: i32,
    height: i32,
    scale: f32,
    x: i32,
    y: i32,
) -> windows::core::Result<Vec<Line>> {
    let (sin, cos) = result
        .TextAngle()
        .ok()
        .and_then(|angle| angle.Value().ok())
        .map_or((0.0, 1.0), |degrees| {
            (degrees as f32).to_radians().sin_cos()
        });
    let (cx, cy) = (width as f32 / 2.0, height as f32 / 2.0);
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let words: Vec<_> = line
            .Words()?
            .into_iter()
            .filter_map(|word| {
                let text = word.Text().ok()?.to_string_lossy();
                let box_ = word.BoundingRect().ok()?;
                let corners = [
                    (box_.X, box_.Y),
                    (box_.X + box_.Width, box_.Y),
                    (box_.X, box_.Y + box_.Height),
                    (box_.X + box_.Width, box_.Y + box_.Height),
                ];
                let bound = corners
                    .into_iter()
                    .map(|(a, b)| {
                        let (a, b) = (a - cx, b - cy);
                        let left = (cx + a * cos - b * sin) * scale + x as f32;
                        let top = (cy + a * sin + b * cos) * scale + y as f32;
                        Bounds {
                            left: left.floor() as i32,
                            top: top.floor() as i32,
                            right: left.ceil() as i32,
                            bottom: top.ceil() as i32,
                        }
                    })
                    .reduce(Bounds::union)?;
                Some((text, bound))
            })
            .collect();
        if let Some(bounds) = words.iter().map(|(_, rect)| *rect).reduce(Bounds::union) {
            lines.push(Line {
                text: line.Text()?.to_string_lossy(),
                bounds,
                words,
            });
        }
    }
    Ok(lines)
}

fn looks_like_zero(frame: &Frame, x: i32, y: i32, width: i32, height: i32) -> bool {
    let lit = |x, y| frame.gray(x, y) >= 150;
    let mut left = x + width;
    let mut top = y + height;
    let mut right = x;
    let mut bottom = y;
    for row in y..y + height {
        for col in x..x + width {
            if lit(col, row) {
                left = left.min(col);
                right = right.max(col);
                top = top.min(row);
                bottom = bottom.max(row);
            }
        }
    }
    let (w, h) = (right - left + 1, bottom - top + 1);
    if h < 8 || w * 2 < h || w >= h {
        return false;
    }
    let (cx, cy) = ((left + right) / 2, (top + bottom) / 2);
    (cy - 1..=cy + 1).all(|row| {
        !lit(cx, row)
            && (left..cx).any(|col| lit(col, row))
            && (cx + 1..=right).any(|col| lit(col, row))
    }) && (top..cy).any(|line| lit(cx, line))
        && (cy + 1..=bottom).any(|line| lit(cx, line))
        && (cy - h / 5..=cy + h / 5).all(|line| !lit(cx, line))
}

impl Frame {
    fn rgb(&self, x: i32, y: i32) -> [u8; 3] {
        let index = ((y * self.width + x) * 4) as usize;
        [
            self.pixels[index + 2],
            self.pixels[index + 1],
            self.pixels[index],
        ]
    }

    fn gray(&self, x: i32, y: i32) -> u8 {
        let [r, g, b] = self.rgb(x, y);
        ((29 * u32::from(b) + 150 * u32::from(g) + 77 * u32::from(r)) >> 8) as u8
    }

    fn enabled_card(&self, label: Bounds) -> Option<Bounds> {
        // The game desaturates a blocked gem's icon. Sample inside the icon,
        // keeping the colored wood, trim, tooltip, and neighboring cards out.
        let center = (label.left + label.right) / 2;
        let radius = (self.height * 17 / 1000).max(8);
        let offset = self.height * 39 / 1000;
        let y = label.top - offset;
        if center - radius < 0
            || center + radius >= self.width
            || y - radius < 0
            || y + radius >= self.height
        {
            return None;
        }
        let mut colored = 0;
        let mut total = 0;
        for dy in (-radius..=radius).step_by(2) {
            for dx in (-radius..=radius).step_by(2) {
                if dx * dx + dy * dy > radius * radius {
                    continue;
                }
                total += 1;
                let [r, g, b] = self.rgb(center + dx, y + dy);
                let bright = r.max(g).max(b);
                let dark = r.min(g).min(b);
                if bright >= 86 && bright - dark >= 42 {
                    colored += 1;
                }
            }
        }
        if colored * 12 < total {
            return None;
        }
        let edge = self.height * 25 / 1000;
        Some(Bounds {
            left: label.left.min(center - edge),
            right: label.right.max(center + edge),
            top: (y - edge).max(0),
            bottom: label.bottom,
        })
    }

    fn expanded_support_row(&self, label: Bounds) -> bool {
        // Only the selected skill exposes a horizontal row of sockets below its name.
        let x = label.left - self.height * 22 / 1000;
        let y = label.top + self.height * 45 / 1000;
        let spacing = self.height * 35 / 1000;
        let base = (self.height * 12 / 1000).max(7);
        let offset = (self.height * 6 / 1000).max(4);
        let gold = |x, y| {
            if !(0..self.width).contains(&x) || !(0..self.height).contains(&y) {
                return false;
            }
            let [r, g, b] = self.rgb(x, y).map(i32::from);
            r > 90 && g > 69 && r > g + 7 && g > b + 14
        };
        let directions = [
            (10, 0),
            (7, 7),
            (0, 10),
            (-7, 7),
            (-10, 0),
            (-7, -7),
            (0, -10),
            (7, -7),
        ];
        let ring = |cx: i32, cy: i32| {
            directions
                .iter()
                .filter(|&&(dx, dy)| {
                    (base * 3 / 4..=base * 5 / 4).any(|r| gold(cx + dx * r / 10, cy + dy * r / 10))
                })
                .count()
        };
        for dy in (-offset..=offset).step_by(2) {
            for dx in (-offset..=offset).step_by(2) {
                let first = ring(x + dx, y + dy);
                let second = ring(x + dx + spacing, y + dy);
                if first >= 5 && second >= 5 && first + second >= 12 {
                    return true;
                }
            }
        }
        false
    }
}

fn ocr(
    engine: &OcrEngine,
    width: i32,
    height: i32,
    read: impl Fn(i32, i32) -> u8,
) -> windows::core::Result<windows::Media::Ocr::OcrResult> {
    let mut pixels = Vec::with_capacity(width as usize * height as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.push(read(x, y));
        }
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&pixels)?;
    let buffer = writer.DetachBuffer()?;
    let bitmap =
        SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Gray8, width, height)?;
    engine.RecognizeAsync(&bitmap)?.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(lines: &[(&str, i32, i32)]) -> Scan {
        let lines = lines
            .iter()
            .map(|&(text, x, y)| Line {
                text: text.into(),
                bounds: Bounds {
                    left: x,
                    top: y,
                    right: x + 120,
                    bottom: y + 18,
                },
                words: Vec::new(),
            })
            .collect();
        Scan {
            lines,
            width: 1920,
            height: 1080,
            point_count: None,
            passive_target: None,
            available_cards: HashMap::new(),
            support_parent: None,
            imported: None,
            imported_at: None,
        }
    }

    fn plan() -> Build {
        Build::import(r#"<PathOfBuilding2><Skills>
            <Skill><Gem nameSpec="Lightning Arrow" gemId="Metadata/Items/Gems/SkillGemLightningArrow"/>
                <Gem nameSpec="Rapid Attacks I" gemId="Metadata/Items/Gems/SupportGemMartialTempo"/></Skill>
            <Skill><Gem nameSpec="Lightning Rod" gemId="Metadata/Items/Gems/SkillGemLightningRod"/></Skill>
        </Skills></PathOfBuilding2>"#, None).unwrap()
    }

    #[test]
    fn selects_next_visible_skill_and_support_after_observing_equipped_skill() {
        let plan = plan();
        let mut installed = None;
        let equipped = scan(&[
            ("Skills", 350, 40),
            ("Support Gem Capacity", 350, 70),
            ("Lightning Arrow", 250, 280),
        ]);
        assert_eq!(equipped.panel() as u8, Panel::Skills as u8);
        equipped.advise(&plan, &mut installed, false);
        let mut gem = scan(&[
            ("Gemcutting", 700, 40),
            ("Lightning Arrow", 810, 370),
            ("Lightning Rod", 810, 420),
        ]);
        let rect = gem.card_label("Lightning Rod").unwrap();
        gem.available_cards
            .insert(plan.skills[1].gem.id.clone(), rect);
        let selection = gem.advise(&plan, &mut installed, false).unwrap();
        assert_eq!(selection.text, "Select Lightning Rod");
        assert_eq!(selection.target.unwrap().bottom, 438);
        let mut support = scan(&[
            ("Support Gemcutting", 700, 40),
            ("Rapid Attacks I", 810, 370),
        ]);
        let rect = support.card_label("Rapid Attacks I").unwrap();
        support.support_parent = Some(plan.skills[0].gem.id.clone());
        support
            .available_cards
            .insert(plan.skills[0].supports[0].id.clone(), rect);
        let selection = support.advise(&plan, &mut installed, false).unwrap();
        assert_eq!(
            selection.text,
            "Select Rapid Attacks I \u{2192} Lightning Arrow"
        );
        assert!(selection.target.is_some());
    }

    #[test]
    fn requires_passive_screen_markers_and_refuses_an_ambiguous_box() {
        let passive = scan(&[
            ("Passive Skills", 820, 40),
            ("Skill Points: 0", 1670, 50),
            ("Build Planner", 30, 40),
        ]);
        assert_eq!(passive.points(), Some(0));
        assert_eq!(passive.panel(), Panel::Passives);
        assert!(passive.advise(&plan(), &mut None, true).is_some());
        let chat = scan(&[("Build Planner", 40, 850), ("Skill Points 1", 800, 800)]);
        assert!(chat.advise(&plan(), &mut None, true).is_none());
        let duplicate = scan(&[
            ("Gemcutting", 800, 40),
            ("Lightning Arrow", 980, 300),
            ("Lightning Arrow", 640, 580),
        ]);
        assert!(
            duplicate
                .advise(&plan(), &mut None, false)
                .unwrap()
                .target
                .is_none()
        );
    }

    #[test]
    fn ignores_a_grayscale_gem_card_and_boxes_an_enabled_card() {
        let mut frame = Frame {
            width: 640,
            height: 640,
            pixels: vec![0; 640 * 640 * 4],
        };
        let grey = Bounds {
            left: 270,
            top: 160,
            right: 310,
            bottom: 175,
        };
        let colored = Bounds {
            left: 350,
            top: 160,
            right: 390,
            bottom: 175,
        };
        for y in 120..155 {
            for x in 272..312 {
                let at = (y * 640 + x) * 4;
                frame.pixels[at..at + 4].copy_from_slice(&[150, 150, 150, 0]);
            }
            for x in 350..390 {
                let at = (y * 640 + x) * 4;
                frame.pixels[at..at + 4].copy_from_slice(&[220, 130, 50, 0]);
            }
        }
        assert!(frame.enabled_card(grey).is_none());
        let bounds = frame.enabled_card(colored).unwrap();
        assert!(bounds.top < colored.top);
        assert_eq!(bounds.bottom, colored.bottom);
    }

    #[test]
    fn excludes_offscreen_socketed_supports_for_the_matching_parent_only() {
        let plan = Build::import(
            r#"<PathOfBuilding2><Skills>
                <Skill><Gem nameSpec="Lightning Arrow" gemId="Metadata/Items/Gems/SkillGemLightningArrow"/>
                <Gem nameSpec="Rapid Attacks I" gemId="Metadata/Items/Gems/SupportGemMartialTempo"/>
                <Gem nameSpec="Elemental Armament I" gemId="Metadata/Items/Gems/SupportGemPrimalArmament"/></Skill>
                <Skill><Gem nameSpec="Lightning Rod" gemId="Metadata/Items/Gems/SkillGemLightningRod"/>
                <Gem nameSpec="Rapid Attacks I" gemId="Metadata/Items/Gems/SupportGemMartialTempo"/></Skill>
                </Skills></PathOfBuilding2>"#, None,
        ).unwrap();
        let mut screen = scan(&[
            ("Support Gemcutting", 700, 40),
            ("Rapid Attacks I", 810, 370),
            ("Elemental Armament I", 815, 460),
        ]);
        let support = &plan.skills[0].supports[0];
        screen.available_cards.insert(
            support.id.clone(),
            screen.card_label(&support.name).unwrap(),
        );
        let support = &plan.skills[0].supports[1];
        screen.available_cards.insert(
            support.id.clone(),
            screen.card_label(&support.name).unwrap(),
        );
        screen.imported = Some(match_imported(
            &plan,
            &[
                CharacterSkill {
                    names: vec!["Lightning Arrow".into()],
                    supports: vec!["Rapid Attacks I".into()],
                },
                CharacterSkill {
                    names: vec!["Lightning Rod".into()],
                    supports: vec![],
                },
            ],
        ));
        screen.support_parent = Some(plan.skills[0].gem.id.clone());
        assert_eq!(
            screen.advise(&plan, &mut None, false).unwrap().text,
            "Select Elemental Armament I \u{2192} Lightning Arrow"
        );
        screen.support_parent = Some(plan.skills[1].gem.id.clone());
        assert_eq!(
            screen.advise(&plan, &mut None, false).unwrap().text,
            "Select Rapid Attacks I \u{2192} Lightning Rod"
        );
    }
}
