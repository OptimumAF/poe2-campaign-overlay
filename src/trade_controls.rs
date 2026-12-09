use windows_sys::Win32::UI::Shell::ShellExecuteW;

use super::*;
use crate::trade_search::{
    self, Book, Brief, FACT_LIMIT, ItemFacts, Listing, Origin, Price, Range,
};
use windows_sys::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_NOPREFIX};

pub(super) const BRIEF_VIEW: u16 = 280;
pub(super) const LISTING_VIEW: u16 = 281;
pub(super) const SAVED: u16 = 282;
pub(super) const OPEN: u16 = 283;
const NEW: u16 = 284;
const PASTE: u16 = 285;
pub(super) const USE_INSPECTED: u16 = 286;
pub(super) const SAVE: u16 = 287;
pub(super) const RETIRE: u16 = 288;
pub(super) const NAME: u16 = 289;
const CLASS: u16 = 290;
const BASE: u16 = 291;
pub(super) const LEAGUE: u16 = 292;
pub(super) const BUDGET: u16 = 293;
pub(super) const SSF: u16 = 294;
pub(super) const URL: u16 = 295;
pub(super) const OPEN_TRADE: u16 = 296;
pub(super) const STATS: u16 = 297;
pub(super) const STAT_TEXT: u16 = 298;
pub(super) const REQUIRED: u16 = 299;
pub(super) const ROLL: u16 = 300;
pub(super) const MIN: u16 = 301;
pub(super) const MAX: u16 = 302;
pub(super) const APPLY: u16 = 303;
const UNDO: u16 = 304;
const ORIGIN: u16 = 305;
const STAT_ENTRY: u16 = 306;
const ADD_STAT: u16 = 307;
const COPY_BRIEF: u16 = 308;
pub(super) const PASTE_LISTING: u16 = 309;
pub(super) const OBS_ITEM: u16 = 310;
pub(super) const OBS_PRICE: u16 = 311;
pub(super) const OBS_LEAGUE: u16 = 312;
pub(super) const OBS_DATE: u16 = 313;
pub(super) const OBS_SOURCE: u16 = 314;
pub(super) const ADD_LISTING: u16 = 315;
pub(super) const REPORT: u16 = 316;
const SSF_REPORT: u16 = 317;
const REPORT_CONTEXT: u16 = 318;

/// Text of one list box row, or `None` for an index outside the list.
pub(super) fn list_text(list: HWND, index: usize) -> Option<String> {
    let length = unsafe { SendMessageW(list, LB_GETTEXTLEN, index, 0) };
    let length = usize::try_from(length).ok()?;
    let mut buffer = vec![0u16; length + 1];
    let copied = unsafe { SendMessageW(list, LB_GETTEXT, index, buffer.as_mut_ptr() as LPARAM) };
    let copied = usize::try_from(copied).ok()?;
    Some(String::from_utf16_lossy(&buffer[..copied.min(length)]))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Common,
    Brief,
    Trade,
    Listings,
    ListingsHeader,
    Prices,
    SsfReport,
}

pub(super) struct TradeControls {
    window: HWND,
    path: Option<PathBuf>,
    prefs: Book,
    draft: Brief,
    stat_editor: Option<(usize, Option<usize>)>,
    loaded: bool,
    dirty: bool,
    source: Option<Arc<ItemSnapshot>>,
    listing: Option<ItemFacts>,
    controls: Vec<(HWND, View)>,
    view: View,
    pub(super) status: String,
}

