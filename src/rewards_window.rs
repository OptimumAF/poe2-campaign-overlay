use std::{
    cell::RefCell,
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::Arc,
};

use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
        Graphics::Gdi::{
            BeginPaint, DC_BRUSH, DEFAULT_GUI_FONT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT,
            DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DrawFocusRect, EndPaint, GetStockObject, HDC,
            InvalidateRect, PAINTSTRUCT, SetBkColor, SetDCBrushColor, SetTextColor, UpdateWindow,
        },
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::{
                    CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_FILEMUSTEXIST,
                    OFN_NOCHANGEDIR, OFN_NOTESTFILECREATE, OFN_PATHMUSTEXIST, OPENFILENAMEW,
                },
                EM_SETCUEBANNER, EM_SETLIMITTEXT, EM_SETSEL, ICC_BAR_CLASSES, INITCOMMONCONTROLSEX,
                InitCommonControlsEx, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, SetWindowTheme,
                TBM_SETPOS, TBM_SETRANGEMAX, TBS_NOTICKS,
            },
            Input::KeyboardAndMouse::{
                EnableWindow, GetKeyState, SetFocus, VK_CONTROL, VK_INSERT, VK_MENU, VK_RETURN,
                VK_SHIFT,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

use crate::{
    build::{self, Build, Link},
    campaign_edition::{
        Config as EditionConfig, Edition, Preview as EditionPreview, Selection as EditionSelection,
        Start, has_named_run, is_full_release, paired_file, profile_sidecar,
    },
    client_log::history::HistoryStatus,
    guide::{Guide, Tracker},
    guide_progress::Progress,
    item_clipboard::Clipboard as ItemClipboard,
    item_inspection::{Inspection, ItemKind, ItemSnapshot},
    log_setup::{
        LOCK_OBJECTIVES, RESUME_FOLLOWING, Status, TRACKING_CONTROL, TRACKING_REQUEST,
        TRACKING_RESPONSE, TrackingStatus, UNLOCK_OBJECTIVES,
    },
    native_layout::{AccessibleNames, NativeLayout, PerMonitorDpi},
    open_pob,
    preferences::{Backdrop, Preferences},
    quest_choices::{self, QUESTS, QuestPlans, REASON_LIMIT},
    reward_catalog::{self, Reward},
    reward_log::{ChoiceOverride, Observations},
    rewards::Checklist,
    storage,
    tool_hub::{self, Pin, Tool},
    windows::{
        Font, active_character, active_progress_review, box_at, draw_text, fill, rgb, send_tool_pin,
    },
};

#[path = "currency_controls.rs"]
mod currency_controls;
use currency_controls::CurrencyControls;
#[path = "craft_eligibility_controls.rs"]
mod craft_eligibility_controls;
use craft_eligibility_controls as eligibility;
#[path = "craft_project_controls.rs"]
mod craft_project_controls;
use craft_project_controls as projects;
#[path = "filter_controls.rs"]
mod filter_controls;
use filter_controls::FilterControls;
#[path = "filter_protection_controls.rs"]
mod filter_protection_controls;
use filter_protection_controls as protection;
#[path = "gear_controls.rs"]
mod gear_controls;
use gear_controls::CompareControls;
#[path = "item_decision_controls.rs"]
mod item_decision_controls;
use item_decision_controls as decision;
#[path = "hub_controls.rs"]
mod hub_controls;
use hub_controls::{CLEAR_PIN, HubControls, INSPECT_RESULT, OPEN_TOOL, PIN_RESULT, TOOL_DETAILS};
#[path = "review_controls.rs"]
mod review_controls;
use review_controls::ReviewControls;
#[path = "smart_rolling_controls.rs"]
mod smart_rolling_controls;
#[cfg(test)]
use crate::craft_check::{SAMPLE as CRAFT_SAMPLE, Settings as CraftSettings};
use smart_rolling_controls::CraftControls;
#[path = "spirit_controls.rs"]
mod spirit_controls;
use spirit_controls::SpiritControls;
#[path = "trade_controls.rs"]
mod trade_controls;
use trade_controls::TradeControls;
#[path = "pace_controls.rs"]
mod pace_controls;
use pace_controls::PaceControls;
#[path = "timer_controls.rs"]
mod timer_controls;
use timer_controls::TimerControls;
#[path = "campaign_controls.rs"]
mod campaign_controls;
use campaign_controls::BrowserControls;
#[path = "guide_update_controls.rs"]
mod guide_update_controls;
use guide_update_controls::UpdateControls;
#[path = "profile_controls.rs"]
mod profile_controls;
use profile_controls::ProfileControls;
#[path = "ascendancy_controls.rs"]
mod ascendancy_controls;
use ascendancy_controls::AscendancyControls;
#[path = "town_controls.rs"]
mod town_controls;
use town_controls::TownControls;
#[path = "cleanup_controls.rs"]
mod cleanup_controls;
use cleanup_controls::CleanupControls;
#[path = "route_controls.rs"]
mod route_controls;
use route_controls::RouteControls;
#[path = "waystone_controls.rs"]
mod waystone_controls;
use waystone_controls::WaystoneControls;

const CHARACTER: u16 = 101;
const USE_CHARACTER: u16 = 102;
const SECTION: u16 = 103;
const CLAIM_REWARD: u16 = 238;
const CLAIM_BENEFIT: u16 = 239;
const RECORD_BENEFIT: u16 = 240;
const FIRST_ROW: u16 = 120;
const ROWS: usize = 8;
const REWARDS_NAV: u16 = 131;
const SETTINGS_NAV: u16 = 132;
const BACKDROP: u16 = 133;
const PIN: u16 = 134;
const REVEAL_PAGE: u32 = WM_APP + 3;
const FILTER_REWARDS: usize = 0x4361_5200;
const FILTER_CLEANUP: usize = FILTER_REWARDS + 16;
const FILTER_ASCENDANCY: usize = FILTER_REWARDS + 17;
const OPACITY: u16 = 135;
const BUILD_NAV: u16 = 136;
const BUILD_SOURCE: u16 = 137;
const BUILD_CHARACTER: u16 = 138;
const BUILD_LEVEL: u16 = 139;
const BROWSE_BUILD: u16 = 140;
const LINK_BUILD: u16 = 141;
const CLEAR_BUILD: u16 = 142;
const OPEN_POB: u16 = 143;
const EXPORT_PLANNER: u16 = 144;
const SAVE_PLANNER_COPY: u16 = 235;
const SCREEN_GUIDANCE_BETA: u16 = 145;
const PROGRESS_NAV: u16 = 146;
const PROGRESS_REPORT: u16 = 147;
const REFRESH_PROGRESS: u16 = 236;
const EDITION_NAV: u16 = 148;
const CAMPAIGN_EDITION: u16 = 149;
const LEAGUE_PROFILE: u16 = 150;
const EDITION_CHARACTER: u16 = 151;
const EDITION_START: u16 = 152;
const EDITION_PREVIEW: u16 = 153;
const EDITION_SAVE: u16 = 154;
const EDITION_REVIEW: u16 = 155;
const EDITION_DISCARD: u16 = 241;
const EDITION_RESTART: &str = "Close Settings and the campaign overlay, then reopen the overlay to apply the saved selection.";
const CRAFT_NAV: u16 = 156;
const CRAFT_NAME: u16 = 157;
const CRAFT_REGEX: u16 = 158;
const CRAFT_ENABLE: u16 = 159;
const CRAFT_CONFETTI: u16 = 160;
const CRAFT_PREVIEW: u16 = 161;
const CRAFT_SAVE: u16 = 162;
const CRAFT_REVIEW: u16 = 163;
const INSPECT_NAV: u16 = 164;
const INSPECT_PASTE: u16 = 165;
const INSPECT_CLEAR: u16 = 166;
const INSPECT_CRAFT: u16 = 167;
const INSPECT_FIELDS: u16 = 168;
const INSPECT_SOURCE: u16 = 169;
const INSPECT_COMPARE: u16 = 170;
const TOOL_INSPECT_TAB: u16 = 171;
const TOOL_COMPARE_TAB: u16 = 172;
const TOOL_WAYSTONE_TAB: u16 = 173;
const TOOL_FILTER_TAB: u16 = 174;
const TOOL_SPIRIT_TAB: u16 = 175;
const TOOL_TRADE_TAB: u16 = 176;
const REVIEW_NAV: u16 = 177;
const TOWN_NAV: u16 = 237;
const QUEST_NAV: u16 = 210;
const QUEST_PICK: u16 = 211;
const REWARD_PICK: u16 = 212;
const CHOICE_REASON: u16 = 213;
const SAVE_CHOICE: u16 = 214;
const PREVIEW_OVERLAY: u16 = 215;
const TRACKING_LOG: u16 = 216;
const TRACKING_RESUME: u16 = 219;
const TRACKING_LOCK: u16 = 233;
const QUEST_OPEN_BUILD: u16 = 234;
const REWARD_TIMER: usize = 1;
const TBM_GETPOS: u32 = WM_USER;
const CONTENT: u32 = rgb(25, 28, 34);
const FIELD: u32 = rgb(38, 42, 50);

const SIDE: u32 = rgb(17, 20, 25);
const SELECTED: u32 = rgb(45, 50, 59);
const BODY: u32 = rgb(234, 237, 240);
const MUTED: u32 = rgb(166, 172, 181);
const SOFT: u32 = rgb(173, 181, 193);
const AMBER: u32 = rgb(240, 185, 107);
const RULE: u32 = rgb(49, 54, 63);
const COMPACT_HUD: u16 = 217;
const RESET_HUD_POSITION: u16 = 218;
const LOWER_HUD_POSITION: u16 = 242;
const TOP_LEFT_HUD_POSITION: u16 = 243;

/// Settings placement buttons: the anchor and offset each one saves. Reset and Lower keep
/// the historical top-center anchor; Top-left measures later drags from the left corner.
fn hud_placement(id: u16) -> Option<(crate::preferences::HudAnchor, (i32, i32))> {
    use crate::preferences::HudAnchor;
    match id {
        RESET_HUD_POSITION => Some((HudAnchor::TopCenter, (0, 0))),
        LOWER_HUD_POSITION => Some((
            HudAnchor::TopCenter,
            (0, crate::windows::HUD_HEADER_CLEARANCE),
        )),
        TOP_LEFT_HUD_POSITION => Some((HudAnchor::TopLeft, (0, 0))),
        _ => None,
    }
}
const SETTINGS_CANVAS: (i32, i32) = (850, 650);
const ROUTE_NAV: u16 = 741;
const ASCENDANCY_NAV: u16 = 746;
const CAMPAIGN_NAV: u16 = 755;
const NAVIGATION: [(u16, &str, i32); 13] = [
    (CAMPAIGN_NAV, "Campaign Guide", 112),
    (REWARDS_NAV, "Permanent Rewards", 138),
    (ASCENDANCY_NAV, "Ascendancy Trials", 164),
    (QUEST_NAV, "Quest Choices", 190),
    (EDITION_NAV, "Campaign Edition", 216),
    (PROGRESS_NAV, "Saved Progress", 242),
    (TOWN_NAV, "Town Errands", 268),
    (ROUTE_NAV, "Route Preferences", 294),
    (BUILD_NAV, "Build Guidance", 350),
    (REVIEW_NAV, "Character Review", 384),
    (INSPECT_NAV, "Item Tools", 448),
    (CRAFT_NAV, "Smart Rolling", 482),
    (SETTINGS_NAV, "Overlay & Tracking", 546),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Rewards,
    Overlay,
    Build,
    Progress,
    Edition,
    Craft,
    Inspect,
    Compare,
    Choices,
    Waystone,
    Filter,
    Spirit,
    Tools,
    Trade,
    Review,
    Town,
    Cleanup,
    Route,
    Ascendancy,
    Campaign,
    Pace,
    Timer,
    GuideUpdates,
    Profiles,
    Currency,
    FilterProtection,
    CraftEligibility = 27,
    CraftProject = 28,
}

impl Section {
    fn tool(self) -> Option<Tool> {
        match self {
            Self::Inspect => Some(Tool::Inspect),
            Self::Compare => Some(Tool::Compare),
            Self::Waystone => Some(Tool::Waystone),
            Self::Filter => Some(Tool::Filter),
            Self::Spirit => Some(Tool::Spirit),
            Self::Trade => Some(Tool::Trade),
            Self::Currency => Some(Tool::Currency),
            Self::CraftEligibility => Some(Tool::Eligibility),
            Self::CraftProject => Some(Tool::CraftProject),
            _ => None,
        }
    }

    fn item_tool(self) -> bool {
        matches!(self, Self::Tools | Self::FilterProtection) || self.tool().is_some()
    }

    fn has_tool_context(self) -> bool {
        self.item_tool()
            && !matches!(
                self,
                Self::Currency
                    | Self::FilterProtection
                    | Self::CraftEligibility
                    | Self::CraftProject
            )
    }

    fn has_campaign_details(self) -> bool {
        matches!(
            self,
            Self::Rewards
                | Self::Cleanup
                | Self::Choices
                | Self::Town
                | Self::Progress
                | Self::Edition
                | Self::Ascendancy
        )
    }
}

impl From<Tool> for Section {
    fn from(tool: Tool) -> Self {
        match tool {
            Tool::Inspect => Self::Inspect,
            Tool::Compare => Self::Compare,
            Tool::Waystone => Self::Waystone,
            Tool::Filter => Self::Filter,
            Tool::Spirit => Self::Spirit,
            Tool::Trade => Self::Trade,
            Tool::Currency => Self::Currency,
            Tool::Eligibility => Self::CraftEligibility,
            Tool::CraftProject => Self::CraftProject,
        }
    }
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

#[derive(Clone, Default, Eq, PartialEq)]
struct QuestChoice {
    reward: usize,
    reason: String,
}

struct Dialog {
    window: HWND,
    checklist: Checklist,
    standalone: bool,
    preview: bool,
    group: usize,
    groups: reward_catalog::Groups,
    page: Section,
    prefs_path: Option<PathBuf>,
    progress_path: Option<PathBuf>,
    preferences: Preferences,
    reward_fields: [HWND; 3],
    reward_choice_fields: [HWND; 3],
    reward_choice_context: RefCell<Option<(usize, Option<String>)>>,
    settings_fields: [HWND; 8],
    tracking_fields: [HWND; 7],
    reward_history: Option<HistoryStatus>,
    build_fields: [HWND; 10],
    progress_report: HWND,
    edition: EditionControls,
    craft: CraftControls,
    inspect: InspectControls,
    compare: CompareControls,
    waystone: WaystoneControls,
    filter: FilterControls,
    spirit: SpiritControls,
    hub: HubControls,
    tool_notice: Option<String>,
    tool_context: String,
    tool_tabs: [HWND; 6],
    trade: TradeControls,
    review: ReviewControls,
    town: TownControls,
    cleanup: RefCell<CleanupControls>,
    route: RouteControls,
    ascendancy: AscendancyControls,
    campaign: BrowserControls,
    guide_updates: UpdateControls,
    profiles: ProfileControls,
    currency: CurrencyControls,
    protection: protection::ProtectionControls,
    eligibility: eligibility::EligibilityControls,
    projects: projects::ProjectControls,
    pace: PaceControls,
    timer: TimerControls,
    details_revealed: bool,
    open_cleanup: HWND,
    quest_fields: [HWND; 4],
    quest_open_build: HWND,
    quest_group: usize,
    quest_key: Option<String>,
    quest_status: Option<String>,
    quest_saved: QuestChoice,
    quest_drafts: BTreeMap<(String, usize), QuestChoice>,
    export_control: HWND,
    beta_control: HWND,
    log_path: PathBuf,
    linked: Link,
    build_status: Option<String>,
    selector: HWND,
    header: HWND,
    status: HWND,
    layout: NativeLayout,
    _accessible_names: AccessibleNames,
    rows: [HWND; ROWS],
    reward_labels: [HWND; ROWS],
}

struct EditionControls {
    current: HWND,
    queued: HWND,
    edition: HWND,
    league: HWND,
    character: HWND,
    start: HWND,
    preview: HWND,
    save: HWND,
    discard: HWND,
    review: HWND,
    previewed: Option<(EditionSelection, EditionPreview)>,
    shown: EditionSelection,
}

struct InspectControls {
    item: Inspection,
    decision: decision::DecisionControls,
    paste: HWND,
    clear: HWND,
    craft: HWND,
    compare: HWND,
    fields: HWND,
    source: HWND,
    status: String,
}

impl InspectControls {
    fn new(window: HWND, decision_path: Option<PathBuf>) -> io::Result<Self> {
        let button = |id, title, bounds| {
            control(
                window,
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let pane = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP
                    | WS_BORDER
                    | WS_VSCROLL
                    | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            )
        };
        let inspect = Self {
            item: Inspection::default(),
            paste: button(INSPECT_PASTE, "Paste item", (222, 154, 130, 33))?,
            clear: button(INSPECT_CLEAR, "Clear", (361, 154, 82, 33))?,
            compare: button(INSPECT_COMPARE, "Compare this item", (476, 154, 166, 33))?,
            craft: button(INSPECT_CRAFT, "Use in Smart Rolling", (652, 154, 165, 33))?,
            decision: decision::DecisionControls::new(window, decision_path)?,
            fields: pane(INSPECT_FIELDS, (222, 251, 286, 331))?,
            source: pane(INSPECT_SOURCE, (523, 251, 294, 331))?,
            status: String::from(
                "Copy an English item in PoE 2, then press Ctrl+V or Ctrl+Shift+I here.",
            ),
        };
        inspect.render();
        Ok(inspect)
    }

    fn show(&self, visible: bool) {
        for control in [self.paste, self.clear, self.craft, self.compare] {
            set_visible(control, visible);
        }
        for control in [self.fields, self.source] {
            set_visible(
                control,
                visible && !self.decision.opened && self.item.current().is_some(),
            );
        }
        self.decision.show(visible);
    }

    fn paste(&mut self, read: impl FnOnce() -> Option<String>) {
        self.status = match self.item.inspect_once(read) {
            Ok(()) => {
                self.render();
                if self
                    .item
                    .current()
                    .is_some_and(|item| item.unidentified.is_some())
                {
                    "This item is unidentified. Some modifiers will be missing from the copy."
                        .into()
                } else {
                    "Parsed fields show the line numbers in the copied text.".into()
                }
            }
            Err(error) => {
                let retained = if self.item.current().is_some() {
                    " Previous item kept."
                } else {
                    ""
                };
                format!("{error}{retained}")
            }
        };
    }

    fn clear(&mut self) {
        self.item.clear();
        self.status = "Item cleared. Press Ctrl+V to inspect another.".into();
        self.render();
    }

    fn render(&self) {
        let item = self.item.current();
        if let Some(item) = &item {
            label(self.fields, &item.summary().replace('\n', "\r\n"));
            label(self.source, &item.raw().replace('\n', "\r\n"));
        } else {
            label(self.fields, "");
            label(self.source, "");
        }
        label(self.compare, self.handoff_title());
        unsafe {
            EnableWindow(self.clear, i32::from(item.is_some()));
            EnableWindow(self.craft, i32::from(item.is_some()));
            EnableWindow(
                self.compare,
                i32::from(item.as_deref().is_some_and(Self::supports_handoff)),
            );
        }
    }

    fn supports_handoff(item: &ItemSnapshot) -> bool {
        matches!(item.kind, ItemKind::Waystone | ItemKind::Tablet)
            || crate::gear_compare::is_equipment(item)
    }

    fn handoff_title(&self) -> &'static str {
        match self.item.current().map(|item| item.kind) {
            Some(ItemKind::Waystone) => "Check Waystone",
            Some(ItemKind::Tablet) => "Add to Waystone Check",
            _ => "Compare this item",
        }
    }
}

impl EditionControls {
    fn new(window: HWND) -> io::Result<Self> {
        let combo = |id, bounds| {
            control(
                window,
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
            )
        };
        let edit = |id, bounds| {
            control(
                window,
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
            )
        };
        let button = |id, text, bounds| {
            control(
                window,
                w!("BUTTON"),
                text,
                bounds,
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        use windows_sys::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};
        let current = control(
            window,
            w!("STATIC"),
            "",
            (222, 115, 409, 22),
            0,
            SS_ENDELLIPSIS | SS_NOPREFIX,
        )?;
        let queued = control(
            window,
            w!("STATIC"),
            "",
            (222, 140, 595, 36),
            0,
            SS_NOPREFIX,
        )?;
        let edition = combo(CAMPAIGN_EDITION, (222, 208, 287, 137))?;
        let league = edit(LEAGUE_PROFILE, (530, 208, 287, 28))?;
        let character = edit(EDITION_CHARACTER, (222, 269, 287, 28))?;
        let start = combo(EDITION_START, (530, 269, 287, 153))?;
        let preview = button(EDITION_PREVIEW, "Preview selection", (222, 315, 169, 32))?;
        let save = button(EDITION_SAVE, "Save for next launch", (407, 315, 186, 32))?;
        let discard = button(
            EDITION_DISCARD,
            "Discard queued change",
            (609, 315, 208, 32),
        )?;
        let review = control(
            window,
            w!("EDIT"),
            "",
            (222, 383, 595, 204),
            EDITION_REVIEW,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        for (_, title) in Edition::CHOICES {
            combo_add(edition, title);
        }
        for (_, title) in Start::CHOICES {
            combo_add(start, title);
        }
        unsafe {
            SendMessageW(
                league,
                EM_SETCUEBANNER,
                1,
                w!("Blank uses Default") as LPARAM,
            );
            SendMessageW(character, EM_SETCUEBANNER, 1, w!("In-game name") as LPARAM);
            SendMessageW(league, EM_SETLIMITTEXT, 32, 0);
            SendMessageW(character, EM_SETLIMITTEXT, 80, 0);
            EnableWindow(save, 0);
            EnableWindow(discard, 0);
        }
        Ok(Self {
            current,
            queued,
            edition,
            league,
            character,
            start,
            preview,
            save,
            discard,
            review,
            previewed: None,
            shown: EditionSelection::default(),
        })
    }

    fn handles(&self) -> [HWND; 10] {
        [
            self.current,
            self.queued,
            self.edition,
            self.league,
            self.character,
            self.start,
            self.preview,
            self.save,
            self.discard,
            self.review,
        ]
    }

    fn choices(&self) -> io::Result<(Edition, Start)> {
        let edition = unsafe { SendMessageW(self.edition, CB_GETCURSEL, 0, 0) } as usize;
        let start = unsafe { SendMessageW(self.start, CB_GETCURSEL, 0, 0) } as usize;
        let (Some(&(edition, _)), Some(&(start, _))) =
            (Edition::CHOICES.get(edition), Start::CHOICES.get(start))
        else {
            return Err(io::Error::other("Choose an edition and starting point."));
        };
        Ok((edition, start))
    }

    fn draft_help(&self) -> String {
        let Ok((edition, start)) = self.choices() else {
            return "Choose a game edition and a starting point.".into();
        };
        let hint = match start {
            Start::Saved if edition == Edition::EarlyAccess => {
                "For Acts 5 and 6, choose Full Release 1.0 and a starting point. Your Early Access profile stays available."
            }
            Start::Saved => {
                "Already playing 1.0? Keep Continue saved route, then enter a zone to sync. Use Starting point to bring over an Early Access character."
            }
            Start::Fresh => {
                "Enter your character name. Use a new league profile to keep the run separate."
            }
            _ if edition != Edition::FullRelease => {
                "Select Full Release 1.0 to bring over an Early Access character."
            }
            _ => {
                "Enter your Early Access character name and leave League profile blank. Preview selection shows which checkmarks can carry over."
            }
        };
        format!("{}\r\n\r\n{hint}", edition.coverage())
    }

    fn selection(&self) -> io::Result<EditionSelection> {
        let (edition, start) = self.choices()?;
        let league = window_text(self.league);
        let character = window_text(self.character);
        let selection =
            EditionSelection::new(edition, &league, &character, start).inspect_err(|_| {
                let invalid_character = (!character.trim().is_empty() || start != Start::Saved)
                    && !crate::client_log::character_name(character.trim())
                    || character.trim().chars().count() > 40;
                let field = if !league
                    .trim()
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                {
                    self.league
                } else if invalid_character {
                    self.character
                } else if start.imports() && edition != Edition::FullRelease {
                    self.edition
                } else {
                    self.league
                };
                unsafe { SetFocus(field) };
            })?;
        if !self.shown.run.is_empty()
            && selection.edition == self.shown.edition
            && selection.league == self.shown.league
        {
            if !selection
                .character
                .eq_ignore_ascii_case(&self.shown.character)
            {
                unsafe { SetFocus(self.character) };
                return Err(io::Error::other(
                    "Open Campaign Profiles to choose or create a run for another character.",
                ));
            }
            selection.with_run(&self.shown.run)
        } else {
            Ok(selection)
        }
    }

    fn set_selection(&mut self, value: &EditionSelection) {
        let edition = Edition::CHOICES
            .iter()
            .position(|(edition, _)| *edition == value.edition)
            .unwrap_or(0);
        let start = Start::CHOICES
            .iter()
            .position(|(start, _)| *start == value.start)
            .unwrap_or(0);
        unsafe {
            SendMessageW(self.edition, CB_SETCURSEL, edition, 0);
            SendMessageW(self.start, CB_SETCURSEL, start, 0);
        }
        label(self.league, &value.league);
        label(self.character, &value.character);
        self.shown = value.clone();
        self.clear_preview();
    }

    fn clear_preview(&mut self) {
        self.previewed = None;
        unsafe {
            EnableWindow(self.save, 0);
            InvalidateRect(self.preview, null(), 0);
        }
    }

    fn show_profiles(&self, current: &EditionSelection, next: Option<&EditionSelection>) {
        fn profile(selection: &EditionSelection) -> String {
            let edition = Edition::CHOICES
                .iter()
                .find(|(edition, _)| *edition == selection.edition)
                .map_or("", |(_, title)| title);
            let league = if selection.league.is_empty() {
                "Default"
            } else {
                &selection.league
            };
            let mut title = format!("{edition} / {league}");
            if !selection.run.is_empty() {
                title.push_str(" / ");
                title.push_str(&selection.run);
            }
            if !selection.character.is_empty() {
                title.push_str(" · ");
                title.push_str(&selection.character);
            }
            title
        }
        label(
            self.current,
            &format!("Active profile · {}", profile(current)),
        );
        label(
            self.queued,
            &match next {
                Some(selection) => format!("Next launch · {}", profile(selection)),
                None => "Next launch · Keep the active profile".into(),
            },
        );
    }
}

pub fn run(path: PathBuf, log_path: PathBuf) -> io::Result<()> {
    run_page(path, log_path, Section::Rewards)
}

pub fn run_tools(path: PathBuf, log_path: PathBuf) -> io::Result<()> {
    run_page(path, log_path, Section::Tools)
}

pub fn run_settings(path: PathBuf, log_path: PathBuf) -> io::Result<()> {
    run_page(path, log_path, Section::Overlay)
}

pub fn run_smart_rolling(path: PathBuf, log_path: PathBuf) -> io::Result<()> {
    run_page(path, log_path, Section::Craft)
}

fn run_page(path: PathBuf, log_path: PathBuf, page: Section) -> io::Result<()> {
    if open(Some(path), true, 0, true, page, log_path, None)?.is_none() {
        return Ok(());
    }
    unsafe {
        let mut message = MSG::default();
        loop {
            match GetMessageW(&mut message, null_mut(), 0, 0) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Ok(()),
                _ if route_message(&message) => {}
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        }
    }
}

fn is_edit_control(window: HWND) -> bool {
    let mut class = [0_u16; 16];
    let length = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) };
    length > 0 && String::from_utf16_lossy(&class[..length as usize]).eq_ignore_ascii_case("Edit")
}

fn is_editable_text(window: HWND) -> bool {
    is_edit_control(window) && unsafe { GetWindowLongW(window, GWL_STYLE) } & ES_READONLY == 0
}

pub fn route_message(message: &MSG) -> bool {
    let dialog = DIALOG.with(|slot| {
        slot.borrow().as_ref().map(|dialog| {
            (
                dialog.window,
                dialog.page,
                dialog.hub.can_open_with_enter(message.hwnd),
                dialog.craft.list_action(message.hwnd),
            )
        })
    });
    let Some((window, section, open_tool, rolling_action)) = dialog else {
        return false;
    };
    if message.message == WM_KEYDOWN
        && message.wParam == usize::from(b'A')
        && unsafe {
            GetForegroundWindow() == window
                && IsChild(window, message.hwnd) != 0
                && GetKeyState(i32::from(VK_CONTROL)) < 0
                && GetKeyState(i32::from(VK_MENU)) >= 0
                && GetKeyState(i32::from(VK_SHIFT)) >= 0
        }
        && is_edit_control(message.hwnd)
    {
        unsafe { SendMessageW(message.hwnd, EM_SETSEL, 0, -1) };
        return true;
    }
    if section == Section::Tools
        && open_tool
        && message.message == WM_KEYDOWN
        && message.wParam == usize::from(VK_RETURN)
        && unsafe { GetForegroundWindow() == window }
    {
        if message.lParam & (1 << 30) == 0 {
            unsafe { SendMessageW(window, WM_COMMAND, usize::from(OPEN_TOOL), 0) };
        }
        return true;
    }
    if section == Section::Craft
        && let Some(action) = rolling_action
        && message.message == WM_KEYDOWN
        && matches!(message.wParam, 0x0D | 0x20)
        && unsafe { GetForegroundWindow() == window }
    {
        if message.lParam & (1 << 30) == 0 {
            unsafe { SendMessageW(window, WM_COMMAND, usize::from(action), 0) };
        }
        return true;
    }
    if section == Section::Inspect
        && message.message == WM_KEYDOWN
        && unsafe {
            GetForegroundWindow() == window
                && (message.hwnd == window || IsChild(window, message.hwnd) != 0)
        }
    {
        let down = |key| unsafe { GetKeyState(i32::from(key)) < 0 };
        let key = message.wParam;
        let ctrl = down(VK_CONTROL);
        let shift = down(VK_SHIFT);
        let inspect_explicitly = ctrl && shift && key == usize::from(b'I');
        let paste =
            (ctrl && key == usize::from(b'V')) || (!ctrl && shift && key == usize::from(VK_INSERT));
        if !down(VK_MENU) && (inspect_explicitly || (paste && !is_editable_text(message.hwnd))) {
            if message.lParam & (1 << 30) == 0 {
                unsafe { SendMessageW(window, WM_COMMAND, usize::from(INSPECT_PASTE), 0) };
            }
            return true;
        }
    }
    unsafe { IsDialogMessageW(window, message) != 0 }
}

pub fn show_settings(path: Option<PathBuf>, group: usize, log_path: PathBuf) -> io::Result<()> {
    open(path, false, group, true, Section::Overlay, log_path, None).map(|_| ())
}

pub fn show_town(path: Option<PathBuf>, log_path: PathBuf) -> io::Result<()> {
    open(path, false, 0, true, Section::Town, log_path, None).map(|_| ())
}

pub fn show_ascendancy(
    path: Option<PathBuf>,
    log_path: PathBuf,
    character: Option<&str>,
    observed: &Observations,
) -> io::Result<()> {
    open(
        path,
        false,
        0,
        true,
        Section::Ascendancy,
        log_path,
        character.map(|name| (name, observed)),
    )
    .map(|_| ())
}

pub fn show_build(path: Option<PathBuf>, group: usize, log_path: PathBuf) -> io::Result<()> {
    open(path, false, group, true, Section::Build, log_path, None).map(|_| ())
}

pub fn show_edition(path: Option<PathBuf>, log_path: PathBuf) -> io::Result<()> {
    open(path, false, 0, true, Section::Edition, log_path, None).map(|_| ())
}

pub fn show_tools(path: Option<PathBuf>, log_path: PathBuf) -> io::Result<()> {
    open(path, false, 0, true, Section::Tools, log_path, None).map(|_| ())
}

fn settings_class(path: Option<&std::path::Path>) -> Vec<u16> {
    let Some(path) = path else {
        return wide("CampaignRewardsPreview");
    };
    let canonical = path
        .parent()
        .zip(path.file_name())
        .and_then(|(parent, name)| parent.canonicalize().ok().map(|parent| parent.join(name)));
    let identity = canonical
        .as_deref()
        .unwrap_or(path)
        .to_string_lossy()
        .to_lowercase();
    let mut hash = DefaultHasher::new();
    identity.hash(&mut hash);
    wide(&format!("CampaignRewards.{:016x}", hash.finish()))
}

pub fn is_active_settings_window(path: Option<&std::path::Path>, target: HWND) -> bool {
    !target.is_null() && target == unsafe { FindWindowW(settings_class(path).as_ptr(), null()) }
}

pub fn show_filtered(
    path: Option<PathBuf>,
    group: usize,
    log_path: PathBuf,
    character: &str,
    observed: &Observations,
) -> io::Result<()> {
    open(
        path,
        false,
        group,
        true,
        Section::Rewards,
        log_path,
        Some((character, observed)),
    )
    .map(|_| ())
}

pub fn show_cleanup(
    path: Option<PathBuf>,
    log_path: PathBuf,
    character: &str,
    observed: &Observations,
) -> io::Result<()> {
    open(
        path,
        false,
        0,
        true,
        Section::Cleanup,
        log_path,
        Some((character, observed)),
    )
    .map(|_| ())
}

pub fn preview_unconfirmed(
    observed: &Observations,
    character: &str,
    group: usize,
) -> Option<usize> {
    DIALOG.with(|slot| {
        let slot = slot.try_borrow().ok()?;
        let dialog = slot.as_ref().filter(|dialog| dialog.preview)?;
        Some(dialog.checklist.unconfirmed(observed, character, group))
    })
}

fn open(
    path: Option<PathBuf>,
    standalone: bool,
    group: usize,
    visible: bool,
    page: Section,
    log_path: PathBuf,
    filter: Option<(&str, &Observations)>,
) -> io::Result<Option<HWND>> {
    let preview = path.is_none();
    let settings_class = settings_class(path.as_deref());
    let class = settings_class.as_ptr();
    unsafe {
        let existing = FindWindowW(class, null());
        if visible && !existing.is_null() {
            if let Some((character, observed)) = filter {
                if preview {
                    DIALOG.with(|slot| {
                        if let Some(dialog) = slot.borrow_mut().as_mut() {
                            dialog.checklist.sync_observed(observed.clone(), "");
                        }
                    });
                }
                // The desktop shortcut can own the existing settings window in another process.
                let data = COPYDATASTRUCT {
                    dwData: match page {
                        Section::Cleanup => FILTER_CLEANUP,
                        Section::Ascendancy => FILTER_ASCENDANCY,
                        _ => FILTER_REWARDS + group,
                    },
                    cbData: character.len() as u32,
                    lpData: character.as_ptr().cast_mut().cast(),
                };
                let mut accepted = 0;
                if SendMessageTimeoutW(
                    existing,
                    WM_COPYDATA,
                    0,
                    (&data as *const COPYDATASTRUCT) as LPARAM,
                    SMTO_ABORTIFHUNG | SMTO_BLOCK,
                    400,
                    &mut accepted,
                ) == 0
                    || accepted == 0
                {
                    return Err(io::Error::other(
                        "The rewards window did not accept the character and act.",
                    ));
                }
            } else {
                PostMessageW(existing, REVEAL_PAGE, page as usize, 0);
            }
            ShowWindow(existing, SW_RESTORE);
            SetForegroundWindow(existing);
            return Ok(None);
        }
        let prefs_path = path
            .as_ref()
            .map(|path| profile_sidecar(path, "overlay-settings"));
        let progress_path = path.as_deref().map(|path| paired_file(path, "progress"));
        let checklist = Checklist::open(path)?;
        let module = GetModuleHandleW(null());
        let mut registered = WNDCLASSW::default();
        if GetClassInfoW(module, class, &mut registered) == 0 {
            let class_info = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: null_mut(),
                lpszClassName: class,
                ..Default::default()
            };
            if RegisterClassW(&class_info) == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let title = if preview {
            w!("Campaign Overlay Settings — Preview")
        } else {
            w!("Campaign Overlay Settings")
        };
        let _dpi = PerMonitorDpi::enter();
        let window = CreateWindowExW(
            WS_EX_APPWINDOW | WS_EX_CONTROLPARENT,
            class,
            title,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            866,
            690,
            null_mut(),
            null_mut(),
            module,
            null(),
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        let dark = 1_i32;
        DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const i32).cast(),
            4,
        );
        let bars = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        if InitCommonControlsEx(&bars) == 0 {
            DestroyWindow(window);
            return Err(io::Error::last_os_error());
        }
        let dialog = Dialog::new(
            window,
            checklist,
            standalone,
            (group, page),
            prefs_path,
            log_path,
            progress_path,
        )
        .and_then(|mut dialog| {
            dialog.layout.fit(window, None, None);
            if let Some((character, observed)) = filter {
                if preview {
                    dialog.checklist.sync_observed(observed.clone(), "");
                }
                dialog.show_filtered(group, character, page)?;
            }
            Ok(dialog)
        });
        match dialog {
            Ok(dialog) => DIALOG.with(|slot| slot.replace(Some(dialog))),
            Err(error) => {
                DestroyWindow(window);
                return Err(error);
            }
        };
        if !preview && SetTimer(window, REWARD_TIMER, 750, None) == 0 {
            DestroyWindow(window);
            return Err(io::Error::last_os_error());
        }
        if visible {
            SetWindowPos(
                window,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
            );
            SetForegroundWindow(window);
            UpdateWindow(window);
        }
        Ok(Some(window))
    }
}