impl TradeControls {
    pub(super) fn new(window: HWND, path: Option<PathBuf>) -> io::Result<Self> {
        let mut controls = Vec::new();
        let mut create = |class, text, bounds, id, style, view| {
            let hwnd = control(window, class, text, bounds, id, style)?;
            controls.push((hwnd, view));
            Ok::<_, io::Error>(hwnd)
        };
        for (id, text, x, y, width, view) in [
            (BRIEF_VIEW, "Search brief", 222, 148, 112, View::Common),
            (LISTING_VIEW, "Comparables", 341, 148, 115, View::Common),
            (OPEN, "Open", 747, 148, 70, View::Common),
            (NEW, "New brief", 222, 185, 100, View::Common),
            (PASTE, "Paste rare item", 329, 185, 119, View::Common),
            (
                USE_INSPECTED,
                "Use inspected item",
                455,
                185,
                146,
                View::Common,
            ),
            (SAVE, "Save brief", 608, 185, 98, View::Common),
            (RETIRE, "Retire brief", 713, 185, 104, View::Common),
            (OPEN_TRADE, "Open trade site", 705, 333, 112, View::Trade),
            (APPLY, "Apply stat", 548, 484, 132, View::Brief),
            (UNDO, "Undo change", 687, 484, 130, View::Brief),
            (ADD_STAT, "Add stat", 734, 528, 83, View::Brief),
            (COPY_BRIEF, "Copy brief", 222, 561, 112, View::Brief),
            (
                PASTE_LISTING,
                "Paste comparable",
                222,
                261,
                235,
                View::Prices,
            ),
            (
                ADD_LISTING,
                "Record comparable",
                222,
                542,
                235,
                View::Prices,
            ),
        ] {
            create(
                w!("BUTTON"),
                text,
                (x, y, width, 29),
                id,
                WS_TABSTOP | BS_OWNERDRAW as u32,
                view,
            )?;
        }
        for (id, x, y, width, view, cue, limit) in [
            (NAME, 222, 245, 206, View::Brief, "Brief name", FACT_LIMIT),
            (CLASS, 435, 245, 163, View::Brief, "Item class", FACT_LIMIT),
            (BASE, 605, 245, 212, View::Brief, "Item base", FACT_LIMIT),
            (LEAGUE, 222, 290, 211, View::Brief, "League", FACT_LIMIT),
            (BUDGET, 440, 290, 203, View::Trade, "4 Exalted Orbs", 80),
            (
                URL,
                222,
                333,
                476,
                View::Trade,
                "Saved official search URL (optional)",
                512,
            ),
            (MIN, 548, 456, 131, View::Brief, "Minimum", 20),
            (MAX, 686, 456, 131, View::Brief, "Maximum", 20),
            (
                STAT_ENTRY,
                369,
                529,
                358,
                View::Brief,
                "Wanted stat (use # for a roll)",
                240,
            ),
            (OBS_PRICE, 222, 352, 235, View::Prices, "4 Exalted Orbs", 80),
            (
                OBS_LEAGUE,
                222,
                396,
                235,
                View::Prices,
                "Listing league",
                FACT_LIMIT,
            ),
            (OBS_DATE, 222, 440, 235, View::Prices, "YYYY-MM-DD", 10),
            (
                OBS_SOURCE,
                222,
                484,
                235,
                View::Prices,
                "Where you saw the listing",
                300,
            ),
        ] {
            let field = create(
                w!("EDIT"),
                "",
                (x, y, width, 26),
                id,
                WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
                view,
            )?;
            unsafe {
                SendMessageW(field, EM_SETLIMITTEXT, limit, 0);
                SendMessageW(field, 0x1501, 1, wide(cue).as_ptr() as LPARAM);
            }
        }
        for (id, title, bounds, view) in [
            (SSF, "Solo Self-Found", (650, 287, 167, 28), View::Brief),
            (REQUIRED, "Required", (548, 414, 106, 24), View::Brief),
        ] {
            create(
                w!("BUTTON"),
                title,
                bounds,
                id,
                WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                view,
            )?;
        }
        for (id, bounds, view) in [
            (SAVED, (463, 150, 277, 220), View::Common),
            (ROLL, (695, 415, 122, 160), View::Brief),
            (ORIGIN, (222, 529, 140, 162), View::Brief),
        ] {
            create(
                w!("COMBOBOX"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                view,
            )?;
        }
        create(
            w!("LISTBOX"),
            "",
            (222, 378, 315, 130),
            STATS,
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOTIFY as u32,
            View::Brief,
        )?;
        for (id, bounds, view) in [
            (STAT_TEXT, (548, 378, 269, 34), View::Brief),
            (REPORT, (468, 261, 349, 317), View::Listings),
            (SSF_REPORT, (222, 261, 595, 317), View::SsfReport),
        ] {
            create(
                w!("EDIT"),
                "",
                bounds,
                id,
                WS_TABSTOP | WS_BORDER | WS_VSCROLL | (ES_READONLY | ES_MULTILINE) as u32,
                view,
            )?;
        }
        for (text, bounds, view) in [
            ("Name", (222, 225, 200, 19), View::Brief),
            ("Class", (435, 225, 158, 19), View::Brief),
            ("Base", (605, 225, 210, 19), View::Brief),
            ("League", (222, 272, 205, 18), View::Brief),
            (
                "Official PoE 2 search URL · optional",
                (222, 316, 360, 17),
                View::Trade,
            ),
            ("Wanted stats", (222, 360, 300, 17), View::Brief),
            ("Selected stat", (548, 360, 269, 17), View::Brief),
            ("Roll", (660, 417, 35, 17), View::Brief),
            ("Minimum roll", (548, 438, 131, 17), View::Brief),
            ("Maximum roll", (686, 438, 131, 17), View::Brief),
            ("Stat source", (222, 512, 140, 17), View::Brief),
            (
                "New wanted stat · use # for a roll",
                (369, 512, 360, 17),
                View::Brief,
            ),
            (
                "Budget · amount and currency",
                (440, 272, 205, 18),
                View::Trade,
            ),
            (
                "Asking price · amount and currency",
                (222, 331, 236, 19),
                View::Prices,
            ),
            ("League as listed", (222, 375, 236, 19), View::Prices),
            ("Date seen", (222, 419, 236, 19), View::Prices),
            (
                "Copy your requirements for official trade or your SSF checklist.",
                (344, 568, 473, 19),
                View::Brief,
            ),
            (
                "Source · link or description",
                (222, 463, 236, 19),
                View::Prices,
            ),
        ] {
            create(w!("STATIC"), text, bounds, 0, 0, view)?;
        }
        create(
            w!("STATIC"),
            "",
            (222, 297, 235, 33),
            OBS_ITEM,
            0,
            View::Prices,
        )?;
        create(
            w!("STATIC"),
            "",
            (222, 229, 595, 23),
            REPORT_CONTEXT,
            SS_ENDELLIPSIS | SS_NOPREFIX,
            View::ListingsHeader,
        )?;
        let mut result = Self {
            window,
            path,
            prefs: Book::default(),
            draft: Brief::default(),
            stat_editor: None,
            loaded: false,
            dirty: false,
            source: None,
            listing: None,
            controls,
            view: View::Brief,
            status: "Paste a rare item or enter a class, base and wanted stats.".into(),
        };
        for origin in Origin::ALL {
            combo_add(result.field(ORIGIN), origin.label());
        }
        result.set_index(ORIGIN, 0);
        result.render_fields();
        result.order_fields();
        Ok(result)
    }

    fn order_fields(&self) {
        for id in [
            BRIEF_VIEW,
            LISTING_VIEW,
            SAVED,
            OPEN,
            NEW,
            PASTE,
            USE_INSPECTED,
            SAVE,
            RETIRE,
            NAME,
            CLASS,
            BASE,
            LEAGUE,
            BUDGET,
            SSF,
            URL,
            OPEN_TRADE,
            STATS,
            STAT_TEXT,
            REQUIRED,
            ROLL,
            MIN,
            MAX,
            APPLY,
            UNDO,
            ORIGIN,
            STAT_ENTRY,
            ADD_STAT,
            COPY_BRIEF,
            PASTE_LISTING,
            OBS_PRICE,
            OBS_LEAGUE,
            OBS_DATE,
            OBS_SOURCE,
            ADD_LISTING,
            REPORT,
            SSF_REPORT,
        ] {
            unsafe {
                SetWindowPos(
                    self.field(id),
                    HWND_BOTTOM,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub(super) fn enter(&mut self) {
        if self.loaded {
            return;
        }
        if let Err(error) = self.reload_book() {
            self.status = format!("Could not read saved briefs. {error}");
            return;
        }
        self.loaded = true;
        if let Some(profile) = self
            .path
            .as_deref()
            .and_then(std::path::Path::parent)
            .and_then(|root| EditionConfig::load(root).ok())
            .and_then(|config| config.active)
        {
            self.draft.league = profile.league;
        }
        self.render_fields();
    }

    pub(super) fn first(&self) -> HWND {
        self.field(match self.view {
            View::Brief => NAME,
            _ if self.is_ssf() => SSF_REPORT,
            _ => PASTE_LISTING,
        })
    }

    pub(super) fn source(&self) -> Option<Arc<ItemSnapshot>> {
        self.source.clone()
    }

    pub(super) fn confirm_close(&self) -> bool {
        self.confirm_discard(w!(
            "Close Settings and discard unsaved trade search changes or the unrecorded comparable?"
        ))
    }

    pub(super) fn pin_summary(&self) -> Option<String> {
        let class = window_text(self.field(CLASS));
        let base = window_text(self.field(BASE));
        let item = match (class.trim(), base.trim()) {
            ("", "") => return None,
            (class, "") => class,
            (_, base) => base,
        };
        let stats = self.draft.stats.iter().filter(|stat| stat.required).count();
        Some(format!("{item} · {stats} required stats"))
    }

    pub(super) fn show(&self, visible: bool, inspected: bool) {
        let trade = visible && !self.is_ssf();
        for &(hwnd, view) in &self.controls {
            let show = visible
                && match view {
                    View::Common => true,
                    View::Brief => self.view == View::Brief,
                    View::Trade => self.view == View::Brief && trade,
                    View::ListingsHeader => self.view == View::Listings,
                    View::Listings | View::Prices => self.view == View::Listings && trade,
                    View::SsfReport => self.view == View::Listings && !trade,
                };
            set_visible(hwnd, show);
        }
        self.enable(USE_INSPECTED, inspected);
        self.enable(RETIRE, self.draft.id != 0);
        self.enable(OPEN, !self.prefs.briefs.is_empty());
        self.enable(
            OPEN_TRADE,
            trade_search::official_url(&self.text(URL)).is_ok(),
        );
        self.enable(UNDO, self.draft.can_undo());
        self.enable(ADD_LISTING, self.listing.is_some());
        self.set_text(LISTING_VIEW, self.listings_title());
        for id in [OBS_PRICE, OBS_LEAGUE, OBS_DATE, OBS_SOURCE] {
            self.enable(id, self.listing.is_some());
        }
    }

    pub(super) fn button(&self, id: u16) -> Option<(&'static str, bool)> {
        let title = match id {
            BRIEF_VIEW => return Some(("Search brief", self.view == View::Brief)),
            LISTING_VIEW => return Some((self.listings_title(), self.view == View::Listings)),
            OPEN => "Open",
            NEW => "New brief",
            PASTE => "Paste rare item",
            USE_INSPECTED => "Use inspected item",
            SAVE => "Save brief",
            RETIRE if self.draft.retired => "Restore brief",
            RETIRE => "Retire brief",
            OPEN_TRADE if self.text(URL).trim().is_empty() => "Open trade site",
            OPEN_TRADE => "Open search",
            APPLY => "Apply stat",
            UNDO => "Undo change",
            ADD_STAT => "Add stat",
            COPY_BRIEF => "Copy brief",
            PASTE_LISTING => "Paste comparable",
            ADD_LISTING => "Record comparable",
            _ => return None,
        };
        Some((title, false))
    }

    pub(super) fn command(
        &mut self,
        id: u16,
        notification: u32,
        inspected: Option<Arc<ItemSnapshot>>,
    ) -> Option<()> {
        match (id, notification) {
            (STATS, LBN_SELCHANGE) | (ROLL, CBN_SELCHANGE) => {
                self.change_stat_selection(id);
            }
            (URL, EN_CHANGE) => {
                self.dirty = true;
                let url = self.text(URL);
                self.status = if url.trim().is_empty() {
                    "Open trade site opens the official search page. A saved URL opens that search directly.".into()
                } else if trade_search::official_url(&url).is_err() {
                    "Use an official PoE 2 search URL or clear this field. Copy brief still works."
                        .into()
                } else {
                    "Open search launches this saved search in your browser.".into()
                };
            }
            (NAME | CLASS | BASE | BUDGET, EN_CHANGE) => {
                self.dirty = true;
            }
            (MIN | MAX, EN_CHANGE) | (REQUIRED, BN_CLICKED) => {
                self.dirty = true;
                self.preview_stat_label();
            }
            (LEAGUE, EN_CHANGE) | (SSF, BN_CLICKED) => {
                self.dirty = true;
                self.status = if self.is_ssf() {
                    "Solo Self-Found · use the brief as a wanted item checklist.".into()
                } else {
                    "Trade league · set the stats and bounds you want to search for.".into()
                };
            }
            (_, BN_CLICKED) => {
                self.status = match self.click(id, inspected)? {
                    Ok(text) => text,
                    Err(error) => error,
                };
            }
            _ => return None,
        }
        if self.view == View::Listings
            && matches!(
                id,
                LISTING_VIEW | ADD_LISTING | OPEN | NEW | SSF | SAVE | RETIRE
            )
        {
            self.render_report();
        }
        Some(())
    }

    fn click(
        &mut self,
        id: u16,
        inspected: Option<Arc<ItemSnapshot>>,
    ) -> Option<Result<String, String>> {
        let result = (|| -> io::Result<&'static str> {
            Ok(match id {
                BRIEF_VIEW => {
                    self.view = View::Brief;
                    "Edit a stat, then save the brief to keep your changes."
                }
                LISTING_VIEW => {
                    if self.view == View::Brief {
                        let selected = self.selected(STATS);
                        let mut changed = self.draft.clone();
                        self.apply_stat_draft(&mut changed)?;
                        self.draft = changed;
                        self.render_stats(selected);
                    }
                    self.view = View::Listings;
                    if self.is_ssf() {
                        "Solo Self-Found · review the wanted item checklist."
                    } else {
                        "Record a few observed listings to review their similarities and differences."
                    }
                }
                OPEN => {
                    let index = self.selected(SAVED);
                    if !self.confirm_replace() {
                        return Ok("Kept your current draft.");
                    }
                    let id = index
                        .and_then(|i| self.prefs.briefs.get(i))
                        .map(|brief| brief.id);
                    self.reload_book()?;
                    let brief = id
                        .and_then(|id| self.prefs.briefs.iter().find(|brief| brief.id == id))
                        .ok_or_else(|| io::Error::other("Choose a saved brief to reopen."))?;
                    self.draft = brief.clone();
                    self.reset_draft();
                    if self.draft.retired {
                        "Opened retired brief."
                    } else {
                        "Opened saved brief."
                    }
                }
                NEW => {
                    if !self.confirm_replace() {
                        return Ok("Kept your current draft.");
                    }
                    self.draft = Brief::new(self.text(LEAGUE), self.is_ssf());
                    self.view = View::Brief;
                    self.reset_draft();
                    "New brief. Enter a class, base and wanted stats, or paste a rare item."
                }
                PASTE | USE_INSPECTED => {
                    if !self.confirm_replace() {
                        return Ok("Kept your current draft.");
                    }
                    let source = if id == PASTE {
                        self.read_copy()?
                    } else {
                        inspected.ok_or_else(|| io::Error::other("Inspect an item first."))?
                    };
                    let facts = ItemFacts::from_snapshot(&source).map_err(io::Error::other)?;
                    self.draft = Brief::new(self.text(LEAGUE), self.is_ssf());
                    self.draft.use_item(facts);
                    self.view = View::Brief;
                    self.reset_draft();
                    self.source = Some(source);
                    self.dirty = true;
                    "Loaded item. Explicit affixes start required. Relax incidental stats before searching."
                }
                SAVE | RETIRE => {
                    let mut changed = self.read_fields()?;
                    if changed.name.is_empty() {
                        unsafe { SetFocus(self.field(NAME)) };
                        return Err(io::Error::other("Name the brief before saving."));
                    }
                    if id == RETIRE {
                        if changed.id == 0 {
                            return Err(io::Error::other("Save the brief first."));
                        }
                        changed.retired = !changed.retired;
                    }
                    let selected = self.selected(STATS);
                    self.apply_stat_draft(&mut changed)?;
                    self.prefs.save(self.path.as_deref(), &mut changed)?;
                    self.draft = changed;
                    self.dirty = false;
                    self.render_saved();
                    self.render_stats(selected);
                    if self.path.is_none() {
                        "Saved for this preview session."
                    } else if self.draft.retired {
                        "Brief retired. Reopen it to restore it."
                    } else {
                        "Saved trade search brief."
                    }
                }
                APPLY => {
                    let index = self
                        .selected(STATS)
                        .ok_or_else(|| io::Error::other("Select a stat first."))?;
                    let (required, roll) = self.stat_settings()?;
                    self.draft.update_stat(index, required, roll);
                    self.dirty = true;
                    self.render_stats(Some(index));
                    "Updated one stat. Undo change restores its previous setting."
                }
                UNDO => {
                    self.stage_stat_edits()?;
                    let index = self
                        .draft
                        .undo()
                        .ok_or_else(|| io::Error::other("There is no stat change to undo."))?;
                    self.dirty = true;
                    self.render_stats(Some(index));
                    "Restored the previous setting for one stat."
                }
                ADD_STAT => {
                    self.stage_stat_edits()?;
                    let origin = self
                        .selected(ORIGIN)
                        .and_then(|index| Origin::ALL.get(index))
                        .copied()
                        .unwrap_or(Origin::Explicit);
                    let index = self
                        .draft
                        .add_stat(origin, &self.text(STAT_ENTRY))
                        .map_err(io::Error::other)?;
                    self.dirty = true;
                    self.set_text(STAT_ENTRY, "");
                    self.render_stats(Some(index));
                    "Added a wanted stat as required."
                }
                COPY_BRIEF => {
                    let (directions, invalid_budget) = self.manual_directions()?;
                    ItemClipboard::copy_unicode(self.window, &directions)?;
                    if invalid_budget {
                        "Copied the manual brief. Fix the budget to include it."
                    } else {
                        "Copied the brief and manual search instructions."
                    }
                }
                OPEN_TRADE if !self.is_ssf() => {
                    let raw = self.text(URL);
                    let url = trade_search::official_url(&raw).map_err(io::Error::other)?;
                    let opened = unsafe {
                        ShellExecuteW(
                            self.window,
                            w!("open"),
                            wide(url).as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        )
                    };
                    if opened as usize <= 32 {
                        return Err(io::Error::other(
                            "Windows could not open the default browser. Use Copy brief for the manual search.",
                        ));
                    }
                    "Review the league, base, and required stats in your browser."
                }
                PASTE_LISTING if !self.is_ssf() => {
                    let copy = self.read_copy()?;
                    self.use_comparable(&copy)?;
                    "Enter the observed asking price, league, date and source."
                }
                ADD_LISTING if !self.is_ssf() => {
                    let item = self
                        .listing
                        .clone()
                        .ok_or_else(|| io::Error::other("Paste the comparable item first."))?;
                    let observation = Listing::new(
                        item,
                        &self.text(OBS_PRICE),
                        &self.text(OBS_LEAGUE),
                        &self.text(OBS_DATE),
                        &self.text(OBS_SOURCE),
                    )
                    .map_err(io::Error::other)?;
                    let mut draft = self.read_identity()?;
                    draft.add_listing(observation).map_err(io::Error::other)?;
                    self.draft = draft;
                    self.dirty = true;
                    self.listing = None;
                    self.set_text(OBS_ITEM, "No comparable item pasted");
                    for field in [OBS_PRICE, OBS_LEAGUE, OBS_DATE, OBS_SOURCE] {
                        self.set_text(field, "");
                    }
                    "Comparable recorded in this draft. Save brief to keep it."
                }
                _ => return Err(io::Error::other("This action is unavailable.")),
            })
        })();
        self.button(id)?;
        Some(result.map(str::to_owned).map_err(|error| error.to_string()))
    }

    fn reset_draft(&mut self) {
        self.dirty = false;
        self.listing = None;
        self.source = None;
        self.render_fields();
    }

    pub(super) fn use_comparable(&mut self, copy: &ItemSnapshot) -> io::Result<()> {
        let item = ItemFacts::from_snapshot(copy).map_err(io::Error::other)?;
        self.set_text(OBS_ITEM, &item.title());
        self.listing = Some(item);
        self.set_text(OBS_LEAGUE, &self.text(LEAGUE));
        for id in [OBS_PRICE, OBS_DATE, OBS_SOURCE] {
            self.set_text(id, "");
        }
        Ok(())
    }

    fn confirm_replace(&self) -> bool {
        self.confirm_discard(w!(
            "Replace this brief and discard unsaved changes or the unrecorded comparable?"
        ))
    }

    fn confirm_discard(&self, prompt: *const u16) -> bool {
        (!self.dirty && self.listing.is_none())
            || unsafe {
                MessageBoxW(
                    self.window,
                    prompt,
                    w!("Unsaved trade search"),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) == IDYES
            }
    }

    fn read_copy(&self) -> io::Result<Arc<ItemSnapshot>> {
        let mut inspector = Inspection::default();
        inspector
            .inspect_once(|| ItemClipboard::open(self.window)?.unicode_text())
            .map_err(|error| io::Error::other(error.to_string()))?;
        inspector
            .current()
            .ok_or_else(|| io::Error::other("Copy a rare item first."))
    }

    fn read_identity(&self) -> io::Result<Brief> {
        let mut brief = self.draft.clone();
        for (id, field) in [
            (NAME, &mut brief.name),
            (CLASS, &mut brief.class),
            (BASE, &mut brief.base),
            (LEAGUE, &mut brief.league),
        ] {
            *field = trade_search::bounded(&self.text(id), FACT_LIMIT)
                .map_err(io::Error::other)?
                .into();
        }
        brief.ssf = self.is_ssf();
        Ok(brief)
    }

    fn read_fields(&self) -> io::Result<Brief> {
        let mut brief = self.read_identity()?;
        if !brief.ssf {
            let budget = self.text(BUDGET);
            brief.budget = (!budget.trim().is_empty())
                .then(|| Price::parse(&budget))
                .transpose()
                .map_err(|error| {
                    unsafe { SetFocus(self.field(BUDGET)) };
                    io::Error::other(format!("Budget. {error}"))
                })?;
            let url = self.text(URL);
            trade_search::official_url(&url).map_err(|error| {
                unsafe { SetFocus(self.field(URL)) };
                io::Error::other(format!(
                    "Saved search. {error} Clear the URL to save a manual brief."
                ))
            })?;
            brief.url = url.trim().into();
        }
        Ok(brief)
    }

    pub(super) fn manual_directions(&self) -> io::Result<(String, bool)> {
        let mut brief = self.read_identity()?;
        self.apply_stat_draft(&mut brief)?;
        if brief.ssf {
            return Ok((brief.directions(), false));
        }
        let raw = self.text(BUDGET);
        brief.budget = Price::parse(&raw).ok();
        let invalid_budget = !raw.trim().is_empty() && brief.budget.is_none();
        Ok((brief.directions(), invalid_budget))
    }

    fn apply_stat_draft(&self, brief: &mut Brief) -> io::Result<()> {
        if let Some(index) = self.selected(STATS) {
            let (required, roll) = self.stat_settings()?;
            brief.update_stat(index, required, roll);
        }
        Ok(())
    }

    fn listings_title(&self) -> &'static str {
        if self.is_ssf() {
            "SSF checklist"
        } else {
            "Comparables"
        }
    }

    fn stat_settings(&self) -> io::Result<(bool, Option<(usize, Range)>)> {
        self.stat_settings_for(self.selected(ROLL))
    }

    fn stage_stat_edits(&mut self) -> io::Result<()> {
        if let Some((index, axis)) = self.stat_editor {
            let (required, roll) = self.stat_settings_for(axis)?;
            self.draft.update_stat(index, required, roll);
        }
        Ok(())
    }

    fn change_stat_selection(&mut self, control: u16) {
        let requested_stat = self.selected(STATS);
        let requested_roll = self.selected(ROLL);
        if let Err(error) = self.stage_stat_edits() {
            if let Some((index, axis)) = self.stat_editor {
                self.set_index(STATS, index);
                if let Some(axis) = axis {
                    self.set_index(ROLL, axis);
                }
            }
            self.status = error.to_string();
            return;
        }
        self.render_stats(requested_stat);
        if control == ROLL
            && let Some(axis) = requested_roll
        {
            self.set_index(ROLL, axis);
            self.render_range();
        }
        self.status = "Save brief to keep changes to these stats.".into();
    }

    /// Shows the selected stat's drafted requirement and bounds in its Wanted stats row
    /// while the player types. The draft and its undo history are unchanged until the
    /// usual Apply, Save, Copy or selection change stages it. An unparsable bound
    /// leaves the last valid row text and never moves focus.
    fn preview_stat_label(&self) {
        let Some((index, axis)) = self.stat_editor else {
            return;
        };
        if self.selected(STATS) != Some(index) {
            return;
        }
        let roll = match axis {
            Some(axis) => match Range::parse(&self.text(MIN), &self.text(MAX)) {
                Ok(range) => Some((axis, range)),
                Err(_) => return,
            },
            None => None,
        };
        // Copy only the edited criterion; the draft and its undo history stay untouched.
        let Some(mut stat) = self.draft.stats.get(index).cloned() else {
            return;
        };
        stat.apply(self.checked(REQUIRED), roll);
        let label = stat.list_label();
        let list = self.field(STATS);
        if list_text(list, index).as_deref() == Some(label.as_str()) {
            return;
        }
        unsafe {
            SendMessageW(list, LB_DELETESTRING, index, 0);
            SendMessageW(
                list,
                LB_INSERTSTRING,
                index,
                wide(&label).as_ptr() as LPARAM,
            );
            SendMessageW(list, LB_SETCURSEL, index, 0);
        }
    }

    /// Reads the selected stat's requirement and roll bounds. A rejected range focuses the
    /// bound that needs correcting and selects its text, so the player can retype it. Both
    /// drafted values stay in their fields.
    fn stat_settings_for(&self, axis: Option<usize>) -> io::Result<(bool, Option<(usize, Range)>)> {
        let roll = axis
            .map(|axis| Range::parse(&self.text(MIN), &self.text(MAX)).map(|range| (axis, range)))
            .transpose()
            .map_err(|error| {
                let field = self.field(match error.bound() {
                    trade_search::Bound::Min => MIN,
                    trade_search::Bound::Max => MAX,
                });
                unsafe {
                    SetFocus(field);
                    SendMessageW(field, EM_SETSEL, 0, -1);
                }
                io::Error::other(format!("Selected stat. {error}"))
            })?;
        Ok((self.checked(REQUIRED), roll))
    }

    fn is_ssf(&self) -> bool {
        self.checked(SSF)
            || self
                .text(LEAGUE)
                .split(|c: char| !c.is_alphanumeric())
                .any(|part| part.eq_ignore_ascii_case("SSF"))
    }

    fn reload_book(&mut self) -> io::Result<()> {
        if let Some(path) = self.path.as_deref() {
            self.prefs = Book::load(Some(path))?;
        }
        Ok(())
    }

    fn render_saved(&self) {
        let combo = self.field(SAVED);
        unsafe { SendMessageW(combo, CB_RESETCONTENT, 0, 0) };
        if self.prefs.briefs.is_empty() {
            combo_add(combo, "No saved briefs");
        }
        for brief in &self.prefs.briefs {
            let title = if brief.retired {
                format!("Retired · {}", brief.name)
            } else {
                brief.name.clone()
            };
            combo_add(combo, &title);
        }
        self.set_index(
            SAVED,
            self.prefs
                .briefs
                .iter()
                .position(|brief| brief.id == self.draft.id)
                .unwrap_or(0),
        );
        self.set_text(
            RETIRE,
            if self.draft.retired {
                "Restore brief"
            } else {
                "Retire brief"
            },
        );
    }

    fn render_fields(&mut self) {
        let draft = &self.draft;
        for (id, value) in [
            (NAME, &draft.name),
            (CLASS, &draft.class),
            (BASE, &draft.base),
            (LEAGUE, &draft.league),
            (URL, &draft.url),
        ] {
            self.set_text(id, value);
        }
        self.set_text(
            BUDGET,
            &draft
                .budget
                .as_ref()
                .map_or_else(String::new, Price::display),
        );
        self.set_text(OBS_ITEM, "No comparable item pasted");
        for id in [OBS_PRICE, OBS_LEAGUE, OBS_DATE, OBS_SOURCE, STAT_ENTRY] {
            self.set_text(id, "");
        }
        self.check(SSF, draft.ssf);
        self.render_saved();
        self.render_stats(Some(0));
        self.render_report();
    }

    fn render_stats(&mut self, index: Option<usize>) {
        let list = self.field(STATS);
        unsafe { SendMessageW(list, LB_RESETCONTENT, 0, 0) };
        for stat in &self.draft.stats {
            let label = stat.list_label();
            unsafe { SendMessageW(list, LB_ADDSTRING, 0, wide(&label).as_ptr() as LPARAM) };
        }
        if let Some(index) = index {
            unsafe { SendMessageW(list, LB_SETCURSEL, index, 0) };
        }
        self.render_stat();
    }

    fn render_stat(&mut self) {
        let selected = self
            .selected(STATS)
            .and_then(|index| self.draft.stats.get(index));
        let combo = self.field(ROLL);
        unsafe { SendMessageW(combo, CB_RESETCONTENT, 0, 0) };
        if let Some(stat) = selected {
            // The list row already leads with requirement, bounds and source, so this
            // field names just the stat. Tier ranges are left out here because the Roll
            // list shows each rolled value, and Copy brief and the reports keep the full
            // line. Longer text still wraps and scrolls here.
            self.set_text(STAT_TEXT, &stat.fact.without_tier_ranges());
            self.check(REQUIRED, stat.required);
            for (index, amount) in stat.fact.values().into_iter().enumerate() {
                let value = amount.map_or_else(|| "Not set".into(), |amount| amount.to_string());
                combo_add(combo, &format!("{} · {value}", index + 1));
            }
            self.set_index(ROLL, 0);
        } else {
            self.set_text(STAT_TEXT, "Select a wanted stat to edit its bounds.");
            self.check(REQUIRED, false);
        }
        for id in [APPLY, REQUIRED] {
            self.enable(id, selected.is_some());
        }
        self.render_range();
    }

    fn render_range(&mut self) {
        let axis = self.selected(ROLL);
        self.stat_editor = self.selected(STATS).map(|index| (index, axis));
        let range = self
            .stat_editor
            .and_then(|(index, axis)| self.draft.stats.get(index)?.ranges.get(axis?));
        for (id, amount) in [
            (MIN, range.and_then(|range| range.min)),
            (MAX, range.and_then(|range| range.max)),
        ] {
            self.set_text(
                id,
                &amount.map_or_else(String::new, |amount| amount.to_string()),
            );
            self.enable(id, range.is_some());
        }
    }

    fn render_report(&self) {
        let report = match self.read_identity() {
            Ok(mut brief) => {
                let name = if brief.name.is_empty() {
                    "Untitled brief"
                } else {
                    &brief.name
                };
                let league = if brief.league.is_empty() {
                    "Choose a league in Search brief"
                } else {
                    &brief.league
                };
                self.set_text(
                    REPORT_CONTEXT,
                    &format!("{} · {name} · {league}", self.listings_title()),
                );
                let budget = self.text(BUDGET);
                if brief.ssf || budget.trim().is_empty() {
                    brief.budget = None;
                    brief.report()
                } else {
                    match Price::parse(&budget) {
                        Ok(price) => {
                            brief.budget = Some(price);
                            brief.report()
                        }
                        Err(error) => {
                            brief.budget = None;
                            format!(
                                "Budget needs attention in Search brief. {error}\n\n{}",
                                brief.report()
                            )
                        }
                    }
                }
            }
            Err(error) => error.to_string(),
        };
        let report = report.replace('\n', "\r\n");
        for id in [REPORT, SSF_REPORT] {
            self.set_text(id, &report);
        }
    }

    fn field(&self, id: u16) -> HWND {
        unsafe { GetDlgItem(self.window, i32::from(id)) }
    }
    fn text(&self, id: u16) -> String {
        window_text(self.field(id))
    }
    fn set_text(&self, id: u16, value: &str) {
        let field = self.field(id);
        if window_text(field) != value {
            label(field, value);
        }
    }
    fn enable(&self, id: u16, enabled: bool) {
        unsafe { EnableWindow(self.field(id), i32::from(enabled)) };
    }
    fn checked(&self, id: u16) -> bool {
        unsafe { SendMessageW(self.field(id), BM_GETCHECK, 0, 0) != 0 }
    }
    fn check(&self, id: u16, state: bool) {
        unsafe { SendMessageW(self.field(id), BM_SETCHECK, usize::from(state), 0) };
    }
    fn selected(&self, id: u16) -> Option<usize> {
        let message = if id == STATS {
            LB_GETCURSEL
        } else {
            CB_GETCURSEL
        };
        usize::try_from(unsafe { SendMessageW(self.field(id), message, 0, 0) }).ok()
    }
    fn set_index(&self, id: u16, index: usize) {
        let message = if id == STATS {
            LB_SETCURSEL
        } else {
            CB_SETCURSEL
        };
        unsafe { SendMessageW(self.field(id), message, index, 0) };
    }
}