impl Dialog {
    fn new(
        window: HWND,
        checklist: Checklist,
        standalone: bool,
        entry: (usize, Section),
        prefs_path: Option<PathBuf>,
        log_path: PathBuf,
        progress_path: Option<PathBuf>,
    ) -> io::Result<Self> {
        let preview = prefs_path.is_none();
        let groups = reward_catalog::groups(progress_path.as_deref().is_some_and(is_full_release));
        let group = entry.0.min(groups.len() - 1);
        let preferences = Preferences::load(prefs_path.as_deref()).unwrap_or_default();
        let town = TownControls::new(
            window,
            progress_path
                .as_deref()
                .map(|path| paired_file(path, "town-searches")),
        )?;
        for (id, title, top) in NAVIGATION {
            control(
                window,
                w!("BUTTON"),
                title,
                (16, top, 158, if top < 320 { 25 } else { 31 }),
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )?;
        }
        control(
            window,
            w!("BUTTON"),
            "Refresh report",
            (676, 115, 141, 30),
            REFRESH_PROGRESS,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let progress_report = control(
            window,
            w!("EDIT"),
            "",
            (222, 156, 595, 431),
            PROGRESS_REPORT,
            WS_TABSTOP
                | WS_BORDER
                | WS_VSCROLL
                | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        )?;
        let edition = EditionControls::new(window)?;
        let craft = CraftControls::new(window)?;
        let review = ReviewControls::new(
            window,
            prefs_path
                .as_ref()
                .map(|path| path.with_file_name(crate::character_review::FILE)),
        )?;
        let tool_tab = |id, title, x| {
            control(
                window,
                w!("BUTTON"),
                title,
                (x, 109, 95, 31),
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
            )
        };
        let tool_tabs = [
            tool_tab(TOOL_INSPECT_TAB, "Inspect item", 222)?,
            tool_tab(TOOL_COMPARE_TAB, "Compare", 322)?,
            tool_tab(TOOL_WAYSTONE_TAB, "Waystones", 422)?,
            tool_tab(TOOL_FILTER_TAB, "Filter trace", 522)?,
            tool_tab(TOOL_SPIRIT_TAB, "Spirit check", 622)?,
            tool_tab(TOOL_TRADE_TAB, "Trade search", 722)?,
        ];
        let inspect = InspectControls::new(
            window,
            prefs_path
                .as_ref()
                .map(|path| path.with_file_name("item-decisions.json")),
        )?;
        let filter = FilterControls::new(window)?;
        let spirit = SpiritControls::new(window)?;
        let trade = TradeControls::new(
            window,
            prefs_path
                .as_ref()
                .map(|path| path.with_file_name(crate::trade_search::FILE)),
        )?;
        let hub = HubControls::new(
            window,
            prefs_path
                .as_ref()
                .map(|path| path.with_file_name(tool_hub::FILE)),
        )?;
        let compare = CompareControls::new(window)?;
        let waystone = WaystoneControls::new(
            window,
            prefs_path
                .as_ref()
                .map(|path| path.with_file_name("waystone-profiles.json")),
        )?;
        let quest = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 213, 496, 255),
            QUEST_PICK,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for item in QUESTS {
            combo_add(quest, item.name);
        }
        unsafe { SendMessageW(quest, CB_SETCURSEL, 0, 0) };
        let reward_choice = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 305, 595, 245),
            REWARD_PICK,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        let reason = control(
            window,
            w!("EDIT"),
            "",
            (222, 396, 595, 30),
            CHOICE_REASON,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        unsafe { SendMessageW(reason, EM_SETLIMITTEXT, REASON_LIMIT, 0) };
        let save_choice = control(
            window,
            w!("BUTTON"),
            "Save reminder",
            (222, 447, 144, 34),
            SAVE_CHOICE,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let quest_open_build = control(
            window,
            w!("BUTTON"),
            "Open Build Guidance",
            (625, 144, 192, 33),
            QUEST_OPEN_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let source = control(
            window,
            w!("EDIT"),
            "",
            (222, 155, 440, 30),
            BUILD_SOURCE,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        let browse = control(
            window,
            w!("BUTTON"),
            "Browse…",
            (674, 155, 143, 30),
            BROWSE_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let open_pob = control(
            window,
            w!("BUTTON"),
            "Use open PoB2 build",
            (222, 193, 182, 28),
            OPEN_POB,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let connect = control(
            window,
            w!("BUTTON"),
            "Connect build",
            (414, 193, 169, 28),
            LINK_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let clear = control(
            window,
            w!("BUTTON"),
            "Disconnect build",
            (593, 193, 149, 28),
            CLEAR_BUILD,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let character = control(
            window,
            w!("EDIT"),
            "",
            (222, 332, 385, 30),
            BUILD_CHARACTER,
            WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        )?;
        let level = control(
            window,
            w!("EDIT"),
            "",
            (640, 332, 177, 30),
            BUILD_LEVEL,
            WS_TABSTOP | WS_BORDER | ES_NUMBER as u32,
        )?;
        let export_control = control(
            window,
            w!("BUTTON"),
            "Add to Build Planner",
            (222, 374, 177, 34),
            EXPORT_PLANNER,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let save_planner_copy = control(
            window,
            w!("BUTTON"),
            "Save copy…",
            (408, 374, 133, 34),
            SAVE_PLANNER_COPY,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let beta_control = control(
            window,
            w!("BUTTON"),
            "Enable screen guidance (beta)",
            (222, 463, 595, 30),
            SCREEN_GUIDANCE_BETA,
            WS_TABSTOP | BS_CHECKBOX as u32,
        )?;
        unsafe {
            SendMessageW(source, EM_SETLIMITTEXT, 8 * 1024 * 1024, 0);
            SendMessageW(character, EM_SETLIMITTEXT, 64, 0);
            SendMessageW(level, EM_SETLIMITTEXT, 3, 0);
            SendMessageW(
                character,
                EM_SETCUEBANNER,
                1,
                w!("Selected checklist character") as LPARAM,
            );
            SendMessageW(level, EM_SETCUEBANNER, 1, w!("Use logged level") as LPARAM);
        }
        let build_path = progress_path
            .as_deref()
            .map(|path| profile_sidecar(path, "build-link"));
        let (linked, build_status) = match Link::load(build_path.as_deref()) {
            Ok(link) => (link, None),
            Err(error) => (
                Link::default(),
                Some(format!("Could not read the existing build link. {error}")),
            ),
        };
        label(
            character,
            if linked.character.is_empty() {
                checklist.active_name().unwrap_or("")
            } else {
                &linked.character
            },
        );
        if let Some(saved) = linked.fallback_level {
            label(level, &saved.to_string());
        }
        let selector = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 132, 421, 246),
            CHARACTER,
            WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWN as u32,
        )?;
        let use_character = control(
            window,
            w!("BUTTON"),
            "Use character",
            (657, 129, 160, 31),
            USE_CHARACTER,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let header = control(window, w!("STATIC"), "", (222, 173, 432, 24), 0, 0)?;
        let open_cleanup = control(
            window,
            w!("BUTTON"),
            "Plan cleanup trip",
            (667, 167, 150, 32),
            cleanup_controls::OPEN,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let cleanup = RefCell::new(CleanupControls::new(window, progress_path.clone(), groups)?);
        let section = control(
            window,
            w!("COMBOBOX"),
            "",
            (364, 203, 453, 200),
            SECTION,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for (title, _) in groups {
            combo_add(section, title);
        }
        unsafe {
            SendMessageW(selector, CB_LIMITTEXT, 80, 0);
            SendMessageW(section, CB_SETCURSEL, group, 0);
        }
        let mut rows = [null_mut(); ROWS];
        let mut reward_labels = [null_mut(); ROWS];
        for (index, row) in rows.iter_mut().enumerate() {
            *row = control(
                window,
                w!("BUTTON"),
                "",
                (222, 235 + index as i32 * 37, 595, 36),
                FIRST_ROW + index as u16,
                WS_TABSTOP | BS_CHECKBOX as u32 | BS_MULTILINE as u32,
            )?;
            // A static caption keeps read-only rewards legible on a dark background.
            reward_labels[index] = control(
                window,
                w!("STATIC"),
                "",
                (222, 236 + index as i32 * 37, 595, 35),
                0,
                windows_sys::Win32::System::SystemServices::SS_NOPREFIX,
            )?;
        }
        let claim_reward = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 553, 223, 170),
            CLAIM_REWARD,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        let claim_benefit = control(
            window,
            w!("COMBOBOX"),
            "",
            (455, 553, 233, 170),
            CLAIM_BENEFIT,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        let record_benefit = control(
            window,
            w!("BUTTON"),
            "Record choice",
            (698, 550, 119, 31),
            RECORD_BENEFIT,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let backdrop = control(
            window,
            w!("COMBOBOX"),
            "",
            (222, 146, 320, 168),
            BACKDROP,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        )?;
        for (_, title) in Backdrop::CHOICES {
            combo_add(backdrop, title);
        }
        let slider = control(
            window,
            w!("msctls_trackbar32"),
            "",
            (219, 224, 465, 33),
            OPACITY,
            WS_TABSTOP | TBS_NOTICKS,
        )?;
        let percentage = control(window, w!("STATIC"), "", (708, 227, 109, 24), 0, 0)?;
        let compact = control(
            window,
            w!("BUTTON"),
            "Compact HUD · show the next objective",
            (222, 304, 390, 27),
            COMPACT_HUD,
            WS_TABSTOP | BS_CHECKBOX as u32,
        )?;
        let pin = control(
            window,
            w!("BUTTON"),
            "Keep the guide visible when PoE 2 loses focus",
            (222, 335, 407, 30),
            PIN,
            WS_TABSTOP | BS_CHECKBOX as u32,
        )?;
        let reset_position = control(
            window,
            w!("BUTTON"),
            "Reset HUD position",
            (640, 335, 177, 30),
            RESET_HUD_POSITION,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        // Created between Reset and Lower so Tab follows the row from left to right.
        let top_left_position = control(
            window,
            w!("BUTTON"),
            "Top-left HUD position",
            (430, 368, 199, 30),
            TOP_LEFT_HUD_POSITION,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let lower_position = control(
            window,
            w!("BUTTON"),
            "Lower HUD position",
            (640, 368, 177, 30),
            LOWER_HUD_POSITION,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let tracking_state = control(window, w!("STATIC"), "", (240, 437, 556, 21), 0, 0)?;
        let tracking_log = control(
            window,
            w!("EDIT"),
            "",
            (323, 462, 478, 23),
            TRACKING_LOG,
            WS_TABSTOP | WS_BORDER | ES_READONLY as u32 | ES_AUTOHSCROLL as u32,
        )?;
        let tracking_zone = control(window, w!("STATIC"), "", (323, 492, 478, 20), 0, 0)?;
        let tracking_character = control(window, w!("STATIC"), "", (323, 516, 478, 20), 0, 0)?;
        let resume_following = control(
            window,
            w!("BUTTON"),
            "Resume following",
            (239, 540, 169, 27),
            TRACKING_RESUME,
            WS_TABSTOP | WS_DISABLED | BS_OWNERDRAW as u32,
        )?;
        let click_through = control(
            window,
            w!("BUTTON"),
            "Lock HUD · padlock only",
            (419, 540, 226, 27),
            TRACKING_LOCK,
            WS_TABSTOP | WS_DISABLED | BS_AUTOCHECKBOX as u32,
        )?;
        let launch_preview = control(
            window,
            w!("BUTTON"),
            "Preview overlay",
            (652, 540, 149, 27),
            PREVIEW_OVERLAY,
            WS_TABSTOP | BS_OWNERDRAW as u32,
        )?;
        let status = control(window, w!("STATIC"), "", (222, 601, 595, 44), 0, 0)?;
        unsafe { SendMessageW(slider, TBM_SETRANGEMAX, 1, 100) };
        let route = RouteControls::new(window, progress_path.clone(), preview)?;
        let ascendancy = AscendancyControls::new(window, progress_path.clone())?;
        let campaign = BrowserControls::new(window)?;
        let guide_updates = UpdateControls::new(window, progress_path.clone())?;
        let profiles = ProfileControls::new(window, progress_path.clone())?;
        let currency = CurrencyControls::new(window, progress_path.clone())?;
        let projects = projects::ProjectControls::new(window, progress_path.clone())?;
        let eligibility = eligibility::EligibilityControls::new(
            window,
            progress_path.as_deref().is_some_and(is_full_release),
        )?;
        let protection = protection::ProtectionControls::new(
            window,
            progress_path
                .as_deref()
                .map(|path| paired_file(path, "filter-protection")),
        )?;
        let pace = PaceControls::new(window)?;
        let timer = TimerControls::new(window, progress_path.clone())?;
        let mut dialog = Self {
            window,
            checklist,
            standalone,
            preview,
            group,
            groups,
            prefs_path,
            progress_path,
            preferences,
            selector,
            page: entry.1,
            reward_fields: [selector, use_character, section],
            reward_choice_fields: [claim_reward, claim_benefit, record_benefit],
            reward_choice_context: RefCell::default(),
            settings_fields: [
                backdrop,
                pin,
                slider,
                percentage,
                compact,
                reset_position,
                lower_position,
                top_left_position,
            ],
            tracking_fields: [
                tracking_state,
                tracking_log,
                tracking_zone,
                tracking_character,
                launch_preview,
                resume_following,
                click_through,
            ],
            reward_history: None,
            build_fields: [
                source,
                browse,
                open_pob,
                character,
                level,
                connect,
                clear,
                export_control,
                beta_control,
                save_planner_copy,
            ],
            progress_report,
            edition,
            craft,
            inspect,
            compare,
            waystone,
            filter,
            spirit,
            hub,
            tool_notice: None,
            tool_context: String::new(),
            tool_tabs,
            trade,
            review,
            town,
            cleanup,
            route,
            ascendancy,
            campaign,
            guide_updates,
            profiles,
            currency,
            projects,
            protection,
            eligibility,
            pace,
            timer,
            details_revealed: false,
            open_cleanup,
            quest_fields: [quest, reward_choice, reason, save_choice],
            quest_open_build,
            quest_group: 0,
            quest_key: None,
            quest_status: None,
            quest_saved: QuestChoice::default(),
            quest_drafts: BTreeMap::new(),
            export_control,
            beta_control,
            log_path,
            linked,
            build_status,
            header,
            status,
            layout: NativeLayout::capture(window, SETTINGS_CANVAS),
            _accessible_names: AccessibleNames::attach(
                window,
                &[
                    (CHARACTER, "Character"),
                    (SECTION, "Campaign section"),
                    (CLAIM_REWARD, "Reward with a choice"),
                    (CLAIM_BENEFIT, "Benefit actually received"),
                    (route_controls::PRESET, "Campaign route preset"),
                    (ascendancy_controls::TRIAL, "Campaign trial"),
                    (ascendancy_controls::REPORT, "Trial status and next step"),
                    (ascendancy_controls::TOTAL, "Ascendancy point total"),
                    (campaign_controls::QUERY, "Search the campaign"),
                    (profile_controls::LIST, "Saved profiles"),
                    (profile_controls::EDITION, "Campaign edition"),
                    (profile_controls::LEAGUE, "Optional league"),
                    (profile_controls::CHARACTER, "Character"),
                    (profile_controls::RUN, "Run name"),
                    (profile_controls::NAME, "Backup name"),
                    (profile_controls::REPORT, "Profile status or backup preview"),
                    (campaign_controls::CORRECTION, "Your correction"),
                    (guide_update_controls::SHA, "Offline pack SHA-256"),
                    (
                        guide_update_controls::ACTIVE,
                        "Active guide version and coverage",
                    ),
                    (guide_update_controls::PREVIEW, "Update preview"),
                    (timer_controls::CHARACTER, "Character or run label"),
                    (timer_controls::COURSE, "Campaign"),
                    (timer_controls::IDLE, "Pause after idle"),
                    (timer_controls::HISTORY, "View run"),
                    (timer_controls::COMPARE, "Comparable run"),
                    (timer_controls::REPORT, "Run status and splits"),
                    (pace_controls::TARGET, "Personal pace target"),
                    (pace_controls::CHARACTER, "Current character name"),
                    (pace_controls::LEVEL, "Manual character level"),
                    (pace_controls::REPORT, "Character and area level comparison"),
                    (campaign_controls::ACT, "Filter results by act"),
                    (
                        campaign_controls::RESULTS,
                        "Campaign search results or zone index",
                    ),
                    (
                        campaign_controls::DETAIL,
                        "Campaign objective, recap or search result details",
                    ),
                    (cleanup_controls::ACT, "Filter by campaign act"),
                    (cleanup_controls::BENEFIT, "Filter by benefit"),
                    (cleanup_controls::TRIP, "Unconfirmed rewards or saved trip"),
                    (
                        cleanup_controls::REPORT,
                        "Cleanup trip directions and claim status",
                    ),
                    (BACKDROP, "Guide background"),
                    (OPACITY, "Dimmed background transparency"),
                    (TRACKING_LOG, "Watched game log"),
                    (town_controls::REPORT, "Town hand-in checklist"),
                    (town_controls::HAND_INS, "Eligible town hand-ins"),
                    (town_controls::SEARCH_SCOPE, "Vendor search act or build"),
                    (town_controls::SAVED_SEARCH, "Saved vendor searches"),
                    (town_controls::SEARCH_NAME, "Vendor search name"),
                    (town_controls::SEARCH_TEXT, "Vendor search text"),
                    (BUILD_SOURCE, "PoB2 build file or export code"),
                    (BUILD_CHARACTER, "Character for Build Planner"),
                    (BUILD_LEVEL, "Character level"),
                    (CAMPAIGN_EDITION, "Game edition"),
                    (LEAGUE_PROFILE, "League profile, optional"),
                    (EDITION_CHARACTER, "Character name"),
                    (EDITION_START, "Starting point"),
                    (EDITION_REVIEW, "Campaign selection preview"),
                    (PROGRESS_REPORT, "Saved progress report"),
                    (QUEST_PICK, "Quest"),
                    (REWARD_PICK, "Reward choice"),
                    (CHOICE_REASON, "Reason for the choice"),
                    (decision::REPORT, "Item decision and evidence"),
                    (decision::MODE, "Trade or Solo Self-Found"),
                    (decision::BASE, "Wanted base for the build or farm"),
                    (decision::LEVEL, "Minimum wanted item level"),
                    (decision::PRICE, "Manual trade price for the copied item"),
                    (hub_controls::FIND_TOOL, "Find an item tool"),
                    (hub_controls::TOOL_LIST, "Item tools"),
                    currency_controls::NAMES[0],
                    currency_controls::NAMES[1],
                    currency_controls::NAMES[2],
                    currency_controls::NAMES[3],
                    currency_controls::NAMES[4],
                    currency_controls::NAMES[5],
                    currency_controls::NAMES[6],
                    currency_controls::NAMES[7],
                    currency_controls::NAMES[8],
                    currency_controls::NAMES[9],
                    (review_controls::NAME, "Character to review"),
                    (
                        review_controls::SOURCE,
                        "Linked Path of Building 2 XML save",
                    ),
                    (review_controls::REPORT, "Character Review report"),
                    (gear_controls::COMPARE_ROLE, "Baseline source"),
                    (gear_controls::COMPARE_SET, "Weapon set"),
                    (gear_controls::COMPARE_SLOT, "Equipment slot"),
                    (gear_controls::COMPARE_SKILL, "Skill to compare"),
                    (gear_controls::COMPARE_PANE, "Equipment swap results"),
                    (gear_controls::FIRST_TOTAL, "Character level before swap"),
                    (gear_controls::FIRST_TOTAL + 1, "Total Strength before swap"),
                    (
                        gear_controls::FIRST_TOTAL + 2,
                        "Total Dexterity before swap",
                    ),
                    (
                        gear_controls::FIRST_TOTAL + 3,
                        "Total Intelligence before swap",
                    ),
                    (gear_controls::FIRST_TOTAL + 4, "Total Spirit before swap"),
                    (gear_controls::FIRST_TOTAL + 5, "Uncapped Fire Resistance"),
                    (gear_controls::FIRST_TOTAL + 6, "Uncapped Cold Resistance"),
                    (
                        gear_controls::FIRST_TOTAL + 7,
                        "Uncapped Lightning Resistance",
                    ),
                    (gear_controls::FIRST_TOTAL + 8, "Uncapped Chaos Resistance"),
                    (waystone_controls::SELECT_PROFILE, "Waystone rules profile"),
                    (waystone_controls::PROFILE_NAME, "New rules profile name"),
                    (waystone_controls::EDIT_RULES, "Modifier thresholds"),
                    (waystone_controls::REVIEW, "Waystone and Tablet results"),
                    (
                        waystone_controls::CHOOSE_SEARCH_RULE,
                        "Rule for stash search",
                    ),
                    (waystone_controls::SEARCH_PREVIEW, "Stash search preview"),
                    (filter_controls::PATH, "Loaded loot filter path"),
                    (protection::LIST, "Wanted bases in this campaign profile"),
                    (protection::BASE, "Exact English base name"),
                    (protection::RARITY, "Wanted rarity"),
                    (protection::LEVEL, "Minimum wanted item level"),
                    (
                        protection::REPORT,
                        "Filter rule changes and sample outcomes",
                    ),
                    (eligibility::TARGET, "Target crafting modifier"),
                    (eligibility::TIER, "Target modifier tier"),
                    (eligibility::REPORT, "Crafting eligibility and evidence"),
                    (filter_controls::FACTS, "Copied item facts"),
                    (filter_controls::REPORT, "Loot filter trace report"),
                    (spirit_controls::WEAPON_SET, "Weapon set to calculate"),
                    (
                        spirit_controls::CHARACTER_NAME,
                        "Character for Spirit Check",
                    ),
                    (spirit_controls::BREAKDOWN, "Spirit calculation breakdown"),
                    (spirit_controls::NOTES, "Advanced Spirit inputs"),
                    (spirit_controls::BASIC[0].0, spirit_controls::BASIC[0].2),
                    (spirit_controls::BASIC[1].0, spirit_controls::BASIC[1].2),
                    (spirit_controls::BASIC[2].0, spirit_controls::BASIC[2].2),
                    (spirit_controls::BASIC[3].0, spirit_controls::BASIC[3].2),
                    (spirit_controls::BASIC[4].0, spirit_controls::BASIC[4].2),
                    (trade_controls::SAVED, "Saved search briefs"),
                    (trade_controls::LEAGUE, "Trade league"),
                    (trade_controls::URL, "Official PoE 2 search URL"),
                    (trade_controls::STATS, "Wanted stats"),
                    (trade_controls::STAT_TEXT, "Selected stat details"),
                    (trade_controls::REPORT, "Comparable item report"),
                    (smart_rolling_controls::FIND_ENTRY, "Find a catalog entry"),
                    (
                        smart_rolling_controls::CATEGORY,
                        "Crafting catalog category",
                    ),
                    (smart_rolling_controls::ITEM_CLASS, "Crafting item class"),
                    (
                        smart_rolling_controls::CATALOG_LIST,
                        "Smart Rolling catalog results",
                    ),
                    (
                        smart_rolling_controls::SELECTED_LIST,
                        "Selected crafting targets",
                    ),
                    (smart_rolling_controls::MINIMUM_ROLL, "Minimum roll"),
                    (CRAFT_NAME, "Crafting target name"),
                    (CRAFT_REGEX, "Advanced regular expression"),
                    (CRAFT_REVIEW, "Builder output and item preview"),
                    (
                        smart_rolling_controls::ADVANCED_RESULT,
                        "Advanced regex preview result",
                    ),
                ],
            ),
            rows,
            reward_labels,
        };
        dialog.read_observed();
        dialog.reload_names(None);
        dialog.sync_route_options();
        if entry.1 == Section::Edition {
            dialog.load_edition();
        }
        if entry.1 == Section::Craft {
            let path = dialog.craft_path();
            dialog.craft.read(path.as_deref());
        }
        dialog.update_tracking(None);
        if matches!(
            dialog.page,
            Section::Overlay | Section::Rewards | Section::Ascendancy
        ) {
            dialog.request_tracking();
        } else if dialog.page == Section::Choices {
            dialog.reload_quest_choices();
        } else if dialog.page == Section::Tools {
            dialog.hub.reload();
            dialog.update_tool_context();
        } else if dialog.page == Section::CraftProject {
            dialog.projects.enter();
        } else if dialog.page == Section::Trade {
            dialog.trade.enter();
        } else if dialog.page == Section::Town {
            dialog
                .town
                .enter(&dialog.linked, dialog.checklist.active_name());
            dialog.request_tracking();
        } else if dialog.page == Section::Review {
            dialog.review.enter();
            dialog.request_tracking();
        }
        if dialog.page == Section::Inspect {
            dialog.enter_item_decision();
        }
        dialog.refresh(None);
        Ok(dialog)
    }

    fn navigate(&mut self, page: Section) {
        if self.page == Section::Craft && page != Section::Craft {
            self.craft.clear_preview();
        }
        self.page = page;
        self.ascendancy.close_details();
        self.details_revealed = false;
        self.sync_route_options();
        self.tool_notice = None;
        if page == Section::Tools {
            self.hub.reload();
        }
        if page == Section::CraftProject {
            self.projects.enter();
        }
        if page == Section::Trade {
            self.trade.enter();
        }
        if page == Section::Town {
            self.town
                .refresh_build(&self.linked, self.checklist.active_name());
            self.request_tracking();
        }
        if page == Section::Review {
            self.review.enter();
            self.request_tracking();
        }
        if let Some(tool) = page.tool() {
            self.hub.select_tool(tool);
        }
        if page.has_tool_context() {
            self.update_tool_context();
        }
        if page == Section::Inspect {
            self.enter_item_decision();
        }
        if matches!(
            page,
            Section::Rewards | Section::Route | Section::Ascendancy
        ) {
            self.update_observed();
            self.request_tracking();
        } else if page == Section::Cleanup {
            self.update_observed();
            self.cleanup.get_mut().open();
            self.request_tracking();
        } else if page == Section::Overlay {
            self.reload_appearance();
            self.request_tracking();
        } else if page == Section::Choices {
            self.reload_quest_choices();
        }
        if page == Section::Timer {
            let character = self.route_character();
            self.timer.enter(character.as_deref());
            self.reload_appearance();
            self.request_tracking();
        }
        if page == Section::Pace {
            self.pace.status.clear();
            self.reload_appearance();
            self.request_tracking();
        }
        if page == Section::Currency {
            self.currency.enter();
        }
        if page == Section::FilterProtection {
            self.protection.enter(self.filter.selected());
        }
        if page == Section::Profiles {
            self.profiles.enter();
        }
        if page == Section::GuideUpdates {
            self.guide_updates.enter();
        }
        if page == Section::Campaign {
            let name = self.route_character();
            let preview = self
                .preview
                .then(crate::route_preferences::preview_source)
                .flatten();
            let path = self
                .progress_path
                .as_deref()
                .or_else(|| preview.as_ref().map(|(path, _)| path.as_path()));
            self.campaign.enter(path, name.as_deref());
            self.request_campaign();
        }
        if page == Section::Progress {
            self.update_progress_report();
        }
        if page == Section::Edition {
            self.load_edition();
        }
        if page == Section::Craft {
            let path = self.craft_path();
            self.craft.read(path.as_deref());
        }
        if page == Section::Compare {
            self.compare.render();
        }
        if matches!(
            page,
            Section::Choices | Section::Progress | Section::Edition
        ) {
            self.request_tracking();
        }
        self.refresh(None);
        unsafe { InvalidateRect(self.window, null(), 0) };
        let first = self.focus_field();
        if unsafe { IsWindowVisible(self.window) } != 0 {
            unsafe { SetFocus(first) };
        }
    }

    fn request_campaign(&mut self) {
        let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
        if self.preview || overlay.is_null() {
            if self.campaign.using_overlay {
                let name = self.route_character();
                self.campaign
                    .load_saved(self.progress_path.as_deref(), name.as_deref());
                self.refresh(None);
            }
        } else {
            unsafe {
                PostMessageW(
                    overlay,
                    crate::log_setup::GUIDE_REQUEST,
                    self.window as usize,
                    0,
                )
            };
        }
    }

    fn request_tracking(&mut self) {
        let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
        if self.page == Section::Timer && crate::windows::timer_overlay().is_none() {
            self.timer.sync(None);
            return;
        }
        if self.preview || overlay.is_null() {
            if self.page == Section::Review {
                self.review.update_tracking(None);
            } else if matches!(
                self.page,
                Section::Rewards | Section::Cleanup | Section::Ascendancy
            ) {
                self.update_reward_tracking(None);
            } else if self.page == Section::Pace {
                self.pace.sync(None);
                self.refresh(None);
            } else if self.page == Section::Town {
                self.town
                    .set_context(None, self.checklist.active_name(), &self.linked);
                self.refresh_status(None);
            } else {
                self.update_tracking(None);
            }
        } else {
            unsafe { PostMessageW(overlay, TRACKING_REQUEST, self.window as usize, 0) };
        }
    }

    fn update_reward_history(&mut self, status: Option<HistoryStatus>) {
        if self.reward_history != status {
            self.reward_history = status;
            self.refresh_status(None);
        }
    }

    fn update_reward_tracking(&mut self, tracking: Option<&TrackingStatus>) {
        let previous = self.checklist.active_name().map(str::to_owned);
        let tracked_changed = self
            .checklist
            .sync_tracked(tracking.and_then(|status| status.character.as_deref()));
        if tracked_changed {
            let entered = window_text(self.selector);
            let edited = entered != previous.as_deref().unwrap_or("");
            self.reload_names(edited.then_some(entered.as_str()));
        }
        self.update_reward_history(tracking.and_then(|status| status.reward_history));
        if self.sync_route_options() || tracked_changed {
            self.refresh(None);
            unsafe { InvalidateRect(self.window, null(), 0) };
        }
    }

    fn route_character(&self) -> Option<String> {
        let configured = self
            .progress_path
            .as_deref()
            .and_then(std::path::Path::parent)
            .and_then(|root| EditionConfig::load(root).ok())
            .and_then(|config| config.active)
            .filter(|selection| !selection.character.is_empty());
        let preview_source = self
            .preview
            .then(crate::route_preferences::preview_source)
            .flatten();
        self.checklist
            .active_name()
            .map(str::to_owned)
            .or_else(|| configured.map(|selection| selection.character))
            .or_else(|| preview_source.map(|(_, actor)| actor))
    }

    fn sync_route_options(&mut self) -> bool {
        let name = self.route_character();
        let name = name.as_deref().unwrap_or_default();
        let route_changed = self.route.sync(name);
        if route_changed {
            self.details_revealed = false;
        }
        let trial_changed = self.page == Section::Ascendancy && self.ascendancy.sync(name);
        route_changed || trial_changed
    }

    fn details_gated(&self) -> bool {
        self.page.has_campaign_details() && self.route.spoiler_light() && !self.details_revealed
    }

    fn update_tracking(&self, tracking: Option<&TrackingStatus>) {
        let message = match (
            tracking.map(|tracking| tracking.state),
            tracking.and_then(|tracking| tracking.reward_history),
        ) {
            (Some(Status::Waiting), Some(HistoryStatus::Checking)) => {
                "Waiting for PoE 2 · checking rewards"
            }
            (Some(Status::Attached), Some(HistoryStatus::Checking)) => {
                "Reading log · checking rewards"
            }
            (Some(Status::Waiting), Some(HistoryStatus::Unavailable)) => {
                "Waiting for PoE 2 · reward history unavailable"
            }
            (Some(Status::Attached), Some(HistoryStatus::Unavailable)) => {
                "Reading log · reward history unavailable"
            }
            (Some(Status::Attached), _) => "Reading the PoE 2 log",
            (Some(Status::Waiting), _) => "Waiting for PoE 2 · log readable",
            (Some(state), _) => state.heading(),
            (None, _) if self.preview => "Preview mode",
            (None, _) => "Campaign Overlay is not running",
        };
        let watched = tracking
            .and_then(|tracking| tracking.log.as_deref())
            .unwrap_or("—");
        let last = tracking
            .and_then(|tracking| tracking.zone.as_deref())
            .unwrap_or("—");
        let active = self
            .checklist
            .active_name()
            .unwrap_or("Choose a character in Permanent Rewards");
        for (control, value) in self.tracking_fields[..4]
            .iter()
            .copied()
            .zip([message, watched, last, active])
        {
            if window_text(control) != value {
                label(control, value);
            }
        }
        let following = tracking.and_then(|status| status.following);
        let locked = tracking.and_then(|status| status.objectives_locked);
        let [resume, click_through] = [self.tracking_fields[5], self.tracking_fields[6]];
        let title = if following == Some(true) {
            "Following zones"
        } else {
            "Resume following"
        };
        if window_text(resume) != title {
            label(resume, title);
            unsafe { InvalidateRect(resume, null(), 0) };
        }
        unsafe {
            EnableWindow(resume, i32::from(following == Some(false)));
            EnableWindow(click_through, i32::from(locked.is_some()));
            SendMessageW(
                click_through,
                BM_SETCHECK,
                usize::from(locked == Some(true)),
                0,
            );
        }
    }

    fn reload_quest_choices(&mut self) {
        let quest = &QUESTS[self.quest_group];
        let [_, options, reason, _] = self.quest_fields;
        unsafe { SendMessageW(options, CB_RESETCONTENT, 0, 0) };
        combo_add(options, "No reminder");
        for option in quest.options {
            combo_add(options, option.title);
        }
        let plan = (|| -> io::Result<_> {
            let Some(profile) = self.progress_path.as_deref() else {
                return Ok(None);
            };
            self.linked = Link::load(Some(&profile_sidecar(profile, "build-link")))?;
            let Some(build) = &self.linked.build else {
                return Ok(None);
            };
            let key = quest_choices::build_key(build)?;
            let plans = QuestPlans::load(profile)?;
            let selection = plans.selection(&key, quest).cloned();
            Ok(Some((key, selection)))
        })();
        let selection = match plan {
            Ok(Some((key, selection))) => {
                self.quest_key = Some(key);
                self.quest_status = None;
                selection
            }
            other => {
                self.quest_key = None;
                self.quest_status = Some(match other {
                    Err(error) => format!("Could not load quest choices. {error}"),
                    _ => "Connect a build in Build Guidance to save quest choices.".into(),
                });
                None
            }
        };
        let index = selection
            .as_ref()
            .and_then(|selection| {
                quest
                    .options
                    .iter()
                    .position(|option| option.id == selection.choice)
            })
            .map_or(0, |index| index + 1);
        self.quest_saved = QuestChoice {
            reward: index,
            reason: selection.map_or_else(String::new, |selection| selection.reason),
        };
        let choice = self
            .quest_draft_key()
            .and_then(|key| self.quest_drafts.get(&key))
            .unwrap_or(&self.quest_saved);
        unsafe { SendMessageW(options, CB_SETCURSEL, choice.reward, 0) };
        label(reason, &choice.reason);
        self.update_quest_controls();
    }

    fn quest_draft_key(&self) -> Option<(String, usize)> {
        self.quest_key.clone().map(|key| (key, self.quest_group))
    }

    fn quest_choice(&self) -> QuestChoice {
        let [_, options, reason, _] = self.quest_fields;
        let reward = usize::try_from(unsafe { SendMessageW(options, CB_GETCURSEL, 0, 0) })
            .unwrap_or_default();
        QuestChoice {
            reward,
            reason: if reward == 0 {
                String::new()
            } else {
                window_text(reason).trim().to_owned()
            },
        }
    }

    fn update_quest_controls(&self) {
        let [_, options, reason, save] = self.quest_fields;
        let choice = self.quest_choice();
        let linked = self.quest_key.is_some();
        unsafe {
            EnableWindow(options, i32::from(linked));
            EnableWindow(reason, i32::from(linked && choice.reward != 0));
            EnableWindow(save, i32::from(linked && choice != self.quest_saved));
        }
    }

    fn edit_quest_choice(&mut self) {
        let Some(key) = self.quest_draft_key() else {
            return;
        };
        self.quest_status = None;
        let choice = self.quest_choice();
        if choice == self.quest_saved {
            self.quest_drafts.remove(&key);
        } else {
            self.quest_drafts.insert(key, choice);
        }
        self.update_quest_controls();
    }

    fn quest_footer(&self) -> String {
        self.quest_status.clone().unwrap_or_else(|| {
            let choice = self.quest_choice();
            if choice != self.quest_saved {
                "Unsaved changes. Choose Save reminder to apply them to this build.".into()
            } else if choice.reward == 0 {
                "No reminder saved for this quest and build.".into()
            } else {
                "Reminder saved for this quest and build.".into()
            }
        })
    }

    fn confirm_quest_close(&self) -> bool {
        self.quest_drafts.is_empty()
            || (unsafe {
                MessageBoxW(
                    self.window,
                    w!("Close Settings and discard unsaved quest reminders?"),
                    w!("Quest Choices"),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                )
            }) == IDYES
    }

    fn save_quest_choice(&mut self) -> io::Result<&'static str> {
        let Some((profile, key)) = self.progress_path.as_deref().zip(self.quest_key.as_deref())
        else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Connect a build first.",
            ));
        };
        let choice = self.quest_choice();
        let quest = &QUESTS[self.quest_group];
        let option = choice
            .reward
            .checked_sub(1)
            .and_then(|index| quest.options.get(index));
        let mut plans = QuestPlans::load(profile)?;
        plans.set(key, quest, option, &choice.reason);
        plans.save(profile)?;
        if let Some(key) = self.quest_draft_key() {
            self.quest_drafts.remove(&key);
        }
        self.reload_quest_choices();
        Ok(if option.is_some() {
            "Reminder saved for this quest and build."
        } else {
            "Reminder cleared for this quest and build."
        })
    }

    fn show_filtered(&mut self, group: usize, character: &str, page: Section) -> io::Result<()> {
        if group >= self.groups.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "This act is outside the selected campaign. Review Campaign Edition.",
            ));
        }
        self.checklist.filter_to(character)?;
        self.group = group;
        unsafe { SendMessageW(self.reward_fields[2], CB_SETCURSEL, group, 0) };
        self.reload_names(None);
        self.navigate(page);
        Ok(())
    }

    fn focus_field(&self) -> HWND {
        if self.details_gated() && self.page != Section::Rewards {
            return self.route.reveal;
        }
        match self.page {
            Section::Rewards => self.selector,
            Section::Overlay => self.settings_fields[0],
            Section::Build => self.build_fields[0],
            Section::Choices => self.quest_fields[0],
            Section::Progress => unsafe { GetDlgItem(self.window, i32::from(REFRESH_PROGRESS)) },
            Section::Edition => self.edition.edition,
            Section::Craft => self.craft.name,
            Section::Inspect => self.inspect.paste,
            Section::Compare => self.compare.first(),
            Section::Waystone => self.waystone.first(),
            Section::Filter => self.filter.first(),
            Section::Spirit => self.spirit.first(),
            Section::Trade => self.trade.first(),
            Section::Review => self.review.first(),
            Section::Tools => self.hub.first(),
            Section::Town => self.town.first(),
            Section::Cleanup => self
                .cleanup
                .borrow()
                .first(self.checklist.active_name().is_some()),
            Section::Route => self.route.preset,
            Section::Ascendancy => self.ascendancy.first(self.selector),
            Section::Campaign => self.campaign.first(),
            Section::Pace => self.pace.first(),
            Section::Timer => self.timer.first(),
            Section::GuideUpdates => self.guide_updates.first(),
            Section::Profiles => self.profiles.first(),
            Section::Currency => self.currency.first(),
            Section::FilterProtection => self.protection.first(),
            Section::CraftEligibility => self.eligibility.first(),
            Section::CraftProject => self.projects.first(),
        }
    }

    fn enter_item_decision(&mut self) {
        let league = self
            .prefs_path
            .as_deref()
            .and_then(std::path::Path::parent)
            .and_then(|root| EditionConfig::load(root).ok())
            .and_then(|config| config.active)
            .map_or_else(String::new, |profile| profile.league);
        let full = self.progress_path.as_deref().is_some_and(is_full_release);
        if let Err(error) = self.inspect.decision.enter(&league, full) {
            self.inspect.status = format!("Could not read saved wanted bases. {error}");
        }
        self.render_item_decision();
    }

    fn render_item_decision(&mut self) {
        self.inspect.decision.render(
            self.inspect.item.current(),
            self.compare.equipped_baseline(),
        );
    }

    fn inspect_command(&mut self, id: u16, notification: u32) -> Option<()> {
        if let Some(result) = self.inspect.decision.command(id, notification) {
            match result {
                Ok(message) if !message.is_empty() => self.inspect.status = message.into(),
                Err(error) => self.inspect.status = error.to_string(),
                _ => {}
            }
            self.render_item_decision();
            self.refresh(None);
            unsafe { InvalidateRect(self.window, null(), 0) };
            return Some(());
        }
        if notification != BN_CLICKED {
            return None;
        }
        match id {
            INSPECT_PASTE => {
                let window = self.window;
                self.inspect
                    .paste(|| ItemClipboard::open(window)?.unicode_text());
            }
            INSPECT_CLEAR => self.inspect.clear(),
            INSPECT_COMPARE => {
                let item = self.inspect.item.current()?;
                if !InspectControls::supports_handoff(&item) {
                    return None;
                }
                if matches!(item.kind, ItemKind::Waystone | ItemKind::Tablet) {
                    self.waystone.add_snapshot(item);
                    self.navigate(Section::Waystone);
                } else {
                    self.compare.use_candidate(item);
                    self.navigate(Section::Compare);
                }
            }
            eligibility::OPEN => {
                self.eligibility.use_item(self.inspect.item.current()?);
                self.navigate(Section::CraftEligibility);
            }
            INSPECT_CRAFT => {
                let item = self.inspect.item.current()?;
                self.navigate(Section::Craft);
                self.craft.preview_inspected(item);
            }
            _ => return None,
        }
        self.render_item_decision();
        self.refresh(None);
        unsafe { InvalidateRect(self.window, null(), 0) };
        Some(())
    }

    fn craft_path(&self) -> Option<PathBuf> {
        self.prefs_path
            .as_ref()
            .map(|path| path.with_file_name("craft-check.json"))
    }

    fn saved_progress_report(&self) -> Result<String, Box<dyn std::error::Error>> {
        let progress = self
            .progress_path
            .as_deref()
            .map(storage::read)
            .transpose()?
            .flatten();
        let edition = if self.progress_path.as_deref().is_some_and(is_full_release) {
            Edition::FullRelease
        } else {
            Edition::EarlyAccess
        };
        Ok(Tracker::new(Guide::bundled(edition)?, progress).progress_review())
    }

    fn update_progress_report(&self) -> bool {
        let result =
            active_progress_review(self.preview).map_or_else(|| self.saved_progress_report(), Ok);
        let refreshed = result.is_ok();
        let report = result.unwrap_or_else(|error| {
            format!(
                "Could not read campaign progress. {error}\r\n\r\nSelect Refresh report to retry."
            )
        });
        if window_text(self.progress_report) != report {
            label(self.progress_report, &report);
        }
        refreshed
    }

    fn load_edition(&mut self) {
        let Some(root) = self.prefs_path.as_deref().and_then(std::path::Path::parent) else {
            label(
                self.edition.review,
                "Campaign Edition is available in the installed overlay.",
            );
            return;
        };
        let config = match EditionConfig::load(root) {
            Ok(config) => config,
            Err(error) => {
                label(
                    self.edition.review,
                    &format!("Could not read campaign selection. {error}"),
                );
                return;
            }
        };
        let current = config.active.as_ref().cloned().unwrap_or_default();
        let mut draft = config
            .pending
            .as_ref()
            .map_or_else(|| current.clone(), |pending| pending.selection.clone());
        if config.pending.is_none() {
            draft.start = Start::Saved;
        }
        self.edition.set_selection(&draft);
        self.edition.show_profiles(
            &current,
            config.pending.as_ref().map(|pending| &pending.selection),
        );
        unsafe { EnableWindow(self.edition.discard, i32::from(config.pending.is_some())) };
        label(
            self.edition.review,
            &config.pending.as_ref().map_or_else(
                || self.edition.draft_help(),
                |pending| format!("{EDITION_RESTART}\r\n\r\n{}", pending.review),
            ),
        );
    }

    fn edition_command(&mut self, id: u16, notification: u32) -> Option<()> {
        if id == EDITION_DISCARD && notification == BN_CLICKED {
            let root = self.prefs_path.as_deref()?.parent()?;
            match EditionConfig::discard(root) {
                Ok(()) => {
                    self.load_edition();
                    unsafe { SetFocus(self.edition.edition) };
                    label(
                        self.edition.review,
                        "Queued change discarded. The current campaign profile stays active.",
                    );
                }
                Err(error) => label(self.edition.review, &error.to_string()),
            }
            return Some(());
        }
        if matches!(
            (id, notification),
            (CAMPAIGN_EDITION | EDITION_START, CBN_SELCHANGE)
                | (LEAGUE_PROFILE | EDITION_CHARACTER, EN_CHANGE)
        ) {
            let mut help = self.edition.draft_help();
            if self.edition.previewed.is_some() {
                help.push_str("\r\n\r\nSelection edited. Preview it again before saving.");
            }
            self.edition.clear_preview();
            label(self.edition.review, &help);
            return Some(());
        }
        if notification != BN_CLICKED || ![EDITION_PREVIEW, EDITION_SAVE].contains(&id) {
            return None;
        }
        let root = self.prefs_path.as_deref()?.parent()?.to_path_buf();
        if id == EDITION_PREVIEW {
            self.edition.clear_preview();
        }
        let result = self.edition.selection().and_then(|selection| {
            if id == EDITION_PREVIEW {
                let review = selection.preview(&root)?;
                self.edition.previewed = Some((selection, review.clone()));
                unsafe {
                    EnableWindow(self.edition.save, 1);
                    InvalidateRect(self.edition.preview, null(), 0);
                }
                Ok(format!(
                    "Preview ready. Select Save for next launch to use this profile.\r\n\r\n{}",
                    review.text
                ))
            } else {
                let Some((_, reviewed)) = self
                    .edition
                    .previewed
                    .take()
                    .filter(|(draft, _)| draft == &selection)
                else {
                    self.edition.clear_preview();
                    return Err(io::Error::other("Review the preview before saving."));
                };
                self.edition.clear_preview();
                unsafe { SetFocus(self.edition.preview) };
                EditionConfig::stage(&root, selection, &reviewed)?;
                self.load_edition();
                Ok(format!(
                    "Selection saved. {EDITION_RESTART}\r\n\r\n{}",
                    reviewed.text
                ))
            }
        });
        label(
            self.edition.review,
            &result.unwrap_or_else(|error| error.to_string()),
        );
        Some(())
    }

    fn build_with_character_details(&self) -> io::Result<Link> {
        let mut next = self.linked.clone();
        next.character = window_text(self.build_fields[3]).trim().to_owned();
        if !next.character.is_empty() {
            Link::validate_character(&next.character).inspect_err(|_| {
                unsafe { SetFocus(self.build_fields[3]) };
            })?;
        }
        let fallback = window_text(self.build_fields[4]);
        next.fallback_level = if fallback.is_empty() {
            None
        } else {
            let level = fallback
                .parse::<u8>()
                .ok()
                .filter(|level| (1..=100).contains(level))
                .ok_or_else(|| {
                    unsafe { SetFocus(self.build_fields[4]) };
                    io::Error::new(io::ErrorKind::InvalidInput, "Enter a level from 1 to 100.")
                })?;
            Some(level)
        };
        Ok(next)
    }

    fn pending_build_source(&self) -> bool {
        (unsafe { GetWindowTextLengthW(self.build_fields[0]) }) != 0
    }

    fn connect_build_title(&self) -> &'static str {
        if self.linked.build.is_some() && !self.pending_build_source() {
            "Save planner defaults"
        } else {
            "Connect build"
        }
    }

    fn refresh_build_controls(&self) {
        let connected = self.linked.build.is_some();
        let pending = self.pending_build_source();
        let connect = self.build_fields[5];
        let title = self.connect_build_title();
        if window_text(connect) != title {
            label(connect, title);
        }
        unsafe {
            EnableWindow(connect, i32::from(connected || pending));
            EnableWindow(self.build_fields[6], i32::from(connected));
            for handle in [self.export_control, self.build_fields[9]] {
                EnableWindow(handle, i32::from(!self.preview && connected && !pending));
            }
            InvalidateRect(connect, null(), 0);
        }
    }

    fn planner_export(&self) -> io::Result<(&Build, String)> {
        if self.pending_build_source() {
            return Err(io::Error::other(
                "Connect the entered build or clear the source before exporting the linked build.",
            ));
        }
        let build =
            self.linked.build.as_ref().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "Connect a build first.")
            })?;
        let details = self.build_with_character_details()?;
        let title = details.planner_title(self.checklist.active_name(), &self.log_path)?;
        Ok((build, title))
    }

    fn export_build(&mut self, copy: bool) {
        if self.preview {
            return;
        }
        let result = (|| {
            let (build, title) = self.planner_export()?;
            let filename = format!("{title}.build");
            let file = if copy {
                let Some(path) = save_planner_file(self.window, &filename)? else {
                    return Ok(None);
                };
                path
            } else {
                crate::windows::documents_directory()?
                    .join("My Games")
                    .join("Path of Exile 2")
                    .join("BuildPlanner")
                    .join(filename)
            };
            build.export_to(&file, &title)?;
            Ok::<_, io::Error>(Some((title, file)))
        })();
        self.build_status = Some(match result {
            Ok(None) => return,
            Ok(Some((_, path))) if copy => format!(
                "Saved {}. To use it in PoE 2, place it in the BuildPlanner folder.",
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy(),
            ),
            Ok(Some((title, path))) => {
                let text = wide(&format!(
                    "Saved {title}.\r\n\r\nOpen Passive Skills in PoE 2. Click the blue Build Planner icon in the upper left, then choose this plan from the dropdown.\r\n\r\nFile: {}",
                    path.display(),
                ));
                unsafe {
                    MessageBoxW(
                        self.window,
                        text.as_ptr(),
                        w!("Build added"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                format!("Added {title} to Build Planner.")
            }
            Err(error) if copy && error.kind() == io::ErrorKind::AlreadyExists => {
                "A file already uses that name. Choose Save copy… and enter a different name."
                    .into()
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                "A plan already uses this timestamp. Try Add to Build Planner again in a second."
                    .into()
            }
            Err(error) if copy => format!("Could not save the build copy. {error}"),
            Err(error) => format!("Could not add to Build Planner. {error}"),
        });
        self.refresh(None);
    }

    fn configure_build(&mut self, id: u16) -> Option<()> {
        let source = self.build_fields[0];
        if id == BROWSE_BUILD {
            if let Some(path) = browse_build(self.window) {
                label(source, &path.to_string_lossy());
            }
            return Some(());
        }
        if matches!(id, EXPORT_PLANNER | SAVE_PLANNER_COPY) {
            self.export_build(id == SAVE_PLANNER_COPY);
            return Some(());
        }
        if id == SCREEN_GUIDANCE_BETA {
            let result = Preferences::update(self.prefs_path.as_deref(), |prefs| {
                prefs.screen_guidance_beta = !prefs.screen_guidance_beta;
            });
            self.build_status = Some(match result {
                Ok(next) => {
                    self.preferences = next;
                    if next.screen_guidance_beta {
                        "Screen guidance beta enabled.".into()
                    } else {
                        "Screen guidance beta disabled.".into()
                    }
                }
                Err(error) => format!("Could not save this setting. {error}"),
            });
            self.refresh(None);
            return Some(());
        }
        if ![LINK_BUILD, CLEAR_BUILD, OPEN_POB].contains(&id) {
            return None;
        }
        let saving_defaults =
            id == LINK_BUILD && self.linked.build.is_some() && !self.pending_build_source();
        let result = (|| {
            let mut next = if id == CLEAR_BUILD {
                self.linked.clone()
            } else {
                self.build_with_character_details()?
            };
            if id == CLEAR_BUILD {
                next.build = None;
            } else {
                let input = window_text(source);
                if id == OPEN_POB {
                    next.build = Some(open_pob::selected_build()?);
                } else if !saving_defaults {
                    next.build = Some(Build::import(&input, build::pob_root().as_deref())?);
                }
            }
            let path = self
                .progress_path
                .as_deref()
                .map(|path| profile_sidecar(path, "build-link"));
            next.save(path.as_deref())?;
            self.linked = next;
            label(source, "");
            Ok::<_, io::Error>(())
        })();
        self.build_status = Some(match result {
            Ok(()) if id == CLEAR_BUILD => "Build disconnected.".into(),
            Ok(()) if saving_defaults => "Planner defaults saved for the linked build.".into(),
            Ok(())
                if self.linked.build.as_ref().is_some_and(|build|
                    build.planner["passives"].as_array().is_none_or(Vec::is_empty)
                ) =>
            {
                "Skill-only build connected. Include allocated passives in PoB2 to export a tree route.".into()
            }
            Ok(()) => "Build connected. Review the planner details before exporting.".into(),
            Err(error) if id == CLEAR_BUILD || saving_defaults => error.to_string(),
            Err(error) if self.linked.build.is_some() => {
                format!("Could not connect the new build. {error} The linked build was kept.")
            }
            Err(error) => error.to_string(),
        });
        self.refresh(None);
        unsafe { InvalidateRect(self.window, null(), 0) };
        Some(())
    }

    fn update_setting(&mut self, id: u16, notification: u32) -> Option<()> {
        let change: fn(&mut Preferences) = match (id, notification) {
            (BACKDROP, CBN_SELCHANGE) => {
                let index =
                    unsafe { SendMessageW(self.settings_fields[0], CB_GETCURSEL, 0, 0) } as usize;
                let backdrop = Backdrop::CHOICES.get(index)?.0;
                self.apply_appearance(|next| next.backdrop = backdrop);
                return Some(());
            }
            (PIN, BN_CLICKED) => |next| next.pin = !next.pin,
            (COMPACT_HUD, BN_CLICKED) => |next| next.compact = !next.compact,
            (RESET_HUD_POSITION | LOWER_HUD_POSITION | TOP_LEFT_HUD_POSITION, BN_CLICKED)
                if self.preview =>
            {
                let (anchor, offset) = hud_placement(id)?;
                let message = if crate::windows::place_preview(anchor, offset.1) {
                    "Preview position updated on its monitor."
                } else {
                    "Open Preview overlay to see the position change."
                };
                label(self.status, message);
                return Some(());
            }
            (RESET_HUD_POSITION | LOWER_HUD_POSITION | TOP_LEFT_HUD_POSITION, BN_CLICKED) => {
                let (anchor, offset) = hud_placement(id)?;
                self.apply_appearance(|next| {
                    next.position_anchor = anchor;
                    next.position_offset = offset;
                });
                return Some(());
            }
            _ => return None,
        };
        self.apply_appearance(change);
        Some(())
    }

    fn apply_appearance(&mut self, change: impl FnOnce(&mut Preferences)) {
        let report = Preferences::update(self.prefs_path.as_deref(), change);
        if let Ok(next) = report.as_ref() {
            self.preferences = *next;
        }
        self.refresh(report.as_ref().err());
        unsafe { InvalidateRect(self.window, null(), 0) };
    }

    fn reload_appearance(&mut self) {
        if let Ok(current) = Preferences::load(self.prefs_path.as_deref())
            && current != self.preferences
        {
            self.preferences = current;
            self.refresh(None);
            unsafe { InvalidateRect(self.window, null(), 0) };
        }
    }

    fn slide(&mut self, source: HWND) -> bool {
        if self.page != Section::Overlay
            || source != self.settings_fields[2]
            || self.preferences.backdrop != Backdrop::Dim
        {
            return false;
        }
        let transparency = unsafe { SendMessageW(source, TBM_GETPOS, 0, 0) }.clamp(0, 100) as u8;
        if transparency != self.preferences.transparency {
            self.apply_appearance(|next| next.transparency = transparency);
        }
        true
    }

    fn paint(&self, dc: HDC) {
        let bounds = self.layout.map(dc);
        fill(dc, bounds, CONTENT);
        fill(dc, box_at(0, 0, 190, bounds.bottom), SIDE);
        fill(dc, box_at(190, 0, 191, bounds.bottom), RULE);
        fill(dc, box_at(23, 21, 51, 23), AMBER);
        draw_text(
            dc,
            box_at(22, 32, 177, 86),
            "Campaign\nOverlay",
            rgb(250, 249, 246),
            20,
            Font::Title,
            DT_WORDBREAK,
        );
        draw_text(
            dc,
            box_at(22, bounds.bottom - 37, 177, bounds.bottom - 13),
            "PATH OF EXILE 2",
            SOFT,
            11,
            Font::Label,
            DT_SINGLELINE,
        );
        for (text, top) in [
            ("CAMPAIGN", 92),
            ("BUILDS", 327),
            ("ITEMS", 425),
            ("APP", 523),
        ] {
            draw_text(
                dc,
                box_at(28, top, 175, top + 17),
                text,
                MUTED,
                11,
                Font::Label,
                DT_SINGLELINE,
            );
        }
        let (title, description) = match self.page {
            Section::Rewards => (
                "Permanent Rewards",
                "Track campaign bonuses separately for each character.",
            ),
            Section::Overlay => (
                "Overlay Settings",
                "Adjust how the guide looks and behaves while you play.",
            ),
            Section::Build => (
                "Build Guidance",
                "Connect a PoB2 build to guide skill gems, supports, and passives.",
            ),
            Section::Progress => (
                "Saved Progress",
                "Review checkmarks and resume entries that no longer match the route.",
            ),
            Section::Edition => (
                "Campaign Edition",
                "Choose Full Release 1.0 for Acts 1–6 or reopen an Early Access profile.",
            ),
            Section::Craft => (
                "Smart Rolling",
                "Build a check for the mods, items, and rolls you want.",
            ),
            Section::Inspect => (
                "Inspect Item",
                "Review a copied item, check a wanted base and decide what to do with it.",
            ),
            Section::Compare => (
                "Compare Gear",
                "Preview an equipment swap with two copied items.",
            ),
            Section::Choices => (
                "Quest Choices",
                "Save the reward you want before you reach its quest.",
            ),
            Section::Waystone => (
                "Waystone Check",
                "Check copied Waystones and Tablets against your profile.",
            ),
            Section::Filter => (
                "Loot Filter Trace",
                "See which rules a local filter applies to a drop.",
            ),
            Section::Spirit => (
                "Spirit Check",
                "Find what keeps a skill from activating in each weapon set.",
            ),
            Section::Trade => (
                "Trade Search",
                "Choose the stats that matter and review manually recorded listings.",
            ),
            Section::Review => (
                "Character Review",
                "Review your saved gear and supports for the area you’re in.",
            ),
            Section::Tools => ("Item Tools", "Search by tool or task, or choose a tab."),
            Section::Town => (
                "Town Errands",
                "Finish ready hand-ins and prepare vendor searches for this character.",
            ),
            Section::Cleanup => (
                "Reward Cleanup",
                "Find an unconfirmed bonus and pin the return trip.",
            ),
            Section::Route => (
                "Route Preferences",
                "Choose which objectives to see and when to reveal story details.",
            ),
            Section::Ascendancy => (
                "Ascendancy Trials",
                "Plan a campaign trial and record points after the altar grants them.",
            ),
            Section::Timer => (
                "Run Timer",
                "Time a campaign and compare splits under matching rules.",
            ),
            Section::Pace => (
                "Campaign Pace",
                "Compare character and area levels, with optional XP and pace guidance.",
            ),
            Section::CraftProject => (
                "Craft Projects",
                "Plan a recipe, log the actual result and decide what to spend next.",
            ),
            Section::CraftEligibility => (
                "Craft Eligibility",
                "Preview a bow craft with the Early Access 0.5.5 rules.",
            ),
            Section::FilterProtection => (
                "Protect Wanted Bases",
                "Keep chosen drops visible in a separate copy of your loot filter.",
            ),
            Section::Currency => (
                "Currency Converter",
                "Convert a stack using your own quote or a completed PoE 2 exchange hour.",
            ),
            Section::Profiles => (
                "Campaign Profiles",
                "Manage named runs and preview backups before restoring.",
            ),
            Section::GuideUpdates => (
                "Guide Updates",
                "Preview reviewed corrections for the active campaign edition.",
            ),
            Section::Campaign => (
                "Campaign Guide",
                "Search for a quest or reward, or browse zones by act.",
            ),
        };
        draw_text(
            dc,
            box_at(
                222,
                28,
                if self.page.tool().is_some() && self.page.has_tool_context() {
                    467
                } else {
                    817
                },
                64,
            ),
            title,
            BODY,
            31,
            Font::Title,
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        draw_text(
            dc,
            box_at(222, 72, 817, 96),
            description,
            MUTED,
            15,
            Font::Body,
            DT_SINGLELINE,
        );
        fill(dc, box_at(222, 101, 817, 102), RULE);
        fill(dc, box_at(222, 592, 817, 593), RULE);
        if self.page == Section::Ascendancy {
            draw_text(
                dc,
                box_at(222, 111, 817, 129),
                "Character",
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
        }
        if self.details_gated() && self.page != Section::Rewards {
            draw_text(
                dc,
                box_at(222, 269, 817, 330),
                "Spoiler light is on. You can reveal the details for this visit.",
                BODY,
                16,
                Font::Body,
                DT_WORDBREAK,
            );
            return;
        }
        if self.page == Section::Rewards {
            draw_text(
                dc,
                box_at(222, 111, 817, 129),
                "Character",
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 206, 345, 228),
                "Campaign section",
                BODY,
                14,
                Font::Label,
                DT_SINGLELINE,
            );
            if self.details_gated() {
                draw_text(
                    dc,
                    box_at(222, 257, 817, 330),
                    "Spoiler light is on. The checklist count stays visible. Reveal details to review individual rewards.",
                    BODY,
                    16,
                    Font::Body,
                    DT_WORDBREAK,
                );
                return;
            }
            for index in 0..=self.groups[self.group].1.len() as i32 {
                let top = 234 + index * 37;
                fill(dc, box_at(222, top, 817, top + 1), RULE);
            }
            if self.choice_rewards().next().is_some() {
                draw_text(
                    dc,
                    box_at(222, 532, 817, 550),
                    "Reward choice received",
                    BODY,
                    14,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
        } else if self.page == Section::Ascendancy {
            if self
                .progress_path
                .as_deref()
                .is_some_and(|path| !is_full_release(path))
            {
                draw_text(
                    dc,
                    box_at(222, 204, 351, 228),
                    "Campaign trial",
                    BODY,
                    14,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
        } else if self.page == Section::Route {
            for (text, rect, color) in [
                ("Route preset", box_at(222, 145, 817, 168), BODY),
                (
                    "Use Reveal next hint or Reveal page on the HUD. Revealed details reset when you move to another page.",
                    box_at(222, 344, 817, 405),
                    MUTED,
                ),
                (
                    "Right-click an optional objective on the unlocked HUD to defer it. Restore brings it back with its saved checks.",
                    box_at(222, 494, 817, 552),
                    MUTED,
                ),
                (
                    "Choose a different character in Permanent Rewards to edit their settings.",
                    box_at(222, 554, 817, 584),
                    MUTED,
                ),
            ] {
                draw_text(dc, rect, text, color, 14, Font::Body, DT_WORDBREAK);
            }
        } else if self.page == Section::Build {
            for (text, x, top) in [
                ("Build file or PoB2 export code", 222, 123),
                ("In-game character name", 222, 308),
                ("Level if absent in log", 640, 308),
            ] {
                draw_text(
                    dc,
                    box_at(x, top, 817, top + 24),
                    text,
                    BODY,
                    15,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
            fill(dc, box_at(222, 234, 817, 292), FIELD);
            let (name, details) = self.linked.build.as_ref().map_or_else(
                || {
                    (
                        "No build connected".into(),
                        "Choose a file, paste a PoB2 code, or use the open PoB2 build.".into(),
                    )
                },
                |build| {
                    (
                        format!("Linked build · {}", build.name),
                        format!(
                            "Skill groups · {}    Planned passives · {}",
                            build.skills.len(),
                            build.planner["passives"].as_array().map_or(0, Vec::len)
                        ),
                    )
                },
            );
            draw_text(
                dc,
                box_at(235, 242, 805, 264),
                &name,
                AMBER,
                16,
                Font::Label,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                dc,
                box_at(235, 266, 805, 289),
                &details,
                MUTED,
                13,
                Font::Body,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                dc,
                box_at(222, 415, 817, 452),
                "Leave the name blank to use the checklist character. The logged level takes priority.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
            fill(dc, box_at(222, 452, 817, 453), RULE);
            draw_text(
                dc,
                box_at(222, 504, 817, 566),
                "Adds the info button and checks the screen when you click it or open the passive tree with P. For offscreen gems, import Items and Skills for this character in PoB2.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
        } else if self.page == Section::Inspect && self.inspect.decision.opened {
            self.inspect.decision.paint(dc);
        } else if self.page == Section::Inspect && self.inspect.item.current().is_none() {
            draw_text(
                dc,
                box_at(222, 239, 817, 268),
                "No item inspected",
                BODY,
                20,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 278, 692, 355),
                "Hover over one item in the English PoE 2 client and press Ctrl+C. Use Paste item here to read its stats and open it in the tools that support it.",
                MUTED,
                15,
                Font::Body,
                DT_WORDBREAK,
            );
        } else if self.page == Section::Inspect {
            for (title, x) in [("Parsed fields", 222), ("Copied text", 523)] {
                draw_text(
                    dc,
                    box_at(x, 229, x + 280, 247),
                    title,
                    BODY,
                    14,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
        } else if self.page == Section::Craft {
            let labels: &[(i32, i32, i32, &str)] = if self.craft.is_advanced() {
                &[
                    (222, 150, 500, "Target name"),
                    (222, 224, 817, "Regular expression"),
                ]
            } else {
                &[
                    (222, 150, 500, "Target name"),
                    (222, 238, 276, "Search"),
                    (222, 264, 516, "Catalog · Space to add or remove"),
                    (524, 264, 817, "Selected"),
                    (620, 415, 727, "Minimum roll"),
                ]
            };
            for &(x, y, right, text) in labels {
                draw_text(
                    dc,
                    box_at(x, y, right, y + 22),
                    text,
                    BODY,
                    14,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
            if self.craft.is_advanced() {
                draw_text(
                    dc,
                    box_at(222, 288, 817, 315),
                    "Searches the full item copy. Use | for alternatives and (?i) to ignore case.",
                    MUTED,
                    13,
                    Font::Body,
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        } else if self.page == Section::Edition {
            for (text, x, top) in [
                ("Game edition", 222, 183),
                ("League profile (optional)", 530, 183),
                ("Character name", 222, 245),
                ("Starting point", 530, 245),
                ("Profile and progress", 222, 358),
            ] {
                draw_text(
                    dc,
                    box_at(x, top, 817, top + 21),
                    text,
                    BODY,
                    14,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
        } else if self.page == Section::Progress {
            draw_text(
                dc,
                box_at(222, 117, 663, 145),
                "Unmatched saved entries",
                BODY,
                15,
                Font::Label,
                DT_SINGLELINE | DT_VCENTER,
            );
        } else if self.page == Section::Choices {
            for (label, top) in [
                ("Linked build", 123),
                ("Quest", 184),
                ("Reward", 278),
                ("Reason (optional)", 372),
            ] {
                draw_text(
                    dc,
                    box_at(222, top, 817, top + 22),
                    label,
                    BODY,
                    15,
                    Font::Label,
                    DT_SINGLELINE,
                );
            }
            draw_text(
                dc,
                box_at(222, 148, 817, 176),
                self.quest_key
                    .as_ref()
                    .and(self.linked.build.as_ref())
                    .map_or("Build connection needed", |build| build.name.as_str()),
                AMBER,
                17,
                Font::Label,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            draw_text(
                dc,
                box_at(222, 245, 817, 272),
                QUESTS[self.quest_group].location,
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 511, 817, 558),
                "The reminder appears when the game log reports the quest area. Leave the reason blank to use the reward’s default explanation.",
                MUTED,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
        } else if self.page == Section::Overlay {
            draw_text(
                dc,
                box_at(222, 120, 817, 143),
                "Guide background",
                BODY,
                16,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 201, 817, 224),
                "Dimmed background transparency",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(222, 266, 623, 292),
                "Affects the background only. Guide text stays readable.",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            let preview_panel = rgb(63, 70, 79);
            fill(dc, box_at(557, 120, 817, 203), preview_panel);
            let opacity = u32::from(self.preferences.background_alpha());
            let tint = |sample: u32, dark: u32| (sample * (255 - opacity) + dark * opacity) / 255;
            fill(
                dc,
                box_at(565, 129, 809, 195),
                rgb(tint(63, 20), tint(70, 23), tint(79, 28)),
            );
            draw_text(
                dc,
                box_at(577, 135, 799, 152),
                "HUD preview",
                AMBER,
                12,
                Font::Label,
                DT_SINGLELINE,
            );
            draw_text(
                dc,
                box_at(577, 154, 799, 193),
                if self.preferences.compact {
                    "Next  ·  Take the exit to Clearfell"
                } else {
                    "Clearfell Encampment\r\nTake the exit to Clearfell"
                },
                BODY,
                14,
                Font::Body,
                DT_WORDBREAK,
            );
            draw_text(
                dc,
                box_at(222, 373, 422, 393),
                "Covering game UI? Move it:",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
            fill(dc, box_at(222, 402, 817, 588), RULE);
            fill(dc, box_at(223, 403, 816, 587), CONTENT);
            draw_text(
                dc,
                box_at(239, 411, 799, 434),
                "Tracking status",
                BODY,
                16,
                Font::Label,
                DT_SINGLELINE,
            );
            for (label, top) in [("Log", 465), ("Last zone", 491), ("Checklist", 515)] {
                draw_text(
                    dc,
                    box_at(240, top, 321, top + 20),
                    label,
                    MUTED,
                    14,
                    Font::Body,
                    DT_SINGLELINE,
                );
            }
            draw_text(
                dc,
                box_at(240, 570, 630, 587),
                "[  Previous page       ]  Next page",
                MUTED,
                14,
                Font::Body,
                DT_SINGLELINE,
            );
        }
        if self.page == Section::Town {
            self.town.paint(dc);
        }
        if self.page == Section::Campaign {
            self.campaign.paint(dc);
        }
        if self.page == Section::Pace {
            self.pace.paint(dc);
        }
        if self.page == Section::Timer {
            self.timer.paint(dc);
        }
        if self.page == Section::GuideUpdates {
            self.guide_updates.paint(dc);
        }
        if self.page == Section::Profiles {
            self.profiles.paint(dc);
        }
        if self.page == Section::Currency {
            self.currency.paint(dc);
        }
        if self.page == Section::FilterProtection {
            self.protection.paint(dc);
        }
        if self.page == Section::CraftProject {
            self.projects.paint(dc);
        }
        if self.page == Section::CraftEligibility {
            self.eligibility.paint(dc);
        }
    }

    fn draw_button(&self, item: &DRAWITEMSTRUCT) -> bool {
        let cleanup_action = cleanup_controls::button(item.CtlID as u16);
        let timer_action = timer_controls::BUTTONS.contains(&(item.CtlID as u16));
        let profile_action = profile_controls::BUTTONS.contains(&(item.CtlID as u16));
        let profile_title = profile_action.then(|| window_text(item.hwndItem));
        let cleanup_title = (cleanup_action || timer_action).then(|| window_text(item.hwndItem));
        let (title, selected) = match item.CtlID as u16 {
            REWARDS_NAV => (
                "Permanent Rewards",
                matches!(self.page, Section::Rewards | Section::Cleanup),
            ),
            TOWN_NAV => ("Town Errands", self.page == Section::Town),
            ROUTE_NAV => ("Route Preferences", self.page == Section::Route),
            ASCENDANCY_NAV => ("Ascendancy Trials", self.page == Section::Ascendancy),
            CAMPAIGN_NAV => (
                "Campaign Guide",
                matches!(self.page, Section::Campaign | Section::GuideUpdates),
            ),
            id if timer_controls::BUTTONS.contains(&id) => {
                (cleanup_title.as_deref().unwrap_or_default(), false)
            }
            pace_controls::OPEN => ("Campaign Pace", false),
            pace_controls::BACK => ("Overlay & Tracking", false),
            pace_controls::APPLY => ("Use manual level", false),
            pace_controls::CLEAR => ("Clear manual level", false),
            campaign_controls::CURRENT => (
                "Current objective",
                self.campaign.selected_view(campaign_controls::CURRENT),
            ),
            campaign_controls::RECAP => (
                "Session recap",
                self.campaign.selected_view(campaign_controls::RECAP),
            ),
            campaign_controls::CLEAR_SEARCH => ("Clear", false),
            campaign_controls::OPEN_EDITION => ("Campaign Edition", false),
            campaign_controls::REVEAL => (self.campaign.reveal_title(), false),
            campaign_controls::REPORT => (self.campaign.report_title(), false),
            campaign_controls::COPY_REPORT => ("Copy report", false),
            id if guide_update_controls::BUTTONS
                .iter()
                .any(|&(key, _)| key == id) =>
            {
                (
                    guide_update_controls::BUTTONS
                        .iter()
                        .find(|&&(key, _)| key == id)
                        .map_or("", |&(_, label)| label),
                    false,
                )
            }
            id if projects::button_title(id).is_some() => (
                projects::button_title(id).unwrap_or_default(),
                self.projects.tab_selected(id),
            ),
            id if eligibility::button_title(id).is_some() => {
                (eligibility::button_title(id).unwrap_or_default(), false)
            }
            id if protection::button_title(id).is_some() => {
                (protection::button_title(id).unwrap_or_default(), false)
            }
            id if currency_controls::button_title(id).is_some() => (
                currency_controls::button_title(id).unwrap_or_default(),
                false,
            ),
            id if ascendancy_controls::BUTTONS.contains(&id) => (self.ascendancy.title(id), false),
            route_controls::RESTORE => ("Restore deferred objectives", false),
            route_controls::REVEAL => ("Reveal details", false),
            town_controls::CONFIRM => ("Mark hand-in done", false),
            town_controls::SAVE_SEARCH => ("Save search", false),
            town_controls::COPY_SEARCH => ("Copy saved text", false),
            town_controls::DEFER_SEARCH => (self.town.defer_title(), false),
            town_controls::BACK_TO_HUD => (self.town.back_title(), false),
            SETTINGS_NAV => (
                "Overlay & Tracking",
                matches!(self.page, Section::Overlay | Section::Pace | Section::Timer),
            ),
            BUILD_NAV => ("Build Guidance", self.page == Section::Build),
            PROGRESS_NAV => ("Saved Progress", self.page == Section::Progress),
            REFRESH_PROGRESS => ("Refresh report", false),
            EDITION_NAV => (
                "Campaign Edition",
                matches!(self.page, Section::Edition | Section::Profiles),
            ),
            id if profile_controls::BUTTONS.contains(&id) => {
                (profile_title.as_deref().unwrap_or_default(), false)
            }
            CRAFT_NAV => ("Smart Rolling", self.page == Section::Craft),
            CRAFT_PREVIEW => ("Preview sample", false),
            CRAFT_SAVE => ("Save target", false),
            INSPECT_NAV => ("Item Tools", self.page.item_tool()),
            TOOL_INSPECT_TAB => ("Inspect item", self.page == Section::Inspect),
            TOOL_COMPARE_TAB => ("Compare", self.page == Section::Compare),
            TOOL_WAYSTONE_TAB => ("Waystones", self.page == Section::Waystone),
            TOOL_FILTER_TAB => ("Filter trace", self.page == Section::Filter),
            TOOL_SPIRIT_TAB => ("Spirit check", self.page == Section::Spirit),
            TOOL_TRADE_TAB => ("Trade search", self.page == Section::Trade),
            INSPECT_PASTE => ("Paste item", false),
            INSPECT_CLEAR => ("Clear", false),
            INSPECT_COMPARE => (self.inspect.handoff_title(), false),
            INSPECT_CRAFT => ("Use in Smart Rolling", false),
            decision::DECISION => ("Item decision", self.inspect.decision.opened),
            decision::DETAILS => ("Copied details", !self.inspect.decision.opened),
            decision::SAVE => ("Save wanted base", false),
            EDITION_PREVIEW => ("Preview selection", false),
            EDITION_SAVE => ("Save for next launch", false),
            EDITION_DISCARD => ("Discard queued change", false),
            QUEST_NAV => ("Quest Choices", self.page == Section::Choices),
            REVIEW_NAV => ("Character Review", self.page == Section::Review),
            USE_CHARACTER => ("Use character", false),
            RECORD_BENEFIT => ("Record choice", false),
            BROWSE_BUILD => ("Browse…", false),
            LINK_BUILD => (self.connect_build_title(), false),
            OPEN_POB => ("Use open PoB2 build", false),
            EXPORT_PLANNER => ("Add to Build Planner", false),
            SAVE_PLANNER_COPY => ("Save copy…", false),
            CLEAR_BUILD => ("Disconnect build", false),
            SAVE_CHOICE => ("Save reminder", false),
            QUEST_OPEN_BUILD => ("Open Build Guidance", false),
            PREVIEW_OVERLAY => ("Preview overlay", false),
            TRACKING_RESUME => (
                if window_text(self.tracking_fields[5]) == "Following zones" {
                    "Following zones"
                } else {
                    "Resume following"
                },
                false,
            ),
            RESET_HUD_POSITION => ("Reset HUD position", false),
            LOWER_HUD_POSITION => ("Lower HUD position", false),
            TOP_LEFT_HUD_POSITION => ("Top-left HUD position", false),
            id => match self
                .review
                .button(id)
                .or_else(|| self.trade.button(id))
                .or_else(|| self.craft.button_title(id))
                .or_else(|| cleanup_title.as_deref().map(|title| (title, false)))
                .or_else(|| {
                    gear_controls::button_title(id)
                        .or_else(|| waystone_controls::button_title(id))
                        .or_else(|| filter_controls::button_title(id))
                        .or_else(|| self.spirit.button_title(id))
                        .or_else(|| self.hub.button_title(id))
                        .map(|title| (title, false))
                }) {
                Some(button) => button,
                None => return false,
            },
        };
        let action = [
            USE_CHARACTER,
            RECORD_BENEFIT,
            BROWSE_BUILD,
            LINK_BUILD,
            CLEAR_BUILD,
            OPEN_POB,
            EXPORT_PLANNER,
            SAVE_PLANNER_COPY,
            EDITION_PREVIEW,
            EDITION_SAVE,
            EDITION_DISCARD,
            route_controls::RESTORE,
            route_controls::REVEAL,
            campaign_controls::CURRENT,
            campaign_controls::RECAP,
            campaign_controls::CLEAR_SEARCH,
            campaign_controls::OPEN_EDITION,
            campaign_controls::REVEAL,
            campaign_controls::REPORT,
            campaign_controls::COPY_REPORT,
            pace_controls::OPEN,
            pace_controls::BACK,
            pace_controls::APPLY,
            pace_controls::CLEAR,
            CRAFT_PREVIEW,
            CRAFT_SAVE,
            INSPECT_PASTE,
            INSPECT_CLEAR,
            INSPECT_CRAFT,
            INSPECT_COMPARE,
            TOOL_INSPECT_TAB,
            TOOL_COMPARE_TAB,
            TOOL_WAYSTONE_TAB,
            TOOL_FILTER_TAB,
            TOOL_SPIRIT_TAB,
            TOOL_TRADE_TAB,
            SAVE_CHOICE,
            QUEST_OPEN_BUILD,
            PREVIEW_OVERLAY,
            TRACKING_RESUME,
            RESET_HUD_POSITION,
            LOWER_HUD_POSITION,
            TOP_LEFT_HUD_POSITION,
        ]
        .contains(&(item.CtlID as u16))
            || currency_controls::button_title(item.CtlID as u16).is_some()
            || decision::button_title(item.CtlID as u16).is_some()
            || gear_controls::button_title(item.CtlID as u16).is_some()
            || waystone_controls::button_title(item.CtlID as u16).is_some()
            || filter_controls::button_title(item.CtlID as u16).is_some()
            || protection::button_title(item.CtlID as u16).is_some()
            || eligibility::button_title(item.CtlID as u16).is_some()
            || projects::button_title(item.CtlID as u16).is_some()
            || self.spirit.button_title(item.CtlID as u16).is_some()
            || self.hub.button_title(item.CtlID as u16).is_some()
            || self.trade.button(item.CtlID as u16).is_some()
            || self.review.button(item.CtlID as u16).is_some()
            || self.craft.button_title(item.CtlID as u16).is_some()
            || ascendancy_controls::BUTTONS.contains(&(item.CtlID as u16));
        let action = action
            || profile_action
            || cleanup_action
            || timer_action
            || guide_update_controls::BUTTONS
                .iter()
                .any(|&(id, _)| id == item.CtlID as u16);
        let pressed = item.itemState & ODS_SELECTED != 0;
        let focused = item.itemState & ODS_FOCUS != 0;
        let disabled = item.itemState & ODS_DISABLED != 0;
        let primary = matches!(
            item.CtlID as u16,
            USE_CHARACTER
                | LINK_BUILD
                | CRAFT_SAVE
                | INSPECT_PASTE
                | SAVE_CHOICE
                | PREVIEW_OVERLAY
                | cleanup_controls::PIN
                | ascendancy_controls::ADVANCE
                | OPEN_TOOL
                | timer_controls::CLOCK
                | guide_update_controls::APPLY
        ) || item.CtlID as u16
            == if self.edition.previewed.is_some() {
                EDITION_SAVE
            } else {
                EDITION_PREVIEW
            };
        let background = if selected || pressed || focused {
            SELECTED
        } else if primary && !disabled {
            rgb(45, 50, 60)
        } else {
            SIDE
        };
        fill(item.hDC, item.rcItem, background);
        if selected {
            fill(
                item.hDC,
                box_at(
                    item.rcItem.left,
                    item.rcItem.top,
                    item.rcItem.left + self.layout.px(3),
                    item.rcItem.bottom,
                ),
                AMBER,
            );
        }
        let mut bounds = item.rcItem;
        if !action {
            bounds.left += self.layout.px(12);
        }
        let align = if action { DT_CENTER } else { DT_LEFT };
        let color = if disabled {
            MUTED
        } else if selected {
            AMBER
        } else {
            rgb(247, 248, 250)
        };
        draw_text(
            item.hDC,
            bounds,
            title,
            color,
            self.layout.px(13).max(1),
            Font::Label,
            DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | align,
        );
        if focused && !disabled {
            let inset = self.layout.px(3).max(1);
            let mut focus = item.rcItem;
            unsafe {
                focus.left += inset;
                focus.top += inset;
                focus.right -= inset;
                focus.bottom -= inset;
                DrawFocusRect(item.hDC, &focus);
            }
        }
        true
    }

    fn read_observed(&mut self) -> bool {
        let Some(path) = self.progress_path.as_deref() else {
            return false;
        };
        let Ok(progress) = storage::read::<Progress>(path) else {
            return self.checklist.sync_manual(None);
        };
        let linked = Link::load(Some(&profile_sidecar(path, "build-link")))
            .unwrap_or_else(|_| self.linked.clone());
        let character = linked
            .build
            .as_ref()
            .filter(|_| {
                has_named_run(path) || path.file_name().is_some_and(|name| name == "progress.json")
            })
            .map_or("", |_| linked.character.as_str());
        let manual_changed = self.checklist.sync_manual(progress.as_ref());
        self.checklist.sync_observed(
            progress.map_or_else(Default::default, |progress| progress.observed_rewards),
            character,
        ) || manual_changed
    }

    fn update_observed(&mut self) {
        let previous_active = self.checklist.active_name().map(str::to_owned);
        if self.read_observed() {
            let entered = window_text(self.selector);
            let preserve = entered != previous_active.as_deref().unwrap_or("");
            self.reload_names(preserve.then_some(entered.as_str()));
            self.sync_route_options();
            self.refresh(None);
        }
    }

    fn reload_names(&self, entered: Option<&str>) {
        unsafe { SendMessageW(self.selector, CB_RESETCONTENT, 0, 0) };
        for name in self.checklist.names() {
            combo_add(self.selector, name);
        }
        label(
            self.selector,
            entered
                .or_else(|| self.checklist.active_name())
                .unwrap_or(""),
        );
    }

    fn command(&mut self, id: u16, notification: u32, source: HWND) -> Option<()> {
        if self.page == Section::Town
            && !self.details_gated()
            && self.town.command(id, notification)
        {
            if id == town_controls::CONFIRM {
                self.request_tracking();
            }
            self.refresh_status(None);
            return Some(());
        }
        if notification == BN_CLICKED {
            let page = match id {
                REWARDS_NAV => Some(Section::Rewards),
                cleanup_controls::OPEN => Some(Section::Cleanup),
                cleanup_controls::BACK => Some(Section::Rewards),
                SETTINGS_NAV => Some(Section::Overlay),
                BUILD_NAV => Some(Section::Build),
                PROGRESS_NAV => Some(Section::Progress),
                EDITION_NAV | profile_controls::BACK | campaign_controls::OPEN_EDITION => {
                    Some(Section::Edition)
                }
                profile_controls::OPEN => Some(Section::Profiles),
                CRAFT_NAV => Some(Section::Craft),
                INSPECT_NAV => Some(Section::Tools),
                QUEST_NAV => Some(Section::Choices),
                REVIEW_NAV => Some(Section::Review),
                TOWN_NAV => Some(Section::Town),
                ROUTE_NAV => Some(Section::Route),
                ASCENDANCY_NAV => Some(Section::Ascendancy),
                CAMPAIGN_NAV | guide_update_controls::BACK => Some(Section::Campaign),
                guide_update_controls::OPEN => Some(Section::GuideUpdates),
                protection::OPEN => Some(Section::FilterProtection),
                protection::BACK => Some(Section::Filter),
                timer_controls::OPEN => Some(Section::Timer),
                timer_controls::BACK => Some(Section::Overlay),
                pace_controls::OPEN => Some(Section::Pace),
                pace_controls::BACK => Some(Section::Overlay),
                _ => None,
            };
            if let Some(page) = page {
                self.navigate(page);
                return Some(());
            }
            if id == route_controls::REVEAL && self.details_gated() {
                self.details_revealed = true;
                self.refresh(None);
                unsafe {
                    InvalidateRect(self.window, null(), 0);
                    SetFocus(self.focus_field());
                }
                return Some(());
            }
            if self.page.item_tool() {
                let tab = match id {
                    TOOL_INSPECT_TAB => Some(Section::Inspect),
                    TOOL_COMPARE_TAB => Some(Section::Compare),
                    TOOL_WAYSTONE_TAB => Some(Section::Waystone),
                    TOOL_FILTER_TAB => Some(Section::Filter),
                    TOOL_SPIRIT_TAB => Some(Section::Spirit),
                    TOOL_TRADE_TAB => Some(Section::Trade),
                    _ => None,
                };
                if let Some(tab) = tab {
                    self.navigate(tab);
                    return Some(());
                }
                match id {
                    PIN_RESULT if self.page.tool().is_some() => {
                        let pin = self.pin_for_page()?;
                        self.send_pin(Some(&pin));
                        return Some(());
                    }
                    CLEAR_PIN => {
                        self.send_pin(None);
                        return Some(());
                    }
                    INSPECT_RESULT => {
                        let item = self.tool_source()?;
                        self.inspect.item.use_snapshot(item);
                        self.inspect.status =
                            "Opened the source already loaded in Item Tools.".into();
                        self.inspect.render();
                        self.navigate(Section::Inspect);
                        return Some(());
                    }
                    _ => {}
                }
            }
            if self.page == Section::Build {
                return self.configure_build(id);
            }
            if self.page == Section::Overlay && id == PREVIEW_OVERLAY {
                if let Err(error) = crate::windows::open_preview() {
                    label(self.status, &format!("Could not open the preview. {error}"));
                }
                return Some(());
            }
            if self.page == Section::Overlay && matches!(id, TRACKING_RESUME | TRACKING_LOCK) {
                let action = if id == TRACKING_RESUME {
                    RESUME_FOLLOWING
                } else if unsafe { SendMessageW(source, BM_GETCHECK, 0, 0) } != 0 {
                    LOCK_OBJECTIVES
                } else {
                    UNLOCK_OBJECTIVES
                };
                let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
                if overlay.is_null()
                    || unsafe {
                        PostMessageW(overlay, TRACKING_CONTROL, self.window as usize, action)
                    } == 0
                {
                    self.update_tracking(None);
                }
                return Some(());
            }
            if self.page == Section::Choices && id == SAVE_CHOICE {
                self.quest_status = Some(match self.save_quest_choice() {
                    Ok(message) => message.into(),
                    Err(error) => format!("Could not save the reminder. {error}"),
                });
                self.refresh(None);
                return Some(());
            }
            if self.page == Section::Choices && id == QUEST_OPEN_BUILD {
                self.navigate(Section::Build);
                return Some(());
            }
        }
        if self.page == Section::Route {
            self.route.command(id, notification)?;
            self.refresh(None);
            return Some(());
        }
        if self.details_gated()
            && !(self.page == Section::Rewards && [USE_CHARACTER, SECTION].contains(&id)
                || self.page == Section::Ascendancy && id == USE_CHARACTER)
        {
            return None;
        }
        if self.page == Section::Cleanup {
            self.cleanup
                .get_mut()
                .command(&mut self.checklist, id, notification)?;
            self.refresh(None);
            unsafe { InvalidateRect(self.window, null(), 0) };
            return Some(());
        }
        if self.page == Section::Tools {
            if let Some(tool) = self.hub.command(id, notification)? {
                self.navigate(tool.into());
            } else {
                self.tool_notice = None;
                self.refresh(None);
            }
            return Some(());
        }
        if self.page == Section::Build {
            if notification == EN_CHANGE
                && matches!(id, BUILD_SOURCE | BUILD_CHARACTER | BUILD_LEVEL)
            {
                self.build_status = None;
                self.refresh_build_controls();
                self.refresh_status(None);
                return Some(());
            }
            return None;
        }
        if self.page == Section::Choices {
            if matches!(
                (id, notification),
                (REWARD_PICK, CBN_SELCHANGE) | (CHOICE_REASON, EN_CHANGE)
            ) {
                self.edit_quest_choice();
                self.refresh_status(None);
                return Some(());
            }
            if id == QUEST_PICK && notification == CBN_SELCHANGE {
                let index = unsafe { SendMessageW(source, CB_GETCURSEL, 0, 0) } as usize;
                QUESTS.get(index)?;
                self.quest_group = index;
                self.reload_quest_choices();
                self.refresh(None);
                unsafe { InvalidateRect(self.window, null(), 0) };
                return Some(());
            }
            return None;
        }
        if self.page == Section::Overlay {
            return self.update_setting(id, notification);
        }
        if self.page == Section::Progress {
            if id == REFRESH_PROGRESS && notification == BN_CLICKED {
                let status = if self.update_progress_report() {
                    "Report refreshed. Inspect or copy entries from the panel above."
                } else {
                    "Refresh failed. See the details above."
                };
                label(self.status, status);
                return Some(());
            }
            return None;
        }
        if self.page == Section::Edition {
            return self.edition_command(id, notification);
        }
        if self.page == Section::Craft {
            let path = self.craft_path();
            return self
                .craft
                .command(self.window, id, notification, path.as_deref());
        }
        if self.page == Section::Inspect {
            self.tool_notice = None;
            return self.inspect_command(id, notification);
        }
        if self.page == Section::Compare {
            self.compare.command(id, notification)?;
            self.tool_notice = None;
            self.refresh(None);
            return Some(());
        }
        if self.page == Section::Waystone {
            self.waystone.command(id, notification)?;
            self.tool_notice = None;
            self.refresh(None);
            return Some(());
        }
        if self.page == Section::Filter {
            self.filter
                .command(id, notification, self.inspect.item.current())?;
            self.tool_notice = None;
            self.refresh(None);
            return Some(());
        }
        if self.page == Section::Spirit {
            self.spirit.command(id, notification)?;
            self.tool_notice = None;
            self.refresh(None);
            return Some(());
        }
        if self.page == Section::Trade {
            self.trade
                .command(id, notification, self.inspect.item.current())?;
            self.tool_notice = None;
            self.refresh(None);
            unsafe { InvalidateRect(self.window, null(), 0) };
            return Some(());
        }
        if self.page == Section::Review {
            self.review.command(id, notification)?;
            label(self.status, self.review.status());
            unsafe { InvalidateRect(self.window, null(), 0) };
            return Some(());
        }
        if id == USE_CHARACTER && notification == BN_CLICKED {
            let name = window_text(self.selector);
            match self.checklist.switch(&name) {
                Ok(()) => {
                    self.reload_names(None);
                    self.sync_route_options();
                    self.refresh(None);
                    unsafe { InvalidateRect(self.window, null(), 0) };
                }
                Err(error) => self.refresh(Some(&error)),
            }
            return Some(());
        }
        if self.page == Section::Timer {
            if id == timer_controls::SHOW && notification == BN_CLICKED {
                self.apply_appearance(|next| next.timer_hud = !next.timer_hud);
            } else {
                self.timer
                    .command(self.window, id, notification, &self.linked)?;
                self.refresh_status(None);
            }
            return Some(());
        }
        if self.page == Section::Pace {
            match (id, notification) {
                (pace_controls::SHOW, BN_CLICKED) => {
                    self.apply_appearance(|next| next.pace.show = !next.pace.show)
                }
                (pace_controls::XP, BN_CLICKED) => {
                    self.apply_appearance(|next| next.pace.estimate_055 = !next.pace.estimate_055)
                }
                (pace_controls::TARGET, CBN_SELCHANGE) => {
                    let target = self.pace.selected_target()?;
                    self.apply_appearance(|next| next.pace.target = target);
                }
                (pace_controls::APPLY | pace_controls::CLEAR, BN_CLICKED) => {
                    let result = if id == pace_controls::APPLY {
                        self.pace.manual().and_then(|level| {
                            crate::windows::send_manual_level(self.window, Some(&level))
                        })
                    } else {
                        crate::windows::send_manual_level(self.window, None)
                    };
                    self.pace.status = match result {
                        Ok(()) => {
                            self.request_tracking();
                            if id == pace_controls::APPLY {
                                "Manual level applied for this login.".into()
                            } else {
                                "Manual level cleared.".into()
                            }
                        }
                        Err(error) => error.to_string(),
                    };
                    self.refresh_status(None);
                }
                _ => return None,
            }
            return Some(());
        }
        if self.page == Section::CraftProject {
            if id == projects::CONVERTER && notification == BN_CLICKED {
                self.navigate(Section::Currency);
            } else {
                self.projects
                    .command(id, notification, self.inspect.item.current())?;
                self.refresh(None);
            }
            return Some(());
        }
        if self.page == Section::CraftEligibility {
            self.eligibility
                .command(id, notification, self.inspect.item.current())?;
            self.refresh(None);
            return Some(());
        }
        if self.page == Section::FilterProtection {
            self.protection.command(id, notification)?;
            self.refresh_status(None);
            return Some(());
        }
        if self.page == Section::Currency {
            self.currency.command(id, notification)?;
            self.refresh_status(None);
            return Some(());
        }
        if self.page == Section::Profiles {
            self.profiles.command(self.window, id, notification)?;
            self.refresh_status(None);
            return Some(());
        }
        if self.page == Section::GuideUpdates {
            self.guide_updates.command(self.window, id, notification)?;
            self.refresh_status(None);
            return Some(());
        }
        if self.page == Section::Campaign {
            self.campaign.command(id, notification)?;
            self.refresh_status(None);
            return Some(());
        }
        if self.page == Section::Ascendancy {
            self.ascendancy.command(id, notification)?;
            self.refresh(None);
            return Some(());
        }
        if id == SECTION && notification == CBN_SELCHANGE {
            let selection = unsafe { SendMessageW(source, CB_GETCURSEL, 0, 0) } as usize;
            if selection < self.groups.len() {
                self.group = selection;
                self.refresh(None);
                unsafe { InvalidateRect(self.window, null(), 0) };
            }
            return Some(());
        }
        if id == CLAIM_REWARD && notification == CBN_SELCHANGE {
            self.load_claim_benefits();
            return Some(());
        }
        if id == RECORD_BENEFIT && notification == BN_CLICKED {
            let reward = self.selected_choice_reward()?;
            let selection =
                unsafe { SendMessageW(self.reward_choice_fields[1], CB_GETCURSEL, 0, 0) } as usize;
            let benefit = match selection {
                0 => None,
                1 => Some(ChoiceOverride::Unknown),
                index => Some(ChoiceOverride::Selected(
                    reward.choices.get(index - 2)?.id.to_owned(),
                )),
            };
            let result = self.checklist.record_choice(reward.id, benefit);
            self.refresh(result.as_ref().err());
            if result.is_ok() {
                label(self.status, "Reward choice updated for this character.");
            }
            return Some(());
        }
        let index = id.checked_sub(FIRST_ROW)? as usize;
        let reward = self.groups[self.group].1.get(index)?;
        if notification != BN_CLICKED || source != self.rows[index] {
            return None;
        }
        let result = self.checklist.toggle(reward.id);
        self.refresh(result.as_ref().err());
        Some(())
    }

    fn update_tool_context(&mut self) {
        let character = active_character(self.preview);
        self.refresh_tool_context(character.as_deref());
        if character.is_none() && !self.preview {
            self.request_tracking();
        }
    }

    fn refresh_tool_context(&mut self, character: Option<&str>) {
        let character = character
            .map(|name| format!("Log character: {name}"))
            .or_else(|| {
                self.checklist
                    .active_name()
                    .map(|name| format!("Checklist: {name}"))
            })
            .unwrap_or_else(|| "Character not selected".into());
        let league = self
            .prefs_path
            .as_deref()
            .and_then(std::path::Path::parent)
            .and_then(|root| EditionConfig::load(root).ok())
            .and_then(|config| config.active)
            .map(|profile| profile.league)
            .filter(|league| !league.is_empty());
        self.tool_context = format!(
            "{character}   ·   League profile: {}",
            league.as_deref().unwrap_or("Default")
        );
    }

    fn tool_source(&self) -> Option<Arc<ItemSnapshot>> {
        match self.page {
            Section::Compare => self.compare.comparison.candidate.current(),
            Section::Waystone => self.waystone.source_item(),
            Section::Filter => self.filter.source.clone(),
            Section::Trade => self.trade.source(),
            Section::CraftEligibility => self.eligibility.source(),
            _ => None,
        }
    }

    fn pin_for_page(&self) -> Option<Pin> {
        let tool = self.page.tool()?;
        let summary = match tool {
            Tool::Inspect => {
                let item = self.inspect.item.current()?;
                format!("{} · {}", item.name.value, item.class.value)
            }
            Tool::Compare => self.compare.pin_summary()?,
            Tool::Waystone => self.waystone.pin_summary()?,
            Tool::Filter => self.filter.pin_summary()?.into(),
            Tool::Spirit => self.spirit.pin_summary()?,
            Tool::Trade => self.trade.pin_summary()?,
            Tool::Currency | Tool::Eligibility | Tool::CraftProject => return None,
        };
        Pin::new(tool, &summary)
    }

    fn send_pin(&mut self, pin: Option<&Pin>) {
        self.tool_notice = Some(match send_tool_pin(self.preview, self.window, pin) {
            Ok(()) if pin.is_some() => "Result pinned to the campaign HUD.".into(),
            Ok(()) => "HUD pin cleared.".into(),
            Err(error) => error.to_string(),
        });
        self.refresh(None);
    }

    fn choice_rewards(&self) -> impl Iterator<Item = &'static Reward> {
        self.groups[self.group]
            .1
            .iter()
            .filter(|reward| !reward.choices.is_empty())
    }

    fn selected_choice_reward(&self) -> Option<&'static Reward> {
        let selected = unsafe { SendMessageW(self.reward_choice_fields[0], CB_GETCURSEL, 0, 0) };
        self.choice_rewards().nth(usize::try_from(selected).ok()?)
    }

    fn load_claim_benefits(&self) {
        let options = self.reward_choice_fields[1];
        unsafe { SendMessageW(options, CB_RESETCONTENT, 0, 0) };
        let Some(reward) = self.selected_choice_reward() else {
            return;
        };
        combo_add(options, "Use log evidence");
        combo_add(options, "Choice unknown");
        for benefit in reward.choices {
            combo_add(options, benefit.title);
        }
        let selected = match self.checklist.choice(reward.id) {
            Some(ChoiceOverride::Unknown) => 1,
            Some(ChoiceOverride::Selected(id)) => reward
                .choices
                .iter()
                .position(|choice| choice.id == id)
                .map_or(0, |index| index + 2),
            None => 0,
        };
        unsafe { SendMessageW(options, CB_SETCURSEL, selected, 0) };
    }

    fn refresh_reward_choices(&self) {
        let active = self.checklist.active_name();
        let visible = self.page == Section::Rewards
            && !self.details_gated()
            && self.choice_rewards().next().is_some();
        for handle in self.reward_choice_fields {
            set_visible(handle, visible);
            unsafe { EnableWindow(handle, i32::from(active.is_some())) };
        }
        let context = (self.group, active.map(str::to_owned));
        if !visible || self.reward_choice_context.borrow().as_ref() == Some(&context) {
            return;
        }
        self.reward_choice_context.replace(Some(context));
        let rewards = self.reward_choice_fields[0];
        unsafe { SendMessageW(rewards, CB_RESETCONTENT, 0, 0) };
        for reward in self.choice_rewards() {
            combo_add(rewards, reward.source);
        }
        unsafe { SendMessageW(rewards, CB_SETCURSEL, 0, 0) };
        self.load_claim_benefits();
    }

    fn refresh(&self, error: Option<&io::Error>) {
        let rewards_visible = self.page == Section::Rewards;
        let gated = self.details_gated();
        self.route.show(self.page == Section::Route, gated);
        for handle in [self.reward_fields[0], self.reward_fields[1]] {
            set_visible(handle, rewards_visible || self.page == Section::Ascendancy);
        }
        for handle in [self.reward_fields[2], self.header] {
            set_visible(handle, rewards_visible);
        }
        self.ascendancy
            .show(self.page == Section::Ascendancy && !gated);
        self.campaign.show(self.page == Section::Campaign);
        self.guide_updates.show(
            self.page == Section::GuideUpdates,
            self.page == Section::Campaign,
        );
        self.profiles.show(
            self.page == Section::Profiles,
            self.page == Section::Edition,
        );
        self.timer.show(
            self.page == Section::Timer,
            self.page == Section::Overlay,
            self.preferences.timer_hud,
        );
        self.pace.show(
            self.page == Section::Pace,
            self.page == Section::Overlay,
            self.preferences.pace,
        );
        set_visible(self.open_cleanup, rewards_visible);
        {
            let mut cleanup = self.cleanup.borrow_mut();
            let open = self.page == Section::Cleanup && !gated;
            cleanup.show(open);
            if open {
                cleanup.render(&self.checklist, self.groups);
            }
        }
        for handle in self.settings_fields.into_iter().chain(self.tracking_fields) {
            set_visible(handle, self.page == Section::Overlay);
        }
        for handle in self.build_fields {
            set_visible(handle, self.page == Section::Build);
        }
        set_visible(
            self.progress_report,
            self.page == Section::Progress && !gated,
        );
        set_visible(
            unsafe { GetDlgItem(self.window, i32::from(REFRESH_PROGRESS)) },
            self.page == Section::Progress && !gated,
        );
        for handle in self.edition.handles() {
            set_visible(handle, self.page == Section::Edition && !gated);
        }
        self.craft.show(self.page == Section::Craft);
        self.inspect.show(self.page == Section::Inspect);
        for handle in self.tool_tabs {
            set_visible(handle, self.page.has_tool_context());
        }
        self.compare.show(self.page == Section::Compare);
        self.waystone.show(self.page == Section::Waystone);
        self.filter.show(
            self.page == Section::Filter,
            self.inspect.item.current().is_some(),
        );
        self.spirit.show(self.page == Section::Spirit);
        self.review.show(self.page == Section::Review);
        self.town.show(self.page == Section::Town && !gated);
        self.trade.show(
            self.page == Section::Trade,
            self.inspect.item.current().is_some(),
        );
        self.currency.show(self.page == Section::Currency);
        self.projects.show(
            self.page == Section::CraftProject,
            self.inspect.item.current().is_some(),
        );
        self.eligibility.show(
            self.page == Section::CraftEligibility,
            self.page == Section::Inspect,
            self.inspect.item.current().is_some(),
        );
        self.protection.show(
            self.page == Section::FilterProtection,
            self.page == Section::Filter,
        );
        self.hub.show(
            self.page == Section::Tools,
            self.page.tool().is_some()
                && !matches!(self.page, Section::Currency | Section::CraftProject),
            self.pin_for_page().is_some(),
            self.tool_source().is_some(),
        );
        for handle in self.quest_fields {
            set_visible(handle, self.page == Section::Choices && !gated);
        }
        set_visible(
            self.quest_open_build,
            self.page == Section::Choices && self.quest_key.is_none() && !gated,
        );
        if self.page == Section::Build {
            self.refresh_build_controls();
        }
        unsafe {
            SendMessageW(
                self.beta_control,
                BM_SETCHECK,
                usize::from(self.preferences.screen_guidance_beta),
                0,
            );
        }
        let index = Backdrop::CHOICES
            .iter()
            .position(|(choice, _)| *choice == self.preferences.backdrop)
            .unwrap_or(0);
        unsafe {
            SendMessageW(self.settings_fields[0], CB_SETCURSEL, index, 0);
            SendMessageW(
                self.settings_fields[1],
                BM_SETCHECK,
                self.preferences.pin as usize,
                0,
            );
            SendMessageW(
                self.settings_fields[4],
                BM_SETCHECK,
                usize::from(self.preferences.compact),
                0,
            );
            let slider = self.settings_fields[2];
            if SendMessageW(slider, TBM_GETPOS, 0, 0) != isize::from(self.preferences.transparency)
            {
                SendMessageW(
                    slider,
                    TBM_SETPOS,
                    1,
                    self.preferences.transparency.min(100) as LPARAM,
                );
            }
            EnableWindow(
                slider,
                i32::from(self.preferences.backdrop == Backdrop::Dim),
            );
        }
        label(
            self.settings_fields[3],
            &format!("{}%", self.preferences.transparency.min(100)),
        );
        let rewards = self.groups[self.group].1;
        let claimed = rewards
            .iter()
            .filter(|reward| self.checklist.checked(reward.id))
            .count();
        let active = self.checklist.active_name();
        let header = match active {
            Some(name) => format!(
                "Checklist for {name}    •    {claimed}/{} claimed in this section",
                rewards.len()
            ),
            None => {
                "Enter a name or choose a saved character, then select Use character.".to_owned()
            }
        };
        label(self.header, &header);
        for (index, &row) in self.rows.iter().enumerate() {
            set_visible(self.reward_labels[index], false);
            if !rewards_visible || gated {
                label(row, "");
                set_visible(row, false);
                continue;
            }
            if let Some(reward) = rewards.get(index) {
                let observed = self.checklist.observed(reward.id);
                let confirmation = self.checklist.confirmation(reward.id);
                let mut title = reward.source.to_owned();
                let mut effect = reward.effect;
                if let Some(confirmation) = &confirmation {
                    title.push_str(" • ");
                    title.push_str(confirmation.source.label());
                    if !reward.choices.is_empty() {
                        effect = reward
                            .choices
                            .iter()
                            .find(|choice| Some(choice.id) == confirmation.benefit)
                            .map_or("Choice unknown", |choice| choice.title);
                        if confirmation.manual_choice && observed {
                            title.push_str(" • Choice recorded");
                        }
                    }
                }
                label(row, &format!("{title}\r\n{effect}"));
                unsafe {
                    SendMessageW(row, BM_SETCHECK, usize::from(confirmation.is_some()), 0);
                    let editable = active.is_some() && !observed;
                    EnableWindow(row, i32::from(editable));
                    set_visible(row, editable);
                    if !editable {
                        let caption = self.reward_labels[index];
                        label(caption, &format!("{title}\r\n{effect}"));
                        set_visible(caption, true);
                    }
                }
            } else {
                unsafe { ShowWindow(row, SW_HIDE) };
            }
        }
        self.refresh_reward_choices();
        self.refresh_status(error);
    }

    fn refresh_status(&self, error: Option<&io::Error>) {
        let text = if self.details_gated() {
            "Reveal details when you want to see names and instructions on this screen.".into()
        } else if self.page == Section::Route {
            if self.route.status.is_empty() {
                if self.preview {
                    "Open the installed overlay settings to save route preferences.".into()
                } else {
                    "Changes apply to this character as you make them.".into()
                }
            } else {
                self.route.status.clone()
            }
        } else if self.page == Section::Timer {
            if let Some(error) = error {
                format!("Could not save the timer display setting. {error}")
            } else if self.timer.status.is_empty() {
                "Runs are saved locally. The HUD timer is optional.".into()
            } else {
                self.timer.status.clone()
            }
        } else if self.page == Section::Pace {
            if let Some(error) = error {
                format!("Could not save campaign pace settings. {error}")
            } else {
                self.pace.footer().into()
            }
        } else if self.page == Section::CraftProject {
            self.projects.footer()
        } else if self.page == Section::CraftEligibility {
            if self.eligibility.status.is_empty() {
                "Preview the copied item before spending currency in PoE 2.".into()
            } else {
                self.eligibility.status.clone()
            }
        } else if self.page == Section::FilterProtection {
            if self.protection.status.is_empty() {
                "The original filter stays intact. Choose a new filename when you export.".into()
            } else {
                self.protection.status.clone()
            }
        } else if self.page == Section::Currency {
            if self.currency.status.is_empty() {
                "Manual quotes work offline. Exchange requests start only when you load an hour."
                    .into()
            } else {
                self.currency.status.clone()
            }
        } else if self.page == Section::Profiles {
            self.profiles.status.clone()
        } else if self.page == Section::GuideUpdates {
            if self.guide_updates.status.is_empty() {
                "The app checks for guide updates when you select Check GitHub.".into()
            } else {
                self.guide_updates.status.clone()
            }
        } else if self.page == Section::Campaign {
            self.campaign.status().to_owned()
        } else if self.page == Section::Ascendancy {
            error.map_or_else(
                || self.ascendancy.status().to_owned(),
                |error| error.to_string(),
            )
        } else if let Some(notice) = &self.tool_notice {
            notice.clone()
        } else if self.page == Section::Cleanup {
            let cleanup = self.cleanup.borrow();
            if cleanup.status.is_empty() {
                "Unconfirmed rewards may have been claimed before the available log began.".into()
            } else {
                cleanup.status.clone()
            }
        } else if self.page == Section::Tools {
            if self.hub.status.is_empty() {
                "Pin one result from a tool. Clear it here or from any tool.".into()
            } else {
                self.hub.status.clone()
            }
        } else if self.page == Section::Inspect {
            self.inspect.status.clone()
        } else if self.page == Section::Compare {
            self.compare.status.clone()
        } else if self.page == Section::Waystone {
            self.waystone.status.clone()
        } else if self.page == Section::Filter {
            self.filter.status.clone()
        } else if self.page == Section::Spirit {
            self.spirit.status.clone()
        } else if self.page == Section::Trade {
            self.trade.status.clone()
        } else if self.page == Section::Town {
            if self.town.status.is_empty() {
                "Choose a saved character in Permanent Rewards to prepare searches between visits."
                    .into()
            } else {
                self.town.status.clone()
            }
        } else if self.page == Section::Review {
            self.review.status().into()
        } else if self.page == Section::Build {
            self.build_status.clone().unwrap_or_else(|| {
                if self.pending_build_source() {
                    if self.linked.build.is_some() {
                        "Connect the new build, or clear the source to export the linked build.".into()
                    } else {
                        "Choose Connect build to use this source.".into()
                    }
                } else if self.linked.build.is_some() && self.preview {
                    "Planner export is available from the installed overlay’s Settings.".into()
                } else if self.linked.build.is_some() {
                    "Add to Build Planner or save a copy. Save planner defaults to reuse these character details.".into()
                } else {
                    "Connect a build to enable planner export. Screen guidance is optional.".into()
                }
            })
        } else if self.page == Section::Choices {
            self.quest_footer()
        } else if let Some(error) = error {
            if self.page == Section::Overlay {
                format!("Appearance settings could not be saved. {error}")
            } else if error.kind() == io::ErrorKind::InvalidInput {
                error.to_string()
            } else {
                format!("Save failed. Last saved checklist retained. {error}")
            }
        } else if self.page == Section::Overlay {
            if self.preview {
                "Changes apply to this preview only."
            } else {
                "Appearance saves as you change it. Reset position returns the HUD to the top center."
            }
            .to_owned()
        } else if self.page == Section::Progress {
            "This report is read-only. Use Campaign Edition to preview a different profile."
                .to_owned()
        } else if self.page == Section::Edition {
            "Preview first, then save and restart the overlay. Early Access saves stay available."
                .to_owned()
        } else if self.page == Section::Craft {
            "Save target to apply hotkey changes. Ctrl+Shift+L checks. Ctrl+Shift+K rolls once when ready."
                .to_owned()
        } else if self.preview {
            "Preview only • Checks are discarded when you close this window.".to_owned()
        } else if self.group >= 4 && self.groups.len() == reward_catalog::groups(true).len() {
            "Check each reward after using it. Visiting a zone leaves its rewards unchecked."
                .to_owned()
        } else {
            match self.reward_history {
                Some(HistoryStatus::Checking) => "Checking older log entries. More rewards may be confirmed shortly.",
                Some(HistoryStatus::Unavailable) => "Could not check reward history. Verify the game log in Overlay Settings or check rewards by hand.",
                _ => "Recognized rewards are checked from the game log. You can check the rest by hand.",
            }
            .to_owned()
        };
        if self.page.has_tool_context() {
            label(self.status, &format!("{text}\r\n{}", self.tool_context));
        } else {
            label(self.status, &text);
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> LRESULT {
    match message {
        WM_CLOSE => {
            let confirmed = DIALOG.with(|slot| {
                slot.try_borrow().ok().is_none_or(|dialog| {
                    dialog.as_ref().is_none_or(|dialog| {
                        dialog.trade.confirm_close()
                            && dialog.projects.confirm_close()
                            && dialog.confirm_quest_close()
                    })
                })
            });
            if !confirmed {
                return 0;
            }
        }
        WM_DESTROY => {
            let dialog = DIALOG.with(|slot| slot.borrow_mut().take());
            if dialog.is_some_and(|dialog| dialog.standalone) {
                unsafe { PostQuitMessage(0) };
            }
            return 0;
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = unsafe { BeginPaint(window, &mut paint) };
            DIALOG.with(|slot| {
                if let Ok(slot) = slot.try_borrow()
                    && let Some(dialog) = slot.as_ref()
                {
                    dialog.paint(dc);
                }
            });
            unsafe { EndPaint(window, &paint) };
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_DPICHANGED | WM_EXITSIZEMOVE | WM_DISPLAYCHANGE => {
            let _dpi = PerMonitorDpi::enter();
            let suggested =
                (message == WM_DPICHANGED && lp != 0).then(|| unsafe { *(lp as *const RECT) });
            let dpi = (message == WM_DPICHANGED).then_some((wp & 0xffff) as u32);
            DIALOG.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(dialog) = slot.as_mut()
                {
                    dialog.layout.fit(window, suggested, dpi);
                }
            });
            unsafe { InvalidateRect(window, null(), 0) };
            return 0;
        }
        WM_TIMER if wp == REWARD_TIMER => {
            DIALOG.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(dialog) = slot.as_mut()
                {
                    dialog.timer.pulse(window, dialog.page == Section::Timer);
                    match dialog.page {
                        Section::Rewards
                        | Section::Cleanup
                        | Section::Route
                        | Section::Ascendancy => {
                            dialog.update_observed();
                            dialog.request_tracking();
                        }
                        Section::Overlay => {
                            dialog.reload_appearance();
                            dialog.update_observed();
                            dialog.request_tracking();
                        }
                        Section::Town => dialog.request_tracking(),
                        Section::Campaign => dialog.request_campaign(),
                        Section::FilterProtection => {
                            if dialog.protection.pulse() {
                                dialog.refresh_status(None);
                            }
                        }
                        Section::Currency => {
                            if dialog.currency.pulse() {
                                dialog.refresh_status(None);
                            }
                        }
                        Section::GuideUpdates => {
                            if dialog.guide_updates.pulse() {
                                dialog.refresh_status(None);
                            }
                        }
                        Section::Pace | Section::Timer => {
                            dialog.reload_appearance();
                            dialog.request_tracking();
                            dialog.refresh_status(None);
                        }
                        Section::Review => {
                            dialog.request_tracking();
                            dialog.review.tick();
                            if window_text(dialog.status) != dialog.review.status() {
                                label(dialog.status, dialog.review.status());
                            }
                        }
                        _ => {}
                    }
                    if dialog.sync_route_options() {
                        dialog.refresh(None);
                        unsafe { InvalidateRect(window, null(), 0) };
                    }
                }
            });
            return 0;
        }
        WM_DRAWITEM if lp != 0 => {
            let painted = DIALOG.with(|slot| {
                slot.try_borrow().ok().is_some_and(|slot| {
                    slot.as_ref().is_some_and(|dialog| {
                        dialog.draw_button(unsafe { &*(lp as *const DRAWITEMSTRUCT) })
                    })
                })
            });
            if painted {
                return 1;
            }
        }
        WM_ACTIVATE => {
            let order = if wp as u16 == WA_INACTIVE as u16 {
                HWND_NOTOPMOST
            } else {
                HWND_TOPMOST
            };
            unsafe {
                SetWindowPos(
                    window,
                    order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                )
            };
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_CTLCOLORBTN => {
            let field = message == WM_CTLCOLOREDIT
                || message == WM_CTLCOLORLISTBOX
                || unsafe {
                    [
                        i32::from(PROGRESS_REPORT),
                        i32::from(EDITION_REVIEW),
                        i32::from(CRAFT_REVIEW),
                        i32::from(INSPECT_FIELDS),
                        i32::from(INSPECT_SOURCE),
                        i32::from(decision::REPORT),
                        i32::from(TOOL_DETAILS),
                        i32::from(gear_controls::COMPARE_PANE),
                        i32::from(waystone_controls::REVIEW),
                        i32::from(waystone_controls::SEARCH_PREVIEW),
                        i32::from(filter_controls::PATH),
                        i32::from(filter_controls::REPORT),
                        i32::from(protection::REPORT),
                        i32::from(eligibility::REPORT),
                        i32::from(projects::REPORT),
                        i32::from(projects::RECIPE),
                        i32::from(projects::LEAGUE),
                        i32::from(projects::UNIT),
                        i32::from(spirit_controls::BREAKDOWN),
                        i32::from(trade_controls::STAT_TEXT),
                        i32::from(trade_controls::REPORT),
                        i32::from(review_controls::REPORT),
                        i32::from(review_controls::SOURCE),
                    ]
                    .contains(&GetDlgCtrlID(lp as HWND))
                };
            // Control text updates can repaint inside WM_COMMAND while Dialog is borrowed.
            let dc = wp as HDC;
            let background = if field { FIELD } else { CONTENT };
            unsafe {
                SetTextColor(dc, BODY);
                SetBkColor(dc, background);
                SetDCBrushColor(dc, background);
                return GetStockObject(DC_BRUSH) as LRESULT;
            }
        }
        WM_HSCROLL => {
            let handled = DIALOG.with(|slot| {
                slot.try_borrow_mut().ok().is_some_and(|mut dialog| {
                    dialog
                        .as_mut()
                        .is_some_and(|dialog| dialog.slide(lp as HWND))
                })
            });
            if handled {
                return 0;
            }
        }
        WM_COPYDATA if lp != 0 => {
            let data = unsafe { &*(lp as *const COPYDATASTRUCT) };
            if data.dwData == crate::log_setup::GUIDE_RESPONSE {
                let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
                if overlay.is_null()
                    || wp != overlay as usize
                    || data.lpData.is_null()
                    || !(1..=crate::log_setup::GUIDE_LIMIT).contains(&(data.cbData as usize))
                {
                    return 0;
                }
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                let Ok(snapshot) = serde_json::from_slice(bytes) else {
                    return 0;
                };
                return DIALOG.with(|slot| {
                    if let Ok(mut slot) = slot.try_borrow_mut()
                        && let Some(dialog) = slot.as_mut()
                        && dialog.page == Section::Campaign
                    {
                        dialog.campaign.sync_live(snapshot);
                        dialog.refresh(None);
                        return 1;
                    }
                    0
                });
            }
            if data.dwData == TRACKING_RESPONSE {
                let overlay = unsafe { FindWindowW(w!("CampaignOverlay"), null()) };
                if overlay.is_null()
                    || wp != overlay as usize
                    || !(1..=128 * 1024).contains(&data.cbData)
                    || data.lpData.is_null()
                {
                    return 0;
                }
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                if let Ok(tracking) = serde_json::from_slice::<TrackingStatus>(bytes) {
                    return DIALOG.with(|slot| {
                        let Ok(mut slot) = slot.try_borrow_mut() else {
                            return 0;
                        };
                        let Some(dialog) = slot.as_mut() else {
                            return 0;
                        };
                        if dialog.page == Section::Overlay {
                            dialog.update_tracking(Some(&tracking));
                        } else if dialog.page == Section::Timer {
                            dialog.timer.sync(tracking.timer);
                        } else if dialog.page == Section::Pace {
                            let status_changed = dialog.pace.sync(tracking.pace);
                            dialog.pace.show(true, false, dialog.preferences.pace);
                            if status_changed {
                                dialog.refresh_status(None);
                            }
                        } else if dialog.page == Section::Town {
                            dialog.update_reward_tracking(Some(&tracking));
                            let character = tracking
                                .character
                                .as_deref()
                                .or_else(|| dialog.checklist.active_name());
                            dialog
                                .town
                                .set_context(tracking.town, character, &dialog.linked);
                            dialog.refresh_status(None);
                        } else if dialog.page.has_campaign_details()
                            || dialog.page == Section::Route
                        {
                            dialog.update_reward_tracking(Some(&tracking));
                        } else if dialog.page == Section::Review {
                            dialog.review.update_tracking(Some(tracking));
                            if window_text(dialog.status) != dialog.review.status() {
                                label(dialog.status, dialog.review.status());
                            }
                        } else if dialog.page.has_tool_context() {
                            dialog.refresh_tool_context(tracking.character.as_deref());
                            dialog.refresh_status(None);
                        } else {
                            return 0;
                        }
                        1
                    });
                }
                return 0;
            }
            let page = match data.dwData {
                FILTER_CLEANUP => Section::Cleanup,
                FILTER_ASCENDANCY => Section::Ascendancy,
                _ => Section::Rewards,
            };
            let group = if page != Section::Rewards {
                Some(0)
            } else {
                data.dwData
                    .checked_sub(FILTER_REWARDS)
                    .filter(|&group| group < reward_catalog::groups(true).len())
            };
            if let Some(group) = group
                && (1..=160).contains(&data.cbData)
                && !data.lpData.is_null()
            {
                let bytes = unsafe {
                    std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
                };
                if let Ok(character) = std::str::from_utf8(bytes) {
                    return isize::from(DIALOG.with(|slot| {
                        slot.try_borrow_mut().ok().is_some_and(|mut slot| {
                            slot.as_mut().is_some_and(|dialog| {
                                dialog.show_filtered(group, character, page).is_ok()
                            })
                        })
                    }));
                }
            }
            return 0;
        }
        REVEAL_PAGE => {
            DIALOG.with(|slot| {
                if let Ok(mut slot) = slot.try_borrow_mut()
                    && let Some(dialog) = slot.as_mut()
                {
                    dialog.navigate(match wp {
                        0 => Section::Rewards,
                        2 => Section::Build,
                        3 => Section::Progress,
                        4 => Section::Edition,
                        5 => Section::Craft,
                        6 => Section::Inspect,
                        7 => Section::Compare,
                        8 => Section::Choices,
                        9 => Section::Waystone,
                        10 => Section::Filter,
                        11 => Section::Spirit,
                        12 => Section::Tools,
                        13 => Section::Trade,
                        14 => Section::Review,
                        15 => Section::Town,
                        16 => Section::Cleanup,
                        17 => Section::Route,
                        18 => Section::Ascendancy,
                        19 => Section::Campaign,
                        20 => Section::Pace,
                        21 => Section::Timer,
                        22 => Section::GuideUpdates,
                        23 => Section::Profiles,
                        24 => Section::Currency,
                        25 => Section::FilterProtection,
                        27 => Section::CraftEligibility,
                        28 => Section::CraftProject,
                        _ => Section::Overlay,
                    });
                }
            });
            return 0;
        }
        WM_SETFOCUS => {
            let selector = DIALOG.with(|slot| {
                slot.try_borrow()
                    .ok()
                    .and_then(|slot| slot.as_ref().map(Dialog::focus_field))
            });
            if let Some(selector) = selector {
                unsafe { SetFocus(selector) };
                return 0;
            }
        }
        WM_COMMAND => {
            let id = wp as u16;
            let notification = ((wp >> 16) as u16) as u32;
            if id == IDCANCEL as u16 {
                unsafe { SendMessageW(window, WM_CLOSE, 0, 0) };
                return 0;
            }
            let handled = DIALOG.with(|slot| {
                let mut slot = slot.try_borrow_mut().ok()?;
                slot.as_mut()?.command(id, notification, lp as HWND)
            });
            if handled.is_some() {
                return 0;
            }
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, wp, lp) }
}

fn browse_build(owner: HWND) -> Option<PathBuf> {
    browse_file(owner, "PoE 2 builds\0*.xml;*.build\0All files\0*.*\0")
}

fn save_planner_file(owner: HWND, filename: &str) -> io::Result<Option<PathBuf>> {
    save_local_file(
        owner,
        filename,
        w!("PoE 2 Build Planner (*.build)\0*.build\0"),
        w!("build"),
        w!("Save a Build Planner copy"),
    )
}

fn save_local_file(
    owner: HWND,
    filename: &str,
    filter: *const u16,
    extension: *const u16,
    title: *const u16,
) -> io::Result<Option<PathBuf>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let mut selected = [0_u16; 32_768];
    let filename = wide(filename);
    selected[..filename.len()].copy_from_slice(&filename);
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter,
        lpstrFile: selected.as_mut_ptr(),
        nMaxFile: selected.len() as u32,
        lpstrDefExt: extension,
        lpstrTitle: title,
        Flags: OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_NOTESTFILECREATE,
        ..Default::default()
    };
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(io::Error::other(format!(
                "The Save dialog returned error {error:#x}."
            )))
        };
    }
    let end = selected
        .iter()
        .position(|&ch| ch == 0)
        .unwrap_or(selected.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&selected[..end]))))
}

fn browse_file(owner: HWND, spec: &str) -> Option<PathBuf> {
    let filter = wide(spec);
    let mut selected = vec![0u16; 32768];
    let mut options = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: filter.as_ptr(),
        lpstrFile: selected.as_mut_ptr(),
        nMaxFile: selected.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut options) } == 0 {
        return None;
    }
    let end = selected.iter().position(|&ch| ch == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&selected[..end])))
}

fn control(
    parent: HWND,
    class: *const u16,
    value: &str,
    bounds: (i32, i32, i32, i32),
    id: u16,
    style: u32,
) -> io::Result<HWND> {
    let text = wide(value);
    let (x, y, width, height) = bounds;
    unsafe {
        let hwnd = CreateWindowExW(
            0,
            class,
            text.as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            width,
            height,
            parent,
            id as usize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        if id != 0 {
            SetWindowTheme(hwnd, w!(""), w!(""));
        }
        SendMessageW(
            hwnd,
            WM_SETFONT,
            GetStockObject(DEFAULT_GUI_FONT) as WPARAM,
            0,
        );
        Ok(hwnd)
    }
}

fn set_visible(hwnd: HWND, visible: bool) {
    unsafe { ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE }) };
}

fn combo_add(combo: HWND, value: &str) {
    let value = wide(value);
    unsafe { SendMessageW(combo, CB_ADDSTRING, 0, value.as_ptr() as LPARAM) };
}

fn label(hwnd: HWND, value: &str) {
    let value = wide(value);
    unsafe { SetWindowTextW(hwnd, value.as_ptr()) };
}

fn window_text(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        let mut text = vec![0u16; length as usize + 1];
        let length = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32);
        String::from_utf16_lossy(&text[..length as usize])
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::Controls::EM_GETLINECOUNT;

    #[test]
    fn settings_windows_distinguish_same_profile_in_separate_installs() {
        let base = std::env::temp_dir();
        let installed = base.join("example-installed").join("rewards.json");
        let portable = base.join("example-portable").join("rewards.json");
        assert_ne!(
            settings_class(Some(&installed)),
            settings_class(Some(&portable))
        );
        assert_ne!(settings_class(None), settings_class(Some(&installed)));
    }
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn checklist_controls_restore_each_characters_checks_after_reopening() -> io::Result<()> {
        const PATH_ENV: &str = "CAMPAIGN_REWARDS_TEST_PATH";
        const PHASE_ENV: &str = "CAMPAIGN_REWARDS_TEST_PHASE";
        if let (Some(path), Ok(phase)) = (std::env::var_os(PATH_ENV), std::env::var(PHASE_ENV)) {
            return exercise_restarted_window(PathBuf::from(path), &phase);
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rewards-window-{stamp}"));
        fs::create_dir(&dir)?;
        let path = dir.join("rewards.json");
        for phase in [
            "item-decision",
            "item-decision-restart",
            "first",
            "restore",
            "confirm",
            "layout",
            "cleanup",
            "route-preferences",
            "ascendancy",
            "restore-ascendancy",
            "campaign-browser",
            "craft-eligibility",
            "craft-project",
            "craft-project-restart",
            "build-planner",
        ] {
            let result = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", "rewards_window::tests::checklist_controls_restore_each_characters_checks_after_reopening"])
                .env(PATH_ENV, &path)
                .env(PHASE_ENV, phase)
                .output()?;
            assert!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "phase {phase} failed\n{}\n{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
        fs::remove_file(path.with_extension("lock"))?;
        fs::remove_file(path.with_file_name("reward-claims.json"))?;
        fs::remove_file(path.with_file_name("reward-claims.lock"))?;
        fs::remove_file(path.with_file_name("reward-cleanup.json"))?;
        fs::remove_file(path.with_file_name("route-preferences.json"))?;
        fs::remove_file(path.with_file_name("route-preferences.lock"))?;
        fs::remove_file(path.with_file_name("ascendancy.json"))?;
        fs::remove_file(path.with_file_name("ascendancy.lock"))?;
        fs::remove_file(path.with_file_name("overlay-settings.json"))?;
        fs::remove_file(path.with_file_name("overlay-settings.lock"))?;
        fs::remove_file(path.with_file_name("progress.json"))?;
        fs::remove_file(path.with_file_name("campaign-edition.json"))?;
        fs::remove_file(path.with_file_name("campaign-edition.lock"))?;
        fs::remove_file(path.with_file_name("craft-check.json"))?;
        fs::remove_file(path.with_file_name("rewards.full-release._.lock"))?;
        fs::remove_file(path.with_file_name("build-link.json"))?;
        fs::remove_file(path.with_file_name("quest-choices.json"))?;
        fs::remove_file(path.with_file_name("town-searches.json"))?;
        fs::remove_file(path.with_file_name("town-searches.lock"))?;
        fs::remove_file(path.with_file_name("waystone-profiles.json"))?;
        fs::remove_file(path.with_file_name(tool_hub::FILE))?;
        fs::remove_file(path.with_file_name("item-decisions.json"))?;
        fs::remove_file(path.with_file_name("item-decisions.lock"))?;
        for file in [
            "craft-projects.json",
            "craft-projects.lock",
            "currency-quotes.json",
            "currency-quotes.lock",
        ] {
            fs::remove_file(path.with_file_name(file))?;
        }
        let trade_path = path.with_file_name(crate::trade_search::FILE);
        fs::remove_file(trade_path.with_extension("lock"))?;
        fs::remove_file(trade_path)?;
        fs::remove_file(path.with_file_name(crate::character_review::FILE))?;
        fs::remove_file(path)?;
        fs::remove_dir(dir)
    }

    fn exercise_restarted_window(path: PathBuf, phase: &str) -> io::Result<()> {
        // Three fresh test processes drive the real command handlers in hidden windows.
        let open_window = || {
            open(
                Some(path.clone()),
                false,
                0,
                false,
                Section::Rewards,
                PathBuf::new(),
                None,
            )?
            .ok_or_else(|| io::Error::other("Checklist window is already open"))
        };
        struct TestWindow(HWND);
        impl Drop for TestWindow {
            fn drop(&mut self) {
                unsafe { DestroyWindow(self.0) };
            }
        }
        impl TestWindow {
            fn item(&self, id: u16) -> HWND {
                let control = unsafe { GetDlgItem(self.0, i32::from(id)) };
                assert!(!control.is_null(), "missing control {id}");
                control
            }

            fn click(&self, id: u16) {
                let control = self.item(id);
                let command = usize::from(id) | ((BN_CLICKED as usize) << 16);
                unsafe { SendMessageW(self.0, WM_COMMAND, command, control as LPARAM) };
            }

            fn select(&self, id: u16, index: usize) {
                unsafe {
                    let control = self.item(id);
                    assert_eq!(
                        SendMessageW(control, CB_SETCURSEL, index, 0),
                        index as isize
                    );
                    SendMessageW(
                        self.0,
                        WM_COMMAND,
                        usize::from(id) | ((CBN_SELCHANGE as usize) << 16),
                        control as LPARAM,
                    );
                }
            }
            fn choose(&self, name: &str) {
                label(self.item(CHARACTER), name);
                self.click(USE_CHARACTER);
            }

            fn checked(&self, row: u16) -> bool {
                unsafe { SendMessageW(self.item(FIRST_ROW + row), BM_GETCHECK, 0, 0) != 0 }
            }
        }

        use town_controls::{
            BACK_TO_HUD, COPY_SEARCH, DEFER_SEARCH, REPORT, SAVE_SEARCH, SAVED_SEARCH, SEARCH_NAME,
            SEARCH_SCOPE, SEARCH_TEXT,
        };
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        const VENDOR_FIXTURE: &str = r#" "lightning|attack speed" "#;
        let prefs = path.with_file_name("overlay-settings.json");
        let window = TestWindow(open_window()?);
        match phase {
            "build-planner" => {
                let enable = |id| unsafe { IsWindowEnabled(window.item(id)) != 0 };
                let source = window.item(BUILD_SOURCE);
                let link = path.with_file_name("build-link.json");
                let output = path.with_file_name("fixture-export.build");
                let first =
                    r#"{"name":"Fixture First Build","passives":[{"id":"fixture-passive-one"}]}"#;
                let second =
                    r#"{"name":"Fixture Second Build","passives":[{"id":"fixture-passive-two"}]}"#;
                window.click(BUILD_NAV);
                label(source, first);
                label(window.item(BUILD_CHARACTER), "Planner_Example");
                label(window.item(BUILD_LEVEL), "23");
                assert!(enable(LINK_BUILD));
                assert!(!enable(EXPORT_PLANNER));
                window.click(LINK_BUILD);
                assert!(enable(EXPORT_PLANNER) && enable(SAVE_PLANNER_COPY));
                assert_eq!(
                    window_text(window.item(LINK_BUILD)),
                    "Save planner defaults"
                );
                assert!(window_text(source).is_empty());
                label(source, "missing-fixture.build");
                assert!(!enable(EXPORT_PLANNER) && !enable(SAVE_PLANNER_COPY));
                window.click(LINK_BUILD);
                assert!(!enable(EXPORT_PLANNER) && !enable(SAVE_PLANNER_COPY));
                assert_eq!(
                    Link::load(Some(&link))?.build.unwrap().name,
                    "Fixture First Build"
                );
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    assert!(window_text(dialog.status).contains("linked build was kept"));
                    assert!(dialog.planner_export().is_err());
                });
                label(source, "");
                assert!(enable(EXPORT_PLANNER));
                label(source, second);
                assert!(!enable(EXPORT_PLANNER));
                window.click(LINK_BUILD);
                assert_eq!(
                    Link::load(Some(&link))?.build.unwrap().name,
                    "Fixture Second Build"
                );
                assert!(enable(EXPORT_PLANNER));
                label(window.item(BUILD_LEVEL), "0");
                DIALOG.with(|slot| {
                    assert!(slot.borrow().as_ref().unwrap().planner_export().is_err());
                });
                label(window.item(BUILD_LEVEL), "24");
                window.click(LINK_BUILD);
                assert_eq!(Link::load(Some(&link))?.fallback_level, Some(24));
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let (build, title) = slot.as_ref().unwrap().planner_export()?;
                    assert!(title.starts_with("Planner_Example - Lv 24 - "));
                    build.export_to(&output, &title)?;
                    let before = fs::read(&output)?;
                    let error = build.export_to(&output, "Should not replace").unwrap_err();
                    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
                    assert_eq!(fs::read(&output)?, before);
                    let imported = Build::import(&output.to_string_lossy(), None)?;
                    assert_eq!(imported.name, title);
                    assert_eq!(imported.planner["passives"][0]["id"], "fixture-passive-two");
                    Ok::<(), io::Error>(())
                })?;
                fs::remove_file(output)?;

                use crate::campaign_pace::{Level, Report};
                use pace_controls::{
                    APPLY, CHARACTER as PACE_CHARACTER, CLEAR, LEVEL as PACE_LEVEL,
                };
                window.click(SETTINGS_NAV);
                window.click(pace_controls::OPEN);
                let sync = |report| {
                    DIALOG.with(|slot| {
                        let mut slot = slot.borrow_mut();
                        let dialog = slot.as_mut().unwrap();
                        dialog.pace.sync(Some(report));
                        dialog.refresh(None);
                    });
                };
                let fresh = Report {
                    character: Some(Level {
                        character: "Planner_Example".into(),
                        number: 24,
                    }),
                    area: Some(28),
                    ..Report::default()
                };
                sync(fresh.clone());
                label(window.item(PACE_LEVEL), "0");
                assert!(DIALOG.with(|slot| slot.borrow().as_ref().unwrap().pace.manual().is_err()));
                label(window.item(PACE_LEVEL), "26");
                sync(Report {
                    stale: true,
                    ..Report::default()
                });
                assert_eq!(window_text(window.item(PACE_LEVEL)), "26");
                assert!(!enable(APPLY));
                sync(fresh.clone());
                assert_eq!(window_text(window.item(PACE_LEVEL)), "26");
                assert!(enable(APPLY));
                sync(Report {
                    character: Some(Level {
                        character: "Other_Example".into(),
                        number: 21,
                    }),
                    ..fresh.clone()
                });
                assert_eq!(window_text(window.item(PACE_CHARACTER)), "Other_Example");
                assert!(window_text(window.item(PACE_LEVEL)).is_empty());
                sync(Report {
                    character: Some(Level {
                        character: "Other_Example".into(),
                        number: 25,
                    }),
                    manual: true,
                    ..fresh
                });
                assert_eq!(window_text(window.item(PACE_LEVEL)), "25");
                assert!(enable(CLEAR));
            }
            "craft-project" | "craft-project-restart" => {
                use crate::craft_project::tests::{AFTER, BASE, RECIPE, manual};

                let root = path.parent().unwrap();
                if phase == "craft-project" {
                    manual(root, "2", "Native fixture quote")?;
                    window.click(INSPECT_NAV);
                    window.click(TOOL_INSPECT_TAB);
                    DIALOG.with(|slot| {
                        let mut slot = slot.borrow_mut();
                        let dialog = slot.as_mut().unwrap();
                        dialog.inspect.paste(|| Some(BASE.into()));
                        dialog.refresh(None);
                    });
                }
                window.click(INSPECT_NAV);
                label(window.item(hub_controls::FIND_TOOL), "craft projects");
                window.click(OPEN_TOOL);

                let report = || window_text(window.item(projects::REPORT));
                let paste_result = || -> io::Result<()> {
                    DIALOG.with(|slot| {
                        slot.borrow_mut()
                            .as_mut()
                            .unwrap()
                            .projects
                            .paste_item(true, || Some(AFTER.into()))
                    })?;
                    window.click(projects::REVIEW);
                    Ok(())
                };
                if phase == "craft-project" {
                    window.click(projects::USE_INSPECTED);
                    window.select(projects::MODE, 1);
                    for (id, text) in [
                        (projects::TARGET, "Fixture trade bow"),
                        (projects::RECIPE, RECIPE),
                        (projects::OWNED, "1 Chaos Orb"),
                        (projects::LEAGUE, "Fixture League"),
                        (projects::UNIT, "Exalted Orb"),
                        (projects::CAP, "invalid"),
                        (projects::BASE_PAID, "3"),
                        (projects::OFFER, "Fixture listed bow"),
                        (projects::PRICE, "6"),
                    ] {
                        label(window.item(id), &text.replace('\n', "\r\n"));
                    }
                    window.click(projects::SAVE);
                    DIALOG.with(|slot| {
                        let slot = slot.borrow();
                        assert!(window_text(slot.as_ref().unwrap().status).contains("Spend cap"));
                    });
                    label(window.item(projects::CAP), "10");
                    window.click(projects::SAVE);
                    assert!(report().contains("Step 1"));
                    assert!(report().contains("buying what’s still needed: 2 Exalted Orb"));
                    assert_eq!(unsafe { IsWindowEnabled(window.item(projects::RECORD)) }, 0);
                    paste_result()?;
                    assert_eq!(unsafe { IsWindowEnabled(window.item(projects::RECORD)) }, 1);
                    window.select(projects::OUTCOME, 1);
                    label(window.item(projects::PAID), "2");
                    window.click(projects::RECORD);
                    assert!(report().contains("Last recorded · Step 1 · Retry"));
                    assert!(report().contains("Current item · Fixture Storm"));
                    assert_eq!(unsafe { IsWindowEnabled(window.item(projects::RECORD)) }, 0);
                    window.click(projects::RECORD);
                    assert!(!report().contains("#2 ·"));
                } else {
                    assert!(report().contains("Fixture trade bow"));
                    assert!(report().contains("Step 2: Finish"));
                    assert!(report().contains("Remaining budget · 5 Exalted Orb"));
                    assert!(report().contains("Buy alternative · Exceeds remaining budget"));
                    assert!(report().contains("Native fixture quote"));
                    assert!(report().contains("Adds 1 to 4 Cold Damage"));
                    window.click(projects::NEW);
                    DIALOG.with(|slot| {
                        slot.borrow_mut()
                            .as_mut()
                            .unwrap()
                            .projects
                            .paste_item(false, || Some(BASE.into()))
                    })?;
                    label(window.item(projects::TARGET), "Fixture SSF bow");
                    label(
                        window.item(projects::RECIPE),
                        "Roll Cold | 1 Chaos Orb | Done | 1",
                    );
                    window.click(projects::SAVE);
                    assert!(report().contains("SSF · Planning"));
                    assert!(report().contains("Still needed for next attempt · 1 Chaos Orb"));
                    paste_result()?;
                    window.click(projects::RECORD);
                    assert!(report().contains("RECIPE COMPLETE"));
                    assert!(report().contains("Recorded materials consumed · 1 Chaos Orb"));
                    assert!(!report().contains("BUDGET"));
                    window.select(projects::PROJECTS, 1);
                    assert!(report().contains("Fixture trade bow"));
                    assert!(report().contains("Step 2: Finish"));
                }
            }
            "craft-eligibility" => {
                use crate::craft_eligibility::tests::HYBRID_BOW;

                window.click(INSPECT_NAV);
                label(window.item(hub_controls::FIND_TOOL), "craft eligibility");
                window.click(OPEN_TOOL);
                let report = || window_text(window.item(eligibility::REPORT));
                assert!(report().contains("Paste an advanced item copy"));
                assert_eq!(
                    unsafe { IsWindowEnabled(window.item(eligibility::SIMULATE)) },
                    0
                );
                window.click(INSPECT_NAV);
                window.click(TOOL_INSPECT_TAB);
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog.inspect.paste(|| Some(HYBRID_BOW.into()));
                    dialog.refresh(None);
                });
                window.click(eligibility::OPEN);
                assert!(report().starts_with("Eligible to roll · Open prefix"));
                assert_eq!(
                    unsafe { IsWindowEnabled(window.item(eligibility::SIMULATE)) },
                    1
                );
                window.select(eligibility::TARGET, 2);
                window.select(eligibility::TIER, 1);
                assert!(report().starts_with("Eligible to roll · Open suffix"));
                assert!(report().contains("Perfect Exalted Orb · No selected tier"));
                window.click(INSPECT_RESULT);
                assert!(window_text(window.item(INSPECT_SOURCE)).contains("Fixture Dusk"));
                window.click(eligibility::OPEN);
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .eligibility
                        .paste_item(|| Some(format!("{HYBRID_BOW}\n--------\nCorrupted")));
                });
                assert!(report().starts_with("Restricted · Corrupted item"));
                window.click(eligibility::CLEAR);
                assert!(report().contains("Paste an advanced item copy"));
            }
            "item-decision" | "item-decision-restart" => {
                const CANDIDATE: &str = "Item Class: Bows\nRarity: Rare\nFixture Storm\nFixture Longbow\n--------\nPhysical Damage: 30-50\nAttacks per Second: 1.50\nQuality: +12%\n--------\nSockets: S S\n--------\nItem Level: 72";
                const BASELINE: &str = "Item Class: Bows\nRarity: Normal\nFixture Equipped Bow\n--------\nPhysical Damage: 20-40\nAttacks per Second: 1.50\n--------\nItem Level: 60";
                window.click(INSPECT_NAV);
                window.click(TOOL_INSPECT_TAB);
                window.click(decision::DECISION);
                assert!(is_editable_text(window.item(decision::BASE)));
                assert!(is_editable_text(window.item(decision::LEVEL)));
                assert!(is_edit_control(window.item(INSPECT_SOURCE)));
                assert!(!is_editable_text(window.item(INSPECT_SOURCE)));
                let report = || window_text(window.item(decision::REPORT));
                assert!(report().contains("Copy an item in PoE 2"));
                if phase == "item-decision" {
                    window.select(decision::MODE, 1);
                    label(window.item(decision::BASE), "Fixture Longbow");
                    label(window.item(decision::LEVEL), "bad");
                    window.click(decision::SAVE);
                    DIALOG.with(|slot| {
                        let slot = slot.borrow();
                        let dialog = slot.as_ref().unwrap();
                        assert!(
                            window_text(dialog.status)
                                .contains("Enter a positive whole item level")
                        );
                    });
                    label(window.item(decision::LEVEL), "70");
                    window.click(decision::SAVE);
                } else {
                    assert_eq!(window_text(window.item(decision::BASE)), "Fixture Longbow");
                    assert_eq!(window_text(window.item(decision::LEVEL)), "70");
                    assert_eq!(
                        unsafe { SendMessageW(window.item(decision::MODE), CB_GETCURSEL, 0, 0) },
                        1
                    );
                }
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .inspect
                        .paste(|| Some(CANDIDATE.into()));
                });
                window.click(decision::DECISION);
                assert!(report().contains("Keep · Matches your wanted base"));
                assert!(report().contains("2 Artificer's Shards"));
                window.click(INSPECT_COMPARE);
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .compare
                        .paste(gear_controls::BASELINE, || Some(BASELINE.into()));
                });
                window.click(INSPECT_RESULT);
                assert!(report().contains("physical weapon DPS rises from 45.00 to 60.00"));
                assert!(report().contains("Fixture Equipped Bow"));
                window.select(decision::MODE, 0);
                assert!(report().contains("Trade price unknown"));
                assert!(window_text(window.item(decision::BASE)).is_empty());
                label(window.item(decision::PRICE), "4 Exalted Orbs");
                assert!(report().contains("4 Exalted Orbs (player-entered for this copy)"));
                window.click(decision::DETAILS);
                assert!(window_text(window.item(INSPECT_SOURCE)).contains("Fixture Storm"));
                DIALOG.with(|slot| {
                    slot.borrow_mut().as_mut().unwrap().inspect.paste(|| {
                        Some("Item Class: Uncut Spirit Gems\nRarity: Currency\nUncut Spirit Gem\n--------\nLevel: 8".into())
                    });
                });
                window.click(decision::DECISION);
                assert!(report().contains("engrave a persistent skill"));
                assert_eq!(unsafe { IsWindowEnabled(window.item(INSPECT_COMPARE)) }, 0);
                assert!(report().contains("Trade price unknown"));
                assert!(window_text(window.item(decision::PRICE)).is_empty());
                window.select(decision::MODE, 1);
                window.click(INSPECT_CLEAR);
                assert!(report().contains("Copy an item in PoE 2"));
            }
            "first" => {
                window.click(SETTINGS_NAV);
                window.click(PIN);
                window.click(COMPACT_HUD);
                use crate::preferences::HudAnchor;
                Preferences::update(Some(&prefs), |settings| settings.position_offset = (91, 17))?;
                window.click(TOP_LEFT_HUD_POSITION);
                let placed = Preferences::load(Some(&prefs))?;
                assert_eq!(placed.position_anchor, HudAnchor::TopLeft);
                assert_eq!(placed.position_offset, (0, 0));
                assert!(!placed.pin, "placement keeps the other appearance choices");
                assert!(placed.compact);
                // A later drag is saved relative to the top-left anchor and survives reload.
                Preferences::update(Some(&prefs), |settings| settings.position_offset = (12, 40))?;
                let dragged = Preferences::load(Some(&prefs))?;
                assert_eq!(dragged.position_anchor, HudAnchor::TopLeft);
                assert_eq!(dragged.position_offset, (12, 40));
                window.click(LOWER_HUD_POSITION);
                let lowered = Preferences::load(Some(&prefs))?;
                assert_eq!(lowered.position_anchor, HudAnchor::TopCenter);
                assert_eq!(
                    lowered.position_offset,
                    (0, crate::windows::HUD_HEADER_CLEARANCE)
                );
                window.click(TOP_LEFT_HUD_POSITION);
                window.click(RESET_HUD_POSITION);
                assert!(!Preferences::load(Some(&prefs))?.pin);
                assert_eq!(Preferences::load(Some(&prefs))?.position_offset, (0, 0));
                assert_eq!(
                    Preferences::load(Some(&prefs))?.position_anchor,
                    HudAnchor::TopCenter
                );
                unsafe {
                    let dropdown = window.item(BACKDROP);
                    SendMessageW(dropdown, CB_SETCURSEL, 1, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(BACKDROP) | ((CBN_SELCHANGE as usize) << 16),
                        dropdown as LPARAM,
                    );
                    let slider = window.item(OPACITY);
                    SendMessageW(slider, TBM_SETPOS, 1, 69);
                    SendMessageW(window.0, WM_HSCROLL, 0, slider as LPARAM);
                    SendMessageW(window.0, REVEAL_PAGE, 0, 0);
                }
                assert!(Preferences::load(Some(&prefs))?.backdrop == Backdrop::Dim);
                window.choose("Test_Ranger");
                window.click(FIRST_ROW);
                assert!(window.checked(0));
                window.choose("Test_Monk");
                assert!(!window.checked(0));
                window.click(FIRST_ROW + 1);
                assert!(window.checked(1));
                window.click(TOWN_NAV);
                label(window.item(SEARCH_NAME), "Ranger-style bases");
                label(window.item(SEARCH_TEXT), VENDOR_FIXTURE);
                window.click(SAVE_SEARCH);
                window.click(DEFER_SEARCH);
                assert_eq!(window_text(window.item(DEFER_SEARCH)), "Restore");
                assert_eq!(unsafe { IsWindowEnabled(window.item(COPY_SEARCH)) }, 0);
                window.click(REWARDS_NAV);
                let guide = crate::guide::Guide::load(None).expect("bundled guide loads");
                let mut progress = crate::guide::Tracker::new(guide, None).progress();
                assert!(progress.observed_rewards.record(
                    "Test_Monk",
                    "+30 to [Spirit|Spirit].",
                    Some("G1_12")
                ));
                assert!(progress.observed_rewards.record(
                    "Test_Monk",
                    "+1 [Charm] Slot.",
                    Some("G2_6")
                ));
                progress
                    .unresolved
                    .insert(crate::guide_progress::Unresolved {
                        route: None,
                        character: Some("test_monk".into()),
                        kind: crate::guide_progress::SavedEntry::CheckedObjective,
                        value: "test_area:Retired test objective.".into(),
                        recent_index: None,
                    });
                let state =
                    progress.route_state_mut(&crate::guide_progress::RouteIdentity::bundled());
                state.area = "fixture-retired-page".into();
                state.detour = Some(crate::guide_progress::Detour::Pinned {
                    area: "fixture-retired-page".into(),
                    follow: true,
                });
                storage::write(&path.with_file_name("progress.json"), &progress)?;
                assert!(!window.checked(2));
                unsafe { SendMessageW(window.0, WM_TIMER, REWARD_TIMER, 0) };
                assert!(window.checked(2));
                assert!(window_text(window.item(FIRST_ROW + 2)).contains("Detected"));
                window.select(SECTION, 1);
                assert!(window.checked(1));
                assert!(window_text(window.item(FIRST_ROW + 1)).contains("Choice unknown"));
                window.select(CLAIM_BENEFIT, 3);
                window.click(RECORD_BENEFIT);
                let choice = window_text(window.item(FIRST_ROW + 1));
                assert!(choice.contains("Detected • Choice recorded"));
                assert!(choice.contains("30% increased charm effect duration"));
                let build = Build {
                    name: "Fixture route".into(),
                    skills: Vec::new(),
                    planner: serde_json::json!({"nodes": [42]}),
                    tree_version: None,
                };
                let build_path = path.with_file_name("build-link.json");
                let original = Link {
                    build: Some(build),
                    ..Link::default()
                };
                original.save(Some(&build_path))?;
                window.click(QUEST_NAV);
                assert_eq!(unsafe { IsWindowEnabled(window.item(SAVE_CHOICE)) }, 0);
                window.select(REWARD_PICK, 1);
                label(window.item(CHOICE_REASON), "Fixture charm uptime");
                assert_eq!(unsafe { IsWindowEnabled(window.item(SAVE_CHOICE)) }, 1);
                window.select(QUEST_PICK, 1);
                assert!(window_text(window.item(CHOICE_REASON)).is_empty());
                window.select(QUEST_PICK, 0);
                assert_eq!(
                    window_text(window.item(CHOICE_REASON)),
                    "Fixture charm uptime"
                );

                let mut other = original.clone();
                let build = other.build.as_mut().unwrap();
                build.name = "Another fixture route".into();
                build.planner = serde_json::json!({"nodes": [99]});
                window.click(SETTINGS_NAV);
                other.save(Some(&build_path))?;
                window.click(QUEST_NAV);
                assert!(window_text(window.item(CHOICE_REASON)).is_empty());
                assert_eq!(unsafe { IsWindowEnabled(window.item(SAVE_CHOICE)) }, 0);
                window.click(SETTINGS_NAV);
                original.save(Some(&build_path))?;
                window.click(QUEST_NAV);
                assert_eq!(
                    window_text(window.item(CHOICE_REASON)),
                    "Fixture charm uptime"
                );
                window.click(SAVE_CHOICE);
                assert_eq!(unsafe { IsWindowEnabled(window.item(SAVE_CHOICE)) }, 0);
            }
            "restore" => {
                assert!(!Preferences::load(Some(&prefs))?.pin);
                assert!(Preferences::load(Some(&prefs))?.compact);
                assert_eq!(Preferences::load(Some(&prefs))?.position_offset, (0, 0));
                assert!(Preferences::load(Some(&prefs))?.backdrop == Backdrop::Dim);
                assert_eq!(Preferences::load(Some(&prefs))?.transparency, 69);
                window.click(TOWN_NAV);
                window.select(SAVED_SEARCH, 1);
                assert_eq!(window_text(window.item(SEARCH_TEXT)), VENDOR_FIXTURE);
                assert_eq!(window_text(window.item(DEFER_SEARCH)), "Restore");
                window.click(DEFER_SEARCH);
                assert_ne!(unsafe { IsWindowEnabled(window.item(COPY_SEARCH)) }, 0);
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog.town.copy_search(|_, text| {
                        assert_eq!(text, VENDOR_FIXTURE);
                        Ok(())
                    })?;
                    let town = crate::town_errands::Visit {
                        area: "ardura-caravan".into(),
                        title: "Ardura Caravan".into(),
                        act: 2,
                        character: Some("Test_Monk".into()),
                        next: Some("The Bone Pits".into()),
                        errands: vec![
                            crate::town_errands::Errand {
                                id: "hand-in-horn-components".into(),
                                action: "Hand the three components to Zarka.".into(),
                                contact: Some("Zarka".into()),
                                optional: false,
                            },
                            crate::town_errands::Errand {
                                id: "hand-in-final-letter".into(),
                                action: "Give the Final Letter to Shambrin.".into(),
                                contact: Some("Shambrin".into()),
                                optional: true,
                            },
                        ],
                    };
                    dialog
                        .town
                        .set_context(Some(town), Some("Test_Monk"), &dialog.linked);
                    let report = window_text(window.item(REPORT));
                    assert!(
                        report.find("Story · Zarka").unwrap()
                            < report.find("Optional · Shambrin").unwrap()
                    );
                    assert_eq!(
                        unsafe { SendMessageW(window.item(SEARCH_SCOPE), CB_GETCURSEL, 0, 0) },
                        1
                    );
                    assert_eq!(window_text(window.item(BACK_TO_HUD)), "Back to HUD");
                    Ok::<_, io::Error>(())
                })?;
                window.select(SEARCH_SCOPE, 6);
                assert_eq!(window_text(window.item(SEARCH_TEXT)), "");
                label(window.item(SEARCH_NAME), "Linked build bases");
                label(window.item(SEARCH_TEXT), "spell damage");
                window.click(SAVE_SEARCH);
                assert_eq!(
                    unsafe { SendMessageW(window.item(SAVED_SEARCH), CB_GETCURSEL, 0, 0) },
                    1
                );
                window.select(SEARCH_SCOPE, 0);
                window.select(SAVED_SEARCH, 1);
                assert_eq!(window_text(window.item(SEARCH_TEXT)), VENDOR_FIXTURE);
                window.click(REWARDS_NAV);
                window.choose("Test_Ranger");
                window.click(TOWN_NAV);
                window.select(SEARCH_SCOPE, 0);
                assert_eq!(
                    unsafe { SendMessageW(window.item(SAVED_SEARCH), CB_GETCOUNT, 0, 0) },
                    1
                );
                window.click(REWARDS_NAV);
                window.choose("Test_Monk");
                window.click(QUEST_NAV);
                assert_eq!(
                    unsafe { SendMessageW(window.item(REWARD_PICK), CB_GETCURSEL, 0, 0) },
                    1
                );
                assert_eq!(
                    window_text(window.item(CHOICE_REASON)),
                    "Fixture charm uptime"
                );
                window.click(SETTINGS_NAV);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    dialog.update_tracking(Some(&TrackingStatus {
                        state: Status::Waiting,
                        log: Some(r"W:\Fixture Steam\logs\Client.txt".into()),
                        zone: Some("The Grelwood".into()),
                        area_level: Some(8),
                        area_is_town: false,
                        character: Some("Test_Monk".into()),
                        character_level: Some(24),
                        following: Some(false),
                        objectives_locked: Some(true),
                        reward_history: Some(HistoryStatus::Checking),
                        town: None,
                        pace: None,
                        timer: None,
                    }));
                    assert_eq!(
                        window_text(window.item(TRACKING_LOG)),
                        r"W:\Fixture Steam\logs\Client.txt"
                    );
                    assert_eq!(
                        window_text(dialog.tracking_fields[0]),
                        "Waiting for PoE 2 · checking rewards"
                    );
                    assert_eq!(window_text(dialog.tracking_fields[2]), "The Grelwood");
                    assert_eq!(window_text(dialog.tracking_fields[3]), "Test_Monk");
                    assert_eq!(
                        window_text(window.item(TRACKING_RESUME)),
                        "Resume following"
                    );
                    assert_eq!(
                        unsafe { SendMessageW(window.item(TRACKING_LOCK), BM_GETCHECK, 0, 0) },
                        1
                    );
                });
                window.click(REWARDS_NAV);
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog.update_reward_history(Some(HistoryStatus::Checking));
                    assert!(
                        window_text(dialog.status)
                            .contains("More rewards may be confirmed shortly")
                    );
                    dialog.update_reward_history(Some(HistoryStatus::Unavailable));
                    assert!(window_text(dialog.status).contains("Verify the game log"));
                    dialog.update_reward_history(Some(HistoryStatus::Current));
                    assert!(window_text(dialog.status).contains("check the rest by hand"));
                });
                assert_eq!(window_text(window.item(CHARACTER)), "Test_Monk");
                assert!(!window.checked(0));
                assert!(window.checked(1));
                assert!(window.checked(2));
                window.select(SECTION, 1);
                assert!(window.checked(1));
                assert!(
                    window_text(window.item(FIRST_ROW + 1))
                        .contains("30% increased charm effect duration")
                );
                window.choose("Test_Ranger");
                assert!(!window.checked(1));
                window.choose("Test_Monk");
                assert!(window.checked(1));
                window.select(CLAIM_BENEFIT, 0);
                window.click(RECORD_BENEFIT);
                assert!(window_text(window.item(FIRST_ROW + 1)).contains("Choice unknown"));
                window.select(SECTION, 0);
                window.click(PROGRESS_NAV);
                let report = window.item(PROGRESS_REPORT);
                let text = window_text(report);
                assert!(text.contains("Unidentified legacy route • test_monk • Checked objective"));
                assert!(text.contains("test_area:Retired test objective."));
                assert!(text.contains("Saved guide page\r\nfixture-retired-page"));
                assert!(text.contains("Pinned detour\r\nfixture-retired-page"));
                assert!(text.contains("to review"));
                let saved_before = fs::read(path.with_file_name("progress.json"))?;
                window.click(REFRESH_PROGRESS);
                assert_eq!(window_text(report), text);
                assert_eq!(
                    fs::read(path.with_file_name("progress.json"))?,
                    saved_before
                );
                assert_ne!(
                    unsafe { GetWindowLongW(report, GWL_STYLE) } & ES_READONLY,
                    0
                );
                window.click(REWARDS_NAV);
                let filter = "Test_Ranger";
                let data = COPYDATASTRUCT {
                    dwData: FILTER_REWARDS + 1,
                    cbData: filter.len() as u32,
                    lpData: filter.as_ptr().cast_mut().cast(),
                };
                unsafe {
                    assert_eq!(
                        SendMessageW(
                            window.0,
                            WM_COPYDATA,
                            0,
                            (&data as *const COPYDATASTRUCT) as LPARAM
                        ),
                        1
                    );
                    assert_eq!(SendMessageW(window.item(SECTION), CB_GETCURSEL, 0, 0), 1);
                }
                assert_eq!(window_text(window.item(CHARACTER)), filter);
                assert_eq!(
                    crate::rewards::selected_character(&path)?
                        .unwrap()
                        .character,
                    "Test_Monk"
                );
                unsafe {
                    let section = window.item(SECTION);
                    SendMessageW(section, CB_SETCURSEL, 0, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(SECTION) | ((CBN_SELCHANGE as usize) << 16),
                        section as LPARAM,
                    );
                }
                window.choose("Test_Ranger");
                assert!(window.checked(0));
                assert!(!window.checked(1));
                assert!(!window.checked(2));
                window.click(FIRST_ROW);
            }
            "confirm" => {
                assert_eq!(window_text(window.item(CHARACTER)), "Test_Ranger");
                assert!(!window.checked(0));
                window.choose("Test_Monk");
                assert!(window.checked(1));
                window.click(EDITION_NAV);
                unsafe {
                    SendMessageW(window.item(CAMPAIGN_EDITION), CB_SETCURSEL, 1, 0);
                    SendMessageW(window.item(EDITION_START), CB_SETCURSEL, 4, 0);
                }
                label(window.item(EDITION_CHARACTER), "Test_Monk");
                window.click(EDITION_PREVIEW);
                assert!(
                    window_text(window.item(EDITION_REVIEW))
                        .contains("Atlas • campaign guide paused")
                );
                label(window.item(LEAGUE_PROFILE), "Fixture");
                assert!(window_text(window.item(EDITION_REVIEW)).contains("Preview it again"));
                assert_eq!(
                    unsafe {
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                            window.item(EDITION_SAVE),
                        )
                    },
                    0
                );
                assert!(
                    EditionConfig::load(path.parent().unwrap())?
                        .pending
                        .is_none()
                );
                label(window.item(LEAGUE_PROFILE), "");
                window.click(EDITION_PREVIEW);
                window.click(EDITION_SAVE);
                let config = EditionConfig::load(path.parent().unwrap())?;
                assert!(config.active.is_none());
                assert_eq!(config.pending.unwrap().selection.start, Start::Atlas);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let edition = &slot.as_ref().unwrap().edition;
                    assert!(window_text(edition.current).contains("Early Access"));
                    assert!(window_text(edition.queued).contains("Full Release"));
                });
                assert!(!path.with_file_name("progress.full-release._.json").exists());
                window.click(CRAFT_NAV);
                let craft_path = path.with_file_name("craft-check.json");
                assert!(!craft_path.exists());
                use smart_rolling_controls::{
                    ADVANCED_REGEX, BUDGET, CATALOG_LIST, CATEGORY, COPY_SEARCH, FIND_ENTRY,
                    ITEM_CLASS, MINIMUM_ROLL, SELECTED_LIST, TOGGLE_ENTRY,
                };
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
                assert_ne!(
                    unsafe { GetWindowLongW(window.item(CATALOG_LIST), GWL_STYLE) } as u32
                        & WS_VISIBLE,
                    0
                );
                for (from, to) in [
                    (FIND_ENTRY, CATEGORY),
                    (CATEGORY, ITEM_CLASS),
                    (ITEM_CLASS, CATALOG_LIST),
                    (CATALOG_LIST, SELECTED_LIST),
                ] {
                    assert_eq!(
                        unsafe { GetNextDlgTabItem(window.0, window.item(from), 0) },
                        window.item(to),
                        "unexpected Smart Rolling tab order after {from}",
                    );
                }
                label(window.item(FIND_ENTRY), "attack speed");
                assert_eq!(
                    unsafe { SendMessageW(window.item(CATALOG_LIST), LB_GETCOUNT, 0, 0) },
                    1
                );
                unsafe { SendMessageW(window.item(CATALOG_LIST), LB_SETCURSEL, 0, 0) };
                window.click(TOGGLE_ENTRY);
                assert_eq!(
                    unsafe { SendMessageW(window.item(SELECTED_LIST), LB_GETCOUNT, 0, 0) },
                    1
                );
                assert!(unsafe { IsWindowEnabled(window.item(COPY_SEARCH)) } != 0);
                assert!(window_text(window.item(BUDGET)).contains("1 selected"));
                label(window.item(MINIMUM_ROLL), "26.5");
                assert!(unsafe { IsWindowEnabled(window.item(COPY_SEARCH)) } == 0);
                window.click(CRAFT_PREVIEW);
                assert!(window_text(window.item(CRAFT_REVIEW)).contains("No match in this sample"));
                label(window.item(MINIMUM_ROLL), "26");
                assert!(unsafe { IsWindowEnabled(window.item(COPY_SEARCH)) } != 0);
                assert!(
                    window_text(window.item(CRAFT_REVIEW))
                        .contains("Match — 26% increased Attack Speed")
                );
                label(window.item(CRAFT_NAME), "Test attack speed");
                window.click(CRAFT_SAVE);
                let built = CraftSettings::load(&craft_path)?;
                assert_eq!(built.selection.unwrap().picks[0].minimum, "26");
                window.click(SETTINGS_NAV);
                window.click(CRAFT_NAV);
                assert_eq!(window_text(window.item(MINIMUM_ROLL)), "26");

                window.click(ADVANCED_REGEX);
                label(window.item(CRAFT_NAME), "Test Lightning target");
                label(
                    window.item(CRAFT_REGEX),
                    "Adds [0-9]+ to [0-9]+ Lightning Damage",
                );
                window.click(CRAFT_PREVIEW);
                assert!(
                    window_text(window.item(CRAFT_REVIEW))
                        .contains("Match — Adds 8 to 22 Lightning Damage")
                );
                assert!(CraftSettings::load(&craft_path)?.selection.is_some());
                window.click(CRAFT_SAVE);
                let prior = CraftSettings::load(&craft_path)?;
                assert_eq!(prior.name, "Test Lightning target");
                assert!(!prior.enabled);
                label(window.item(CRAFT_REGEX), "[");
                window.click(CRAFT_SAVE);
                assert!(
                    window_text(window.item(CRAFT_REVIEW)).contains("Could not save the target")
                );
                assert!(CraftSettings::load(&craft_path)? == prior);

                window.click(INSPECT_NAV);
                use hub_controls::{FAVORITE_TOOL, FIND_TOOL, TOOL_LIST};
                label(window.item(FIND_TOOL), "weapon dps");
                assert_eq!(
                    unsafe { SendMessageW(window.item(TOOL_LIST), LB_GETCOUNT, 0, 0) },
                    1
                );
                window.click(FAVORITE_TOOL);
                window.click(OPEN_TOOL);
                assert_eq!(
                    window_text(window.item(hub_controls::FAVORITE_TOOL)),
                    "Remove favorite"
                );
                let tool_prefs = path.with_file_name(tool_hub::FILE);
                let prefs = tool_hub::Preferences::load(Some(&tool_prefs))?;
                assert!(prefs.favorite(Tool::Compare));
                assert!(prefs.recent(Tool::Compare));
                window.click(INSPECT_NAV);
                label(window.item(FIND_TOOL), "does not exist");
                assert!(window_text(window.item(TOOL_DETAILS)).contains("No matching tools."));
                assert_eq!(unsafe { IsWindowEnabled(window.item(OPEN_TOOL)) }, 0);
                assert_eq!(
                    unsafe { IsWindowEnabled(window.item(hub_controls::CLEAR_QUERY)) },
                    1
                );
                window.click(hub_controls::CLEAR_QUERY);
                assert!(window_text(window.item(FIND_TOOL)).is_empty());
                assert_eq!(unsafe { IsWindowEnabled(window.item(OPEN_TOOL)) }, 1);
                assert_eq!(
                    unsafe { IsWindowEnabled(window.item(hub_controls::CLEAR_QUERY)) },
                    0
                );
                DIALOG.with(|slot| {
                    assert!(
                        slot.borrow()
                            .as_ref()
                            .unwrap()
                            .hub
                            .can_open_with_enter(window.item(FIND_TOOL))
                    );
                });
                window.click(TOOL_INSPECT_TAB);
                let reads = std::cell::Cell::new(0);
                let snapshot = DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let inspect = &mut slot.as_mut().unwrap().inspect;
                    inspect.paste(|| {
                        reads.set(reads.get() + 1);
                        Some(CRAFT_SAMPLE.into())
                    });
                    inspect.item.current().unwrap()
                });
                assert!(window_text(window.item(INSPECT_FIELDS)).contains("Explicit modifiers"));
                assert_eq!(
                    window_text(window.item(INSPECT_SOURCE)).replace("\r\n", "\n"),
                    CRAFT_SAMPLE
                );
                window.click(INSPECT_CRAFT);
                assert!(
                    window_text(window.item(CRAFT_REVIEW))
                        .contains("Inspected item — Match — Adds 8 to 22 Lightning Damage")
                );
                assert!(CraftSettings::load(&craft_path)? == prior);
                window.click(INSPECT_NAV);
                window.click(TOOL_INSPECT_TAB);
                assert!(window_text(window.item(CRAFT_REVIEW)).is_empty());
                DIALOG.with(|slot| {
                    let current = slot
                        .borrow()
                        .as_ref()
                        .unwrap()
                        .inspect
                        .item
                        .current()
                        .unwrap();
                    assert!(std::sync::Arc::ptr_eq(&snapshot, &current));
                });
                assert_eq!(reads.get(), 1);

                window.click(TOOL_COMPARE_TAB);
                use gear_controls::{BASELINE, COMPARE_PANE, COMPARE_SET, FIRST_TOTAL};
                assert!(
                    window_text(window.item(COMPARE_PANE))
                        .contains("Hypothetical candidate  ·  Paste item")
                );
                window.click(TOOL_INSPECT_TAB);
                window.click(INSPECT_COMPARE);
                assert!(
                    window_text(window.item(COMPARE_PANE))
                        .contains("Hypothetical candidate  ·  Storm String")
                );
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let compare = &mut slot.as_mut().unwrap().compare;
                    assert!(std::sync::Arc::ptr_eq(&snapshot, &compare.comparison.candidate.current().unwrap()));
                    let baseline = "Item Class: Bows\nRarity: Rare\nTest Equipped Bow\nTest Bow\n--------\nPhysical Damage: 14-26\nAttacks per Second: 1.25\n--------\nItem Level: 50\n--------\n+10 to Dexterity";
                    compare.paste(BASELINE, || {
                        reads.set(reads.get() + 1);
                        Some(baseline.into())
                    });
                });
                assert_eq!(reads.get(), 2);
                window.click(INSPECT_RESULT);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    assert!(dialog.page == Section::Inspect);
                    assert!(Arc::ptr_eq(
                        &snapshot,
                        &dialog.inspect.item.current().unwrap()
                    ));
                });
                assert_eq!(reads.get(), 2);
                window.click(TOOL_COMPARE_TAB);
                let report = window.item(COMPARE_PANE);
                assert!(window_text(report).contains("Physical weapon DPS  ·  25.00 → Unknown"));
                assert!(
                    window_text(report).contains("Player-confirmed equipped  ·  Test Equipped Bow")
                );
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let compare = &mut slot.as_mut().unwrap().compare;
                    compare.paste(gear_controls::CANDIDATE, || Some("unrelated text".into()));
                    assert!(compare.status.contains("Could not paste candidate"));
                    assert!(Arc::ptr_eq(
                        &snapshot,
                        &compare.comparison.candidate.current().unwrap()
                    ));
                });
                assert!(window_text(report).contains("Hypothetical candidate  ·  Storm String"));
                label(window.item(FIRST_TOTAL + 2), "80");
                assert!(window_text(report).contains("Dexterity  ·  +11  ·  80 → 91"));
                let set = window.item(COMPARE_SET);
                for (index, expected) in [
                    (1, "Player-confirmed equipped  ·  Paste item"),
                    (0, "80 → 91"),
                ] {
                    unsafe {
                        SendMessageW(set, CB_SETCURSEL, index, 0);
                        SendMessageW(
                            window.0,
                            WM_COMMAND,
                            usize::from(COMPARE_SET) | ((CBN_SELCHANGE as usize) << 16),
                            set as LPARAM,
                        );
                    }
                    assert!(window_text(report).contains(expected));
                }
                window.click(gear_controls::CLEAR_COMPARE);
                assert!(window_text(report).contains("Hypothetical candidate  ·  Paste item"));
                assert!(window_text(window.item(FIRST_TOTAL + 2)).is_empty());
                window.click(TOOL_INSPECT_TAB);
                window.click(INSPECT_CLEAR);
                assert!(window_text(window.item(INSPECT_FIELDS)).is_empty());
                assert!(window_text(window.item(INSPECT_SOURCE)).is_empty());
                assert_eq!(
                    unsafe { GetWindowLongW(window.item(INSPECT_FIELDS), GWL_STYLE) as u32 }
                        & WS_VISIBLE,
                    0
                );
                let ring = "Item Class: Rings\nRarity: Rare\nFixture Silver\nFixture Ring\n--------\nItem Level: 43\n--------\n+15 to Dexterity";
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog.inspect.paste(|| Some("Item Class: Stackable Currency\nRarity: Currency\nFixture Orb\n--------\nStack Size: 1/10".into()));
                    dialog.refresh(None);
                });
                assert_eq!(unsafe { IsWindowEnabled(window.item(INSPECT_COMPARE)) }, 0);
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog.inspect.paste(|| Some(ring.into()));
                    dialog.refresh(None);
                });
                window.click(INSPECT_COMPARE);
                assert_eq!(
                    unsafe {
                        SendMessageW(window.item(gear_controls::COMPARE_SLOT), CB_GETCURSEL, 0, 0)
                    },
                    2
                );
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog
                        .compare
                        .paste(BASELINE, || Some(ring.replace("Rings", "Gloves")));
                    assert!(dialog.compare.pin_summary().is_none());
                    dialog.compare.paste(BASELINE, || {
                        Some(
                            ring.replace("Fixture Silver", "Fixture Copper")
                                .replace("+15", "+5"),
                        )
                    });
                    assert!(
                        dialog
                            .compare
                            .pin_summary()
                            .unwrap()
                            .contains("Fixture Silver vs Fixture Copper")
                    );
                });
                let comparison = window_text(window.item(COMPARE_PANE));
                assert!(
                    comparison
                        .find("Dexterity  ·  +10")
                        .zip(comparison.find("Missing character inputs"))
                        .is_some_and(|(delta, note)| delta < note),
                    "{comparison}"
                );
                window.click(TOOL_INSPECT_TAB);
                use crate::waystone_check::{
                    Profiles,
                    tests::{TABLET, WAYSTONE},
                };
                use waystone_controls::{
                    CHOOSE_SEARCH_RULE, EDIT_RULES, PROFILE_NAME, REVIEW, SAVE_PROFILE,
                    SEARCH_PREVIEW, SELECT_PROFILE,
                };
                DIALOG.with(|slot| {
                    slot.borrow_mut().as_mut().unwrap().inspect.paste(|| {
                        reads.set(reads.get() + 1);
                        Some(WAYSTONE.into())
                    });
                });
                assert_eq!(window_text(window.item(INSPECT_COMPARE)), "Check Waystone");
                window.click(INSPECT_COMPARE);
                assert_eq!(reads.get(), 3);
                let report = window.item(REVIEW);
                assert!(window_text(report).starts_with("Avoid · Recovery-dependent"));
                let select = |id, index| {
                    let combo = window.item(id);
                    unsafe {
                        SendMessageW(combo, CB_SETCURSEL, index, 0);
                        SendMessageW(
                            window.0,
                            WM_COMMAND,
                            usize::from(id) | ((CBN_SELCHANGE as usize) << 16),
                            combo as LPARAM,
                        );
                    }
                };
                select(SELECT_PROFILE, 1);
                assert!(
                    window_text(report).starts_with("Desirable rule matched · Recovery-tolerant")
                );
                select(CHOOSE_SEARCH_RULE, 1);
                assert!(
                    window_text(window.item(SEARCH_PREVIEW)).contains("\"waystone drop chance\"")
                );
                let rules = "avoid: less Recovery Rate & to Maximum Resistances";
                label(window.item(PROFILE_NAME), "Test Ranger Set I");
                label(window.item(EDIT_RULES), rules);
                window.click(SAVE_PROFILE);
                let profiles = path.with_file_name("waystone-profiles.json");
                assert_eq!(
                    Profiles::load(Some(&profiles))?.rules("Test Ranger Set I"),
                    Some(rules)
                );
                assert!(window_text(report).starts_with("No rule triggered · Test Ranger Set I"));
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .waystone
                        .paste(ItemKind::Tablet, || Some(TABLET.into()));
                });
                assert!(window_text(report).starts_with("Avoid · Test Ranger Set I"));
                assert!(window_text(report).contains("Test Storm Tablet"));
                assert!(!fs::read_to_string(profiles)?.contains("Test Storm Tablet"));
                label(window.item(EDIT_RULES), "Unrecognized effect");
                window.click(waystone_controls::CHECK);
                assert!(window_text(report).contains("Line 1."));
                assert_eq!(unsafe { IsWindowEnabled(window.item(PIN_RESULT)) }, 0);
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    dialog
                        .waystone
                        .paste(ItemKind::Waystone, || Some(TABLET.into()));
                    assert!(dialog.waystone.status.contains("Previous items kept"));
                });
                assert!(window_text(report).contains("Line 1."));
                label(
                    window.item(EDIT_RULES),
                    "caution: waystone drop chance\r\navoid: {roll}% to Maximum Resistances <= -10",
                );
                window.click(waystone_controls::CHECK);
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .waystone
                        .paste(ItemKind::Tablet, || {
                            Some(
                                TABLET
                                    .replace("Test Storm Tablet", "Fixture extra Tablet")
                                    .replace("-10%", "-3%"),
                            )
                        });
                });
                let reviewed = window_text(report);
                assert!(reviewed.starts_with("Avoid"));
                assert!(
                    reviewed.find("roll -10 · meets threshold").unwrap()
                        < reviewed.find("Items checked").unwrap()
                );
                assert!(reviewed.contains("Tablet 1 · Test Storm Tablet"));
                assert!(reviewed.contains("Tablet 2 · Fixture extra Tablet"));
                window.click(waystone_controls::REMOVE_TABLET);
                assert!(!window_text(report).contains("Tablet 2 ·"));

                window.click(TOOL_FILTER_TAB);
                use filter_controls::{FACTS, FROM_INSPECT, PATH, REPORT, TRACE};
                let fixture = path.with_file_name("trace-fixture.filter");
                let source = "Show\n Class Waystones\n AreaLevel < 70\n SetFontSize 33\nHide\n Class Waystones";
                fs::write(&fixture, source)?;
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .filter
                        .select_file(fixture.clone());
                });
                assert!(window_text(window.item(PATH)).ends_with("trace-fixture.filter"));
                window.click(FROM_INSPECT);
                let drop_facts = window_text(window.item(FACTS));
                assert!(drop_facts.contains("Class: Waystones"));
                assert!(drop_facts.contains("Identified: ?"));
                assert_eq!(reads.get(), 3);
                window.click(TRACE);
                let report = window.item(REPORT);
                assert!(window_text(report).starts_with("Visibility · Unknown"));
                label(
                    window.item(FACTS),
                    &drop_facts.replace("AreaLevel: ?", "AreaLevel: 69"),
                );
                window.click(TRACE);
                assert!(
                    window_text(report).starts_with("Visibility · Shown · trace-fixture.filter:1")
                );
                assert!(window_text(report).contains("Font size · 33 · trace-fixture.filter:4"));
                label(
                    window.item(FACTS),
                    &drop_facts.replace("AreaLevel: ?", "AreaLevel: 70"),
                );
                window.click(TRACE);
                assert!(
                    window_text(report).starts_with("Visibility · Hidden · trace-fixture.filter:5")
                );
                assert!(window_text(report).contains("Drop facts from Test Waystone"));
                let facts = window.item(FACTS);
                label(
                    facts,
                    &drop_facts.replace("Class: Waystones", "Class: Bows"),
                );
                unsafe {
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(FACTS) | ((EN_CHANGE as usize) << 16),
                        facts as LPARAM,
                    );
                }
                assert_eq!(unsafe { IsWindowEnabled(window.item(PIN_RESULT)) }, 0);
                window.click(TRACE);
                assert!(window_text(report).contains("Using the entered identity"));
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    assert!(
                        dialog
                            .filter
                            .pin_summary()
                            .unwrap()
                            .ends_with("Entered drop facts")
                    );
                });
                window.click(INSPECT_RESULT);
                assert!(window_text(window.item(INSPECT_SOURCE)).contains("Test Waystone"));
                window.click(TOOL_FILTER_TAB);
                assert!(window_text(report).contains("Using the entered identity"));
                assert_eq!(fs::read_to_string(&fixture)?, source);
                fs::remove_file(fixture)?;

                use crate::spirit_check::tests::CASE_055;
                use spirit_controls::{
                    BASIC, BREAKDOWN, CALCULATE, CHARACTER_NAME, INPUT_MODE, NOTES, PREVIEW_CHANGE,
                    WEAPON_SET,
                };
                window.click(TOOL_SPIRIT_TAB);
                label(window.item(CHARACTER_NAME), "Test Ranger");
                for ((id, _, _), value) in
                    BASIC.into_iter().zip(["Test Aura", "40", "10", "25", ""])
                {
                    label(window.item(id), value);
                }
                window.click(CALCULATE);
                let spirit = window.item(BREAKDOWN);
                assert!(window_text(spirit).contains("Headroom after this skill · 5"));
                label(window.item(BASIC[3].0), "invalid");
                window.click(CALCULATE);
                assert!(!window_text(spirit).contains("Headroom"));
                label(window.item(BASIC[3].0), "25");
                window.click(INPUT_MODE);
                assert!(window_text(window.item(NOTES)).contains("Base cost: 25"));
                label(
                    window.item(NOTES),
                    &format!("{CASE_055}\nIn-game cost: 36").replace('\n', "\r\n"),
                );
                window.click(CALCULATE);
                assert!(
                    window_text(spirit).starts_with("Test Ranger · Weapon set I · Entered setup")
                );
                assert!(window_text(spirit).contains("Available before this skill · 33"));
                assert!(window_text(spirit).contains("Calculated cost · 35"));
                assert!(window_text(spirit).contains("Effective cost used · 36"));
                assert_eq!(
                    unsafe { GetNextDlgTabItem(window.0, window.item(NOTES), 0) },
                    spirit
                );
                window.click(PREVIEW_CHANGE);
                assert!(
                    window_text(spirit).starts_with("Test Ranger · Weapon set I · What-if preview")
                );
                assert!(window_text(spirit).contains("Entered in-game cost · Unknown"));
                let draft = window_text(window.item(NOTES))
                    .replace("More efficiency %: -20", "More efficiency %: 0");
                label(window.item(NOTES), &draft);
                window.click(CALCULATE);
                assert!(window_text(spirit).contains("Headroom after this skill · 5"));
                select(WEAPON_SET, 1);
                assert!(
                    window_text(spirit).starts_with("Test Ranger · Weapon set II · Entered setup")
                );
                label(
                    window.item(NOTES),
                    "Skill: Test Set II\r\nTotal Spirit: 70\r\nReserved Spirit: 0\r\nBase cost: 22",
                );
                window.click(CALCULATE);
                assert!(window_text(spirit).contains("Headroom after this skill · 48"));
                select(WEAPON_SET, 0);
                assert!(window_text(spirit).contains("Headroom after this skill · 5"));
                window.click(PREVIEW_CHANGE);
                assert!(window_text(spirit).contains("Entered in-game cost · 36"));
                assert!(window_text(spirit).contains("Headroom after this skill · -3"));
                use crate::trade_search::{self, tests::RARE_BOW};
                use trade_controls as trade;
                let fixture = Arc::new(ItemSnapshot::parse(RARE_BOW).unwrap());
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .inspect
                        .item
                        .use_snapshot(fixture.clone());
                });
                window.click(INSPECT_NAV);
                label(window.item(FIND_TOOL), "rare comparable");
                window.click(OPEN_TOOL);
                window.click(trade::USE_INSPECTED);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    assert!(dialog.page == Section::Trade);
                    assert!(Arc::ptr_eq(&fixture, &dialog.trade.source().unwrap()));
                });
                let stats = window.item(trade::STATS);
                unsafe {
                    SendMessageW(stats, LB_SETCURSEL, 6, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(trade::STATS) | ((LBN_SELCHANGE as usize) << 16),
                        stats as LPARAM,
                    );
                    SendMessageW(window.item(trade::REQUIRED), BM_SETCHECK, 0, 0);
                }
                window.click(trade::APPLY);
                label(window.item(trade::LEAGUE), "Fixture League");
                let url =
                    "https://www.pathofexile.com/trade2/search/poe2/Fixture%20League/Fixture1";
                label(window.item(trade::URL), url);
                window.click(trade::SAVE);
                let trade_path = path.with_file_name(trade_search::FILE);
                let book = trade_search::Book::load(Some(&trade_path))?;
                assert!(!book.briefs[0].stats[6].required);
                assert_eq!(book.briefs[0].url, url);
                let visible =
                    |item| unsafe { GetWindowLongW(item, GWL_STYLE) as u32 & WS_VISIBLE != 0 };
                assert!(visible(window.item(trade::OPEN_TRADE)));
                label(window.item(trade::URL), "unfinished URL");
                label(window.item(trade::BUDGET), "unfinished budget");
                unsafe {
                    SendMessageW(stats, LB_SETCURSEL, 0, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(trade::STATS) | ((LBN_SELCHANGE as usize) << 16),
                        stats as LPARAM,
                    );
                }
                let select_stat = |index| unsafe {
                    SendMessageW(stats, LB_SETCURSEL, index, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(trade::STATS) | ((LBN_SELCHANGE as usize) << 16),
                        stats as LPARAM,
                    );
                };
                let row = |index| trade::list_text(stats, index).unwrap_or_default();
                // The Wanted stats row leads with requirement and bounds, so a narrow list
                // clips the long stat text rather than the thresholds.
                assert!(row(0).contains(" · Item property · "), "{}", row(0));
                assert!(!row(0).contains('≥'));
                label(window.item(trade::MIN), "invalid roll");
                assert!(
                    !row(0).contains('≥'),
                    "an invalid bound leaves the last valid row"
                );
                select_stat(6);
                assert_eq!(unsafe { SendMessageW(stats, LB_GETCURSEL, 0, 0) }, 0);
                assert_eq!(window_text(window.item(trade::MIN)), "invalid roll");
                window.click(trade::LISTING_VIEW);
                assert!(visible(window.item(trade::MIN)));
                let status =
                    || DIALOG.with(|slot| window_text(slot.borrow().as_ref().unwrap().status));
                let focused =
                    || unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
                let saved_ranges = || {
                    trade_search::Book::load(Some(&trade_path))
                        .map(|book| book.briefs[0].stats[0].ranges.clone())
                };
                let saved_before = saved_ranges()?;
                // A malformed Minimum names Minimum and focuses it.
                let message = status();
                assert!(message.contains("Selected stat"), "{message}");
                assert!(
                    message.contains("Minimum roll is not a number"),
                    "{message}"
                );
                assert_eq!(focused(), window.item(trade::MIN));
                // A valid Minimum with a malformed Maximum keeps focus in Maximum, keeps both
                // drafts, the selected row and roll, and leaves the saved brief alone.
                let roll_index =
                    || unsafe { SendMessageW(window.item(trade::ROLL), CB_GETCURSEL, 0, 0) };
                let roll_before = roll_index();
                label(window.item(trade::MIN), "20");
                label(window.item(trade::MAX), "invalid roll");
                select_stat(6);
                assert_eq!(unsafe { SendMessageW(stats, LB_GETCURSEL, 0, 0) }, 0);
                assert_eq!(roll_index(), roll_before);
                let message = status();
                assert!(
                    message.contains("Maximum roll is not a number"),
                    "{message}"
                );
                assert!(!message.contains("Minimum roll"), "{message}");
                assert_eq!(focused(), window.item(trade::MAX));
                assert_eq!(window_text(window.item(trade::MIN)), "20");
                assert_eq!(window_text(window.item(trade::MAX)), "invalid roll");
                // An inverted pair always recovers at Minimum, and says which way to fix it.
                label(window.item(trade::MIN), "30");
                label(window.item(trade::MAX), "20");
                select_stat(6);
                assert_eq!(unsafe { SendMessageW(stats, LB_GETCURSEL, 0, 0) }, 0);
                assert_eq!(roll_index(), roll_before);
                let message = status();
                assert!(
                    message.contains("Minimum roll is above Maximum roll"),
                    "{message}"
                );
                assert_eq!(focused(), window.item(trade::MIN));
                assert_eq!(window_text(window.item(trade::MAX)), "20");
                assert!(
                    saved_ranges()? == saved_before,
                    "errors never save the brief"
                );
                label(window.item(trade::MAX), "");
                label(window.item(trade::MIN), "24");
                // Typing a valid bound shows it in the selected row at once, before any
                // Apply, and keeps the selection and the typed text.
                assert!(
                    row(0).contains(" ≥ 24 / any · Item property · "),
                    "{}",
                    row(0)
                );
                assert_eq!(unsafe { SendMessageW(stats, LB_GETCURSEL, 0, 0) }, 0);
                assert_eq!(window_text(window.item(trade::MIN)), "24");
                assert!(
                    trade_search::Book::load(Some(&trade_path))?.briefs[0].stats[0]
                        .ranges
                        .iter()
                        .all(|range| *range == trade_search::Range::default()),
                    "the row preview does not save the brief"
                );
                select_stat(6);
                assert_eq!(unsafe { SendMessageW(stats, LB_GETCURSEL, 0, 0) }, 6);
                assert!(
                    row(0).contains(" ≥ 24 / any · "),
                    "the staged bound stays listed"
                );
                select_stat(0);
                assert_eq!(window_text(window.item(trade::MIN)), "24");
                let roll = window.item(trade::ROLL);
                let select_roll = |index| unsafe {
                    SendMessageW(roll, CB_SETCURSEL, index, 0);
                    SendMessageW(
                        window.0,
                        WM_COMMAND,
                        usize::from(trade::ROLL) | ((CBN_SELCHANGE as usize) << 16),
                        roll as LPARAM,
                    );
                };
                select_roll(1);
                label(window.item(trade::MIN), "60");
                // Both drafted rolls are readable in one row without switching rolls.
                assert!(
                    row(0).contains(" ≥ 24 / ≥ 60 · Item property · "),
                    "{}",
                    row(0)
                );
                select_roll(0);
                assert!(row(0).contains(" ≥ 24 / ≥ 60 · "), "{}", row(0));
                assert_eq!(window_text(window.item(trade::MIN)), "24");
                select_roll(1);
                assert_eq!(window_text(window.item(trade::MIN)), "60");
                select_roll(0);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let dialog = slot.as_ref().unwrap();
                    let (directions, omitted_budget) = dialog.trade.manual_directions().unwrap();
                    assert!(omitted_budget);
                    assert!(directions.contains("Fixture League"));
                    assert!(
                        directions.contains(">= 24") || directions.contains("≥ 24"),
                        "{directions}"
                    );
                    assert!(!directions.contains("unfinished"));
                });
                window.click(trade::SAVE);
                let saved = trade_search::Book::load(Some(&trade_path))?;
                assert_eq!(saved.briefs[0].url, url);
                // The unfinished URL blocks this save, and the drafted bounds stay listed.
                assert_eq!(saved.briefs[0].stats[0].ranges[0].min, None);
                assert!(row(0).contains(" ≥ 24 / ≥ 60 · "), "{}", row(0));
                window.click(trade::LISTING_VIEW);
                let comparisons = window.item(trade::REPORT);
                assert!(window_text(comparisons).contains("Budget needs attention"));
                assert!(window_text(comparisons).contains("0 comparable out of 0 recorded"));
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .trade
                        .use_comparable(&fixture)
                })?;
                label(window.item(trade::OBS_PRICE), "99 Divine Orbs");
                label(window.item(trade::OBS_LEAGUE), "Wrong fixture league");
                label(window.item(trade::OBS_SOURCE), "Previous fixture listing");
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .trade
                        .use_comparable(&fixture)
                })?;
                assert!(window_text(window.item(trade::OBS_ITEM)).contains("Fixture"));
                assert!(window_text(window.item(trade::OBS_PRICE)).is_empty());
                assert_eq!(
                    window_text(window.item(trade::OBS_LEAGUE)),
                    "Fixture League"
                );
                assert!(window_text(window.item(trade::OBS_SOURCE)).is_empty());
                for (id, value) in [
                    (trade::OBS_PRICE, "4 Exalted Orbs"),
                    (trade::OBS_DATE, "2026-12-05"),
                    (
                        trade::OBS_SOURCE,
                        "Fixture listing with a longer source description",
                    ),
                ] {
                    label(window.item(id), value);
                }
                window.click(trade::ADD_LISTING);
                assert!(window_text(comparisons).contains("1 comparable out of 1 recorded"));
                assert!(window_text(comparisons).contains("2026-12-05"));
                assert!(window_text(comparisons).contains("≥ 24"));
                window.click(trade::BRIEF_VIEW);
                label(window.item(trade::URL), url);
                label(window.item(trade::BUDGET), "3 Exalted Orbs");
                window.click(trade::LISTING_VIEW);
                assert!(window_text(comparisons).contains("Above budget"));
                window.click(trade::BRIEF_VIEW);
                unsafe { SendMessageW(window.item(trade::SSF), BM_SETCHECK, 1, 0) };
                window.click(trade::SSF);
                assert!(!visible(window.item(trade::OPEN_TRADE)));
                window.click(trade::LISTING_VIEW);
                assert!(!visible(window.item(trade::PASTE_LISTING)));
                assert!(window_text(window.item(trade::REPORT)).contains("wanted item checklist"));
                assert_eq!(
                    window_text(window.item(trade::LISTING_VIEW)),
                    "SSF checklist"
                );
                window.click(trade::RETIRE);
                drop(window);

                let reopened = TestWindow(open_window()?);
                reopened.click(INSPECT_NAV);
                reopened.click(TOOL_TRADE_TAB);
                assert_eq!(
                    unsafe { SendMessageW(reopened.item(trade::SAVED), CB_GETCOUNT, 0, 0) },
                    1
                );
                reopened.click(trade::OPEN);
                assert_eq!(window_text(reopened.item(trade::RETIRE)), "Restore brief");
                assert_eq!(window_text(reopened.item(trade::URL)), url);
                // The saved bounds are readable in the reopened Wanted stats row.
                let reopened_row =
                    trade::list_text(reopened.item(trade::STATS), 0).unwrap_or_default();
                assert!(
                    reopened_row.contains(" ≥ 24 / ≥ 60 · Item property · "),
                    "{reopened_row}"
                );
                // Selected stat names the whole stat on its one visible line; the row
                // beside it carries requirement, bounds and source.
                let reopened_stats = reopened.item(trade::STATS);
                let stat_text = reopened.item(trade::STAT_TEXT);
                unsafe {
                    SendMessageW(reopened_stats, LB_SETCURSEL, 5, 0);
                    SendMessageW(
                        reopened.0,
                        WM_COMMAND,
                        usize::from(trade::STATS) | ((LBN_SELCHANGE as usize) << 16),
                        reopened_stats as LPARAM,
                    );
                }
                assert_eq!(
                    unsafe { SendMessageW(reopened_stats, LB_GETCURSEL, 0, 0) },
                    5
                );
                let selected_stat = window_text(stat_text);
                // The fixture's advanced copy reads "Adds 10(8-12) to 21(18-22) Lightning
                // Damage". The field shows the whole identity without the tier ranges.
                assert_eq!(selected_stat, "Adds 10 to 21 Lightning Damage");
                assert_eq!(
                    unsafe { SendMessageW(stat_text, EM_GETLINECOUNT, 0, 0) },
                    1,
                    "Selected stat wraps “{selected_stat}” at this DPI"
                );
                assert!(
                    trade::list_text(reopened_stats, 5)
                        .unwrap_or_default()
                        .starts_with("Required · Explicit · "),
                    "the row keeps the source the field no longer repeats"
                );
                // The rolled values stay in the Roll list, and the tier ranges stay in the
                // copied brief.
                let reopened_roll = reopened.item(trade::ROLL);
                assert_eq!(unsafe { SendMessageW(reopened_roll, CB_GETCOUNT, 0, 0) }, 2);
                DIALOG.with(|slot| {
                    let slot = slot.borrow();
                    let (directions, _) = slot.as_ref().unwrap().trade.manual_directions().unwrap();
                    assert!(
                        directions.contains("Adds 10(8-12) to 21(18-22) Lightning Damage"),
                        "{directions}"
                    );
                });
                assert!(!visible(reopened.item(trade::OPEN_TRADE)));
                reopened.click(trade::RETIRE);
                assert_eq!(window_text(reopened.item(trade::RETIRE)), "Retire brief");

                use crate::character_review::tests::FIXTURE as POB_FIXTURE;
                use review_controls as review;
                let ranger = path.with_file_name("fixture-ranger.xml");
                let monk = path.with_file_name("fixture-monk.xml");
                fs::write(&ranger, POB_FIXTURE)?;
                fs::write(
                    &monk,
                    POB_FIXTURE
                        .replace("Ranger", "Monk")
                        .replace("Fixture Bow", "Fixture Staff"),
                )?;
                reopened.click(REVIEW_NAV);
                assert_eq!(
                    unsafe {
                        windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                            reopened.item(review::REFRESH),
                        )
                    },
                    0
                );
                label(reopened.item(review::NAME), "Test_Ranger");
                assert_eq!(unsafe { IsWindowEnabled(reopened.item(review::BROWSE)) }, 0);
                assert_eq!(
                    unsafe { IsWindowEnabled(reopened.item(review::CONNECT)) },
                    0
                );
                reopened.click(review::USE_NAME);
                assert_ne!(unsafe { IsWindowEnabled(reopened.item(review::BROWSE)) }, 0);
                assert_ne!(
                    unsafe { IsWindowEnabled(reopened.item(review::CONNECT)) },
                    0
                );
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .review
                        .link(ranger.clone())
                })?;
                label(reopened.item(review::NAME), "Test_Monk");
                assert_eq!(unsafe { IsWindowEnabled(reopened.item(review::BROWSE)) }, 0);
                assert_eq!(
                    unsafe { IsWindowEnabled(reopened.item(review::REFRESH)) },
                    0
                );
                assert!(
                    window_text(reopened.item(review::AREA_LABEL))
                        .contains("Reviewing Test_Ranger")
                );
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let dialog = slot.as_mut().unwrap();
                    assert!(window_text(dialog.status).contains("Choose Use character"));
                    assert!(dialog.review.link(monk.clone()).is_err());
                });
                label(reopened.item(review::NAME), "Test_Ranger");
                assert_ne!(
                    unsafe { IsWindowEnabled(reopened.item(review::REFRESH)) },
                    0
                );
                let active = |name: &str, level| TrackingStatus {
                    state: Status::Attached,
                    log: None,
                    zone: Some("Fixture Coast".into()),
                    area_level: Some(level),
                    area_is_town: false,
                    character: Some(name.into()),
                    character_level: Some(24),
                    following: Some(true),
                    objectives_locked: Some(true),
                    reward_history: None,
                    town: None,
                    pace: None,
                    timer: None,
                };
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .review
                        .update_tracking(Some(active("Test_Ranger", 35)))
                });
                let read_review = || window_text(reopened.item(review::REPORT));
                assert!(window_text(reopened.item(review::AREA_LABEL)).contains("Area level 35"));
                reopened.click(review::DAMAGE);
                assert!(read_review().contains("Fixture Bow"));
                assert!(read_review().contains("area is 11 levels above"));
                assert!(!read_review().contains("Cold resistance is"));
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let mut town = active("Test_Ranger", 35);
                    town.area_is_town = true;
                    slot.as_mut().unwrap().review.update_tracking(Some(town));
                });
                assert!(
                    window_text(reopened.item(review::AREA_LABEL))
                        .contains("Town · Logged area level 35")
                );
                assert!(!read_review().contains("levels above"));
                reopened.click(review::SURVIVAL);
                assert!(read_review().contains("Cold resistance is 12%"));
                assert!(!read_review().contains("Compare the next usable gem level"));
                DIALOG.with(|slot| {
                    let mut slot = slot.borrow_mut();
                    let review = &mut slot.as_mut().unwrap().review;
                    review.update_tracking(Some(active("Test_Monk", 42)));
                    assert!(!read_review().contains("Fixture Bow"));
                    review.link(monk.clone())
                })?;
                assert!(read_review().contains("Fixture Staff"));
                assert!(window_text(reopened.item(review::AREA_LABEL)).contains("Area level 42"));
                DIALOG.with(|slot| {
                    slot.borrow_mut()
                        .as_mut()
                        .unwrap()
                        .review
                        .update_tracking(Some(active("Test_Ranger", 35)))
                });
                assert!(read_review().contains("Fixture Bow"));
                assert!(!read_review().contains("Fixture Staff"));
                fs::write(&ranger, "<invalid-save")?;
                reopened.click(review::REFRESH);
                let stale = read_review();
                assert!(stale.starts_with("Showing the last readable PoB2 save."));
                assert!(stale.contains("Fixture Bow"));
                assert!(stale.contains("Browse for XML"));
                fs::write(
                    &ranger,
                    POB_FIXTURE.replace("Fixture Bow", "Updated Fixture Bow"),
                )?;
                reopened.click(review::REFRESH);
                assert!(read_review().contains("Updated Fixture Bow"));
                assert!(!read_review().contains("last readable"));
                fs::remove_file(ranger)?;
                fs::remove_file(monk)?;
                drop(reopened);

                let full = TestWindow(
                    open(
                        Some(path.with_file_name("rewards.full-release._.json")),
                        false,
                        0,
                        false,
                        Section::Rewards,
                        PathBuf::new(),
                        None,
                    )?
                    .expect("Full Release checklist opened"),
                );
                assert_eq!(
                    unsafe { SendMessageW(full.item(SECTION), CB_GETCOUNT, 0, 0) },
                    6
                );
                assert!(window_text(full.item(CHARACTER)).is_empty());
                assert!(!full.checked(1));
                drop(full);

                let mut observed = Observations::default();
                observed.record(
                    "Preview_Ranger",
                    crate::reward_log::BEIRA_EFFECT,
                    Some("G1_2"),
                );
                let preview = TestWindow(
                    open(
                        None,
                        false,
                        0,
                        false,
                        Section::Rewards,
                        PathBuf::new(),
                        Some(("Preview_Ranger", &observed)),
                    )?
                    .expect("preview checklist opened"),
                );
                assert_eq!(window_text(preview.item(CHARACTER)), "Preview_Ranger");
                assert!(preview.checked(0));
                assert_eq!(preview_unconfirmed(&observed, "Preview_Ranger", 0), Some(4));
                preview.click(FIRST_ROW + 1);
                assert_eq!(preview_unconfirmed(&observed, "Preview_Ranger", 0), Some(3));
            }
            "cleanup" => {
                use cleanup_controls::{
                    ACT, ALTERNATIVE, BACK, BENEFIT, CANCEL, CLAIM, OPEN, PAUSE, PIN, REPORT, TRIP,
                };
                window.choose("Fixture_Endgame");
                window.click(OPEN);
                window.select(ACT, 1);
                window.select(BENEFIT, 1);
                assert_eq!(
                    window_text(window.item(TRIP)),
                    "Hunting Grounds and Freythorn"
                );
                assert!(window_text(window.item(REPORT)).contains("Unlock status unknown"));
                window.select(BENEFIT, 0);
                window.select(TRIP, 1);
                window.click(ALTERNATIVE);
                assert!(window_text(window.item(REPORT)).contains("Alternate start"));
                window.click(PIN);
                assert!(window_text(window.item(REPORT)).contains("Pinned"));
                window.click(PAUSE);
                assert!(window_text(window.item(REPORT)).contains("Deferred"));
                window.click(BACK);
                window.choose("Test_Monk");
                window.click(OPEN);
                assert!(!window_text(window.item(TRIP)).contains("Saved trip"));
                window.click(BACK);
                window.choose("Fixture_Endgame");
                window.click(OPEN);
                assert!(window_text(window.item(REPORT)).contains("Deferred"));
                window.click(PAUSE);
                window.click(CLAIM);
                let report = window_text(window.item(REPORT));
                assert!(report.contains("Crowbell · Recorded"));
                assert!(report.contains("King in the Mists · Next stop"));
                window.click(CLAIM);
                assert!(window_text(window.item(REPORT)).contains("Trip complete"));
                window.click(CANCEL);
                window.click(BACK);
                assert!(window.checked(1) && window.checked(2));
                assert!(
                    crate::reward_cleanup::Plans::load(&path)?
                        .get("Fixture_Endgame")
                        .is_none()
                );
            }
            "route-preferences" => {
                use route_controls::{PRESET, RESTORE, REVEAL, SPOILERS};

                window.choose("Fixture_Endgame");
                window.click(ROUTE_NAV);
                window.select(PRESET, 0);
                window.click(SPOILERS);
                let profiles = crate::route_preferences::Profiles::load(Some(&path))?;
                let options = profiles.options("fixture_endgame");
                assert_eq!(options.preset, crate::route_preferences::Preset::Story);
                assert!(options.spoiler_light);
                assert!(!profiles.options("test_monk").spoiler_light);
                window.click(REWARDS_NAV);
                assert!(window_text(window.item(FIRST_ROW)).is_empty());
                assert_ne!(
                    unsafe { GetWindowLongW(window.item(REVEAL), GWL_STYLE) as u32 & WS_VISIBLE },
                    0
                );
                window.click(REVEAL);
                assert!(window_text(window.item(FIRST_ROW)).contains("Beira"));
                window.click(TOWN_NAV);
                assert_eq!(
                    unsafe {
                        GetWindowLongW(window.item(town_controls::REPORT), GWL_STYLE) as u32
                            & WS_VISIBLE
                    },
                    0
                );
                window.click(REWARDS_NAV);
                assert!(window_text(window.item(FIRST_ROW)).is_empty());
                window.choose("Test_Monk");
                assert!(window_text(window.item(FIRST_ROW)).contains("Beira"));
                window.choose("Fixture_Endgame");
                crate::route_preferences::Profiles::edit(&path, "Fixture_Endgame", |options| {
                    options.deferred.insert("beira-cold-resistance".into());
                })?;
                window.click(ROUTE_NAV);
                assert_ne!(unsafe { IsWindowEnabled(window.item(RESTORE)) }, 0);
                window.click(RESTORE);
                assert!(
                    crate::route_preferences::Profiles::load(Some(&path))?
                        .options("Fixture_Endgame")
                        .deferred
                        .is_empty()
                );
            }
            "ascendancy" => {
                use ascendancy_controls::{
                    ADVANCE, CORRECT, DEFER, FAIL, LATER_TIERS, REPORT, TOTAL, TRIAL,
                };
                let progress = path.with_file_name("progress.json");
                let saved = |name| crate::ascendancy::load(&progress, name);
                window.click(ASCENDANCY_NAV);
                window.choose("Fixture_Trial_Ranger");
                assert!(window_text(window.item(REPORT)).contains("Choose a trial"));
                assert_eq!(unsafe { IsWindowEnabled(window.item(ADVANCE)) }, 0);
                window.select(TRIAL, 1);
                window.select(TOTAL, 1);
                window.click(CORRECT);
                window.click(ADVANCE);
                assert_eq!(
                    saved("Fixture_Trial_Ranger")?.stage(),
                    crate::ascendancy::Stage::Token
                );
                window.click(ADVANCE);
                assert_eq!(saved("Fixture_Trial_Ranger")?.points, Some(0));
                window.click(ADVANCE);
                assert_eq!(saved("Fixture_Trial_Ranger")?.points, Some(0));
                window.click(FAIL);
                window.click(DEFER);
                assert!(window_text(window.item(REPORT)).contains("waypoint"));
                assert_eq!(unsafe { IsWindowEnabled(window.item(ADVANCE)) }, 0);
                window.click(DEFER);
                assert!(window_text(window.item(REPORT)).contains("ask Balbala"));
                window.click(ADVANCE);
                window.click(ADVANCE);
                window.select(TOTAL, 2);
                window.click(ADVANCE);
                assert_eq!(saved("fixture_trial_ranger")?.points, Some(2));
                window.click(LATER_TIERS);
                assert!(window_text(window.item(REPORT)).contains("Points 7–8"));
                window.click(LATER_TIERS);
                assert!(!window_text(window.item(REPORT)).contains("Points 7–8"));
                window.select(TRIAL, 2);
                assert!(window_text(window.item(REPORT)).contains("Xyclucian"));

                window.choose("Fixture_Trial_Monk");
                window.select(TRIAL, 2);
                window.click(ADVANCE);
                window.click(ADVANCE);
                window.select(TOTAL, 2);
                window.click(ADVANCE);
                assert_eq!(saved("Fixture_Trial_Monk")?.points, Some(2));
                assert_eq!(
                    saved("Fixture_Trial_Ranger")?.stage(),
                    crate::ascendancy::Stage::Seeking
                );
            }
            "restore-ascendancy" => {
                use ascendancy_controls::{CORRECT, REPORT, TOTAL, TRIAL};
                let progress = path.with_file_name("progress.json");
                window.click(ASCENDANCY_NAV);
                assert!(window_text(window.item(REPORT)).contains("Claim recorded"));
                window.choose("Fixture_Trial_Ranger");
                assert!(window_text(window.item(REPORT)).contains("Looking for token"));
                window.select(TRIAL, 1);
                assert!(window_text(window.item(REPORT)).contains("Claim recorded"));
                window.select(TOTAL, 1);
                window.click(CORRECT);
                assert!(window_text(window.item(REPORT)).contains("Looking for token"));
                assert_eq!(
                    crate::ascendancy::load(&progress, "Fixture_Trial_Ranger")?.points,
                    Some(0)
                );
                assert_eq!(
                    crate::ascendancy::load(&progress, "Fixture_Trial_Monk")?.points,
                    Some(2)
                );
            }
            "campaign-browser" => {
                use campaign_controls::{CURRENT, DETAIL, QUERY, RECAP, RESULTS, REVEAL};
                let progress_path = path.with_file_name("progress.json");
                let mut progress = Progress::current();
                let state =
                    progress.route_state_mut(&crate::guide_progress::RouteIdentity::bundled());
                state.area = "deshar".into();
                state
                    .completed
                    .entry("fixture_browser".into())
                    .or_default()
                    .insert("deshar-final-letter".into());
                state.sessions.insert(
                    "fixture_browser".into(),
                    crate::guide_progress::SessionProgress {
                        area: "deshar".into(),
                        recent: vec!["deshar-final-letter".into()],
                        ..Default::default()
                    },
                );
                storage::write(&progress_path, &progress)?;
                let saved = fs::read(&progress_path)?;
                window.choose("Fixture_Browser");
                window.click(CAMPAIGN_NAV);
                assert!(
                    window_text(window.item(DETAIL)).contains("Saved objective · Act 2 · Deshar")
                );
                for query in ["Final Letter", "Shambrin", "Tradition's Toll"] {
                    label(window.item(QUERY), query);
                    assert!(
                        window_text(window.item(DETAIL)).contains("Shambrin at the Ardura Caravan")
                    );
                }
                window.click(RECAP);
                let summary = window_text(window.item(DETAIL));
                assert!(summary.contains("Last confirmed"));
                assert!(summary.contains("Next destination · Ardura Caravan"));
                assert!(
                    summary.contains("Pending town errand · Give the Final Letter to Shambrin")
                );
                window.click(CURRENT);
                assert!(
                    window_text(window.item(DETAIL)).contains("Saved objective · Act 2 · Deshar")
                );
                assert_eq!(fs::read(&progress_path)?, saved);

                crate::route_preferences::Profiles::edit(
                    &progress_path,
                    "Fixture_Browser",
                    |options| {
                        options.spoiler_light = true;
                    },
                )?;
                window.click(REWARDS_NAV);
                window.click(CAMPAIGN_NAV);
                assert_eq!(
                    unsafe { SendMessageW(window.item(RESULTS), LB_GETCOUNT, 0, 0) },
                    0
                );
                window.click(REVEAL);
                label(window.item(QUERY), "Final Letter");
                assert_ne!(
                    unsafe { SendMessageW(window.item(RESULTS), LB_GETCOUNT, 0, 0) },
                    0
                );
            }
            "layout" => {
                let _dpi = PerMonitorDpi::enter();
                for (dpi, left) in [(96, 0), (144, 0), (192, -1080)] {
                    let suggested = box_at(left, 40, left + 852, 720);
                    unsafe {
                        SendMessageW(
                            window.0,
                            WM_DPICHANGED,
                            dpi,
                            &suggested as *const RECT as LPARAM,
                        );
                    }
                    for section in [
                        Section::Rewards,
                        Section::Overlay,
                        Section::Build,
                        Section::Progress,
                        Section::Edition,
                        Section::Craft,
                        Section::Inspect,
                        Section::Compare,
                        Section::Choices,
                        Section::Waystone,
                        Section::Filter,
                        Section::Spirit,
                        Section::Tools,
                        Section::Trade,
                        Section::Review,
                        Section::Town,
                        Section::Cleanup,
                        Section::Route,
                        Section::Ascendancy,
                        Section::Campaign,
                        Section::Pace,
                        Section::Timer,
                        Section::GuideUpdates,
                        Section::Profiles,
                        Section::Currency,
                        Section::FilterProtection,
                        Section::CraftEligibility,
                        Section::CraftProject,
                    ] {
                        unsafe { SendMessageW(window.0, REVEAL_PAGE, section as usize, 0) };
                        DIALOG.with(|slot| {
                            let state = slot.borrow();
                            let dialog = state.as_ref().unwrap();
                            let first = dialog.focus_field();
                            unsafe {
                                let mut client = RECT::default();
                                GetClientRect(window.0, &mut client);
                                assert_ne!(
                                    GetWindowLongW(first, GWL_STYLE) as u32 & WS_VISIBLE,
                                    0,
                                    "the first control on section {} must be visible at {dpi} DPI",
                                    section as usize
                                );
                                assert_ne!(GetNextDlgTabItem(window.0, first, 0), first);
                                if section == Section::Overlay {
                                    for (from, to) in [(BACKDROP, OPACITY), (OPACITY, COMPACT_HUD), (COMPACT_HUD, PIN)] {
                                        assert_eq!(
                                            GetNextDlgTabItem(window.0, window.item(from), 0),
                                            window.item(to),
                                            "Appearance tab order changed at {dpi} DPI"
                                        );
                                    }
                                    let mut visibility = RECT::default();
                                    let mut reset = RECT::default();
                                    let mut timer = RECT::default();
                                    let mut compact = RECT::default();
                                    GetWindowRect(window.item(timer_controls::OPEN), &mut timer);
                                    GetWindowRect(window.item(COMPACT_HUD), &mut compact);
                                    assert!(timer.bottom <= compact.top, "Run Timer overlaps the appearance controls at {dpi} DPI");
                                    GetWindowRect(window.item(PIN), &mut visibility);
                                    GetWindowRect(window.item(RESET_HUD_POSITION), &mut reset);
                                    let lower = window.item(LOWER_HUD_POSITION);
                                    let mut lower_bounds = RECT::default();
                                    let mut tracking = RECT::default();
                                    GetWindowRect(lower, &mut lower_bounds);
                                    GetWindowRect(window.item(TRACKING_LOG), &mut tracking);
                                    let top_left = window.item(TOP_LEFT_HUD_POSITION);
                                    let mut top_left_bounds = RECT::default();
                                    GetWindowRect(top_left, &mut top_left_bounds);
                                    // Reading order: Reset, then the placement row from left to right.
                                    assert_eq!(GetNextDlgTabItem(window.0, window.item(RESET_HUD_POSITION), 0), top_left);
                                    assert_eq!(GetNextDlgTabItem(window.0, top_left, 0), lower);
                                    assert!(reset.bottom <= lower_bounds.top && lower_bounds.bottom <= tracking.top);
                                    assert!(
                                        reset.bottom <= top_left_bounds.top
                                            && top_left_bounds.right <= lower_bounds.left
                                            && top_left_bounds.bottom <= tracking.top,
                                        "Top-left HUD position overlaps its neighbours at {dpi} DPI"
                                    );
                                    assert!(
                                        visibility.right <= reset.left,
                                        "Reset HUD position overlaps the focus checkbox at {dpi} DPI"
                                    );
                                    use windows_sys::Win32::Graphics::Gdi::{
                                        GetDC, GetTextExtentPoint32W, ReleaseDC, SelectObject,
                                    };
                                    let lock = window.item(TRACKING_LOCK);
                                    let mut bounds = RECT::default();
                                    assert_ne!(GetClientRect(lock, &mut bounds), 0);
                                    let dc = GetDC(lock);
                                    assert!(!dc.is_null());
                                    let font = SendMessageW(lock, WM_GETFONT, 0, 0);
                                    let previous = SelectObject(dc, font as _);
                                    assert_eq!(window_text(lock), "Lock HUD · padlock only");
                                    let text = wide(&window_text(lock));
                                    let mut measured = windows_sys::Win32::Foundation::SIZE::default();
                                    let result = GetTextExtentPoint32W(
                                        dc,
                                        text.as_ptr(),
                                        (text.len() - 1) as i32,
                                        &mut measured,
                                    );
                                    SelectObject(dc, previous);
                                    ReleaseDC(lock, dc);
                                    assert_ne!(result, 0);
                                    let checkbox_space = 20 * dpi as i32 / 96;
                                    assert!(
                                        bounds.right - bounds.left >= measured.cx + checkbox_space
                                            && bounds.bottom - bounds.top >= measured.cy,
                                        "Lock HUD text clipped at {dpi} DPI"
                                    );
                                }
                                if section == Section::Build {
                                    for (from, to) in [
                                        (BUILD_SOURCE, BROWSE_BUILD),
                                        (BROWSE_BUILD, OPEN_POB),
                                        (BUILD_CHARACTER, BUILD_LEVEL),
                                    ] {
                                        assert_eq!(
                                            GetNextDlgTabItem(window.0, window.item(from), 0),
                                            window.item(to),
                                            "unexpected Build Guidance tab order at {dpi} DPI"
                                        );
                                    }
                                    let mut connect = RECT::default();
                                    let mut details = RECT::default();
                                    let mut export = RECT::default();
                                    GetWindowRect(window.item(LINK_BUILD), &mut connect);
                                    GetWindowRect(window.item(BUILD_CHARACTER), &mut details);
                                    GetWindowRect(window.item(EXPORT_PLANNER), &mut export);
                                    assert!(
                                        connect.bottom < details.top && details.bottom < export.top,
                                        "Build Guidance source and planner controls overlap at {dpi} DPI"
                                    );
                                }
                                if section == Section::Waystone {
                                    use waystone_controls::{CHECK, EDIT_RULES, PROFILE_NAME, SELECT_PROFILE};
                                    for (from, to) in [(SELECT_PROFILE, PROFILE_NAME), (PROFILE_NAME, EDIT_RULES), (EDIT_RULES, CHECK)] {
                                        assert_eq!(GetNextDlgTabItem(window.0, window.item(from), 0), window.item(to), "unexpected Waystone Check tab order at {dpi} DPI");
                                    }
                                }
                                if section == Section::Compare {
                                    use gear_controls::{
                                        BASELINE, CANDIDATE, COMPARE_PANE, COMPARE_ROLE,
                                        COMPARE_SET, FIRST_TOTAL,
                                    };
                                    for (from, to) in [
                                        (COMPARE_ROLE, COMPARE_SET),
                                        (BASELINE, CANDIDATE),
                                        (COMPARE_PANE, FIRST_TOTAL),
                                    ] {
                                        assert_eq!(
                                            GetNextDlgTabItem(window.0, window.item(from), 0),
                                            window.item(to),
                                            "unexpected Compare Gear tab order at {dpi} DPI"
                                        );
                                    }
                                    use windows_sys::Win32::Graphics::Gdi::{
                                        GetDC, GetTextExtentPoint32W, GetTextMetricsW, ReleaseDC,
                                        SelectObject, TEXTMETRICW,
                                    };
                                    use windows_sys::Win32::UI::Controls::{COMBOBOXINFO, GetComboBoxInfo};
                                    for (id, titles) in [
                                        (COMPARE_SET, crate::gear_compare::SETS.as_slice()),
                                        (gear_controls::COMPARE_SLOT, crate::gear_compare::SLOTS.as_slice()),
                                    ] {
                                        let combo = window.item(id);
                                        let mut info = COMBOBOXINFO {
                                            cbSize: size_of::<COMBOBOXINFO>() as u32,
                                            ..Default::default()
                                        };
                                        assert_ne!(GetComboBoxInfo(combo, &mut info), 0);
                                        let dc = GetDC(combo);
                                        assert!(!dc.is_null());
                                        let font = SendMessageW(combo, WM_GETFONT, 0, 0);
                                        let previous = SelectObject(dc, font as _);
                                        for title in titles {
                                            let text = wide(title);
                                            let mut extent = windows_sys::Win32::Foundation::SIZE::default();
                                            assert_ne!(GetTextExtentPoint32W(dc, text.as_ptr(), (text.len() - 1) as i32, &mut extent), 0);
                                            assert!(extent.cx <= info.rcItem.right - info.rcItem.left - 4, "{title} needs {} px at {dpi} DPI; only {} px available", extent.cx, info.rcItem.right - info.rcItem.left - 4);
                                        }
                                        SelectObject(dc, previous);
                                        ReleaseDC(combo, dc);
                                    }
                                    for label in dialog.compare.total_labels() {
                                        let mut bounds = RECT::default();
                                        GetClientRect(label, &mut bounds);
                                        let dc = GetDC(label);
                                        assert!(!dc.is_null());
                                        let font = SendMessageW(label, WM_GETFONT, 0, 0);
                                        let previous = SelectObject(dc, font as _);
                                        let mut metrics = TEXTMETRICW::default();
                                        let measured = GetTextMetricsW(dc, &mut metrics);
                                        SelectObject(dc, previous);
                                        ReleaseDC(label, dc);
                                        assert_ne!(measured, 0);
                                        assert!(
                                            bounds.bottom >= metrics.tmHeight,
                                            "{} label clipped at {dpi} DPI: {}px field, {}px font",
                                            window_text(label),
                                            bounds.bottom,
                                            metrics.tmHeight
                                        );
                                    }
                                }
                                let mut child = GetWindow(window.0, GW_CHILD);
                                while !child.is_null() {
                                    let style = GetWindowLongW(child, GWL_STYLE) as u32;
                                    if style & (WS_VISIBLE | WS_TABSTOP) == WS_VISIBLE | WS_TABSTOP
                                    {
                                        let mut bounds = RECT::default();
                                        GetWindowRect(child, &mut bounds);
                                        windows_sys::Win32::Graphics::Gdi::MapWindowPoints(
                                            null_mut(),
                                            window.0,
                                            (&mut bounds as *mut RECT).cast(),
                                            2,
                                        );
                                        assert!(
                                            bounds.left >= 0
                                                && bounds.right <= client.right
                                                && bounds.top >= 0
                                                && bounds.bottom <= client.bottom,
                                            "control {} on section {} is clipped at {dpi} DPI",
                                            GetDlgCtrlID(child),
                                            section as usize
                                        );
                                    }
                                    child = GetWindow(child, GW_HWNDNEXT);
                                }
                            }
                        });
                    }
                }
            }
            _ => panic!("unknown phase {phase}"),
        }
        Ok(())
    }
}
