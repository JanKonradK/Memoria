//! UI state: which tab, which look, which filters. Everything here is about
//! how the snapshot is *seen*; what it *says* is the backend's (see
//! [`crate::model`]). [`UiState::apply`] is the one reducer every control goes
//! through, so a shell can persist preferences and tests can drive it headless.

use std::collections::BTreeSet;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

use crate::format::Millis;
use crate::model::{BacklogKind, Intent, Snapshot};

/// A fixed set of named options: one segmented control or picker each.
pub trait Choice: Copy + PartialEq + Sized + 'static {
    const ALL: &'static [Self];
    /// Stable id: the `value` on its control and the form it is stored in.
    fn id(self) -> &'static str;
    fn label(self) -> &'static str;

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|choice| choice.id() == id)
    }
}

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident => $id:literal, $label:literal;)+ }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum $name {
            $($(#[$vmeta])* $variant,)+
        }

        impl Choice for $name {
            const ALL: &'static [Self] = &[$($name::$variant),+];
            fn id(self) -> &'static str {
                match self { $($name::$variant => $id,)+ }
            }
            fn label(self) -> &'static str {
                match self { $($name::$variant => $label,)+ }
            }
        }
    };
}

choice! {
    /// The five places, in the rail's order.
    Tab {
        Calendar => "calendar", "Calendar";
        Games => "games", "Games";
        #[default]
        Today => "today", "Today";
        Backlog => "backlog", "Backlog";
        Settings => "settings", "Settings";
    }
}

choice! {
    /// Today as one ordered list of steps across games, or as the ranked games.
    TodayViewMode {
        #[default]
        Steps => "steps", "Steps";
        Games => "games", "Games";
    }
}

choice! {
    /// How much of Today to show. Full is the whole plan.
    TodayPace {
        #[default]
        Full => "full", "Full";
        Balanced => "balanced", "Balanced";
        Minimum => "minimum", "Minimum";
        Focus => "focus", "Focus";
    }
}

choice! {
    /// Next-N: only what fits in this many minutes.
    TimeBudget {
        #[default]
        All => "all", "All";
        Five => "5", "5m";
        Fifteen => "15", "15m";
        Thirty => "30", "30m";
    }
}

impl TimeBudget {
    pub fn minutes(self) -> Option<u32> {
        match self {
            TimeBudget::All => None,
            TimeBudget::Five => Some(5),
            TimeBudget::Fifteen => Some(15),
            TimeBudget::Thirty => Some(30),
        }
    }
}

choice! {
    /// Away presets, from today's local midnight.
    AwayPreset {
        #[default]
        Home => "home", "Home";
        OneDay => "1d", "1 day";
        ThreeDays => "3d", "3 days";
        Week => "7d", "1 week";
    }
}

impl AwayPreset {
    pub fn days(self) -> Option<i64> {
        match self {
            AwayPreset::Home => None,
            AwayPreset::OneDay => Some(1),
            AwayPreset::ThreeDays => Some(3),
            AwayPreset::Week => Some(7),
        }
    }
}

choice! {
    /// Today's folded widgets.
    TodayWidget {
        #[default]
        Pulse => "pulse", "Pulse";
        Energy => "energy", "Energy";
        Checkpoints => "checkpoints", "Checkpoints";
        Active => "active", "Live now";
        Codes => "codes", "Codes";
        Story => "story", "Next in story";
        Upcoming => "upcoming", "Coming up";
    }
}

/// Widgets shown on a fresh install: every one but Next in story.
pub const DEFAULT_WIDGETS: [TodayWidget; 6] = [
    TodayWidget::Pulse,
    TodayWidget::Energy,
    TodayWidget::Checkpoints,
    TodayWidget::Active,
    TodayWidget::Codes,
    TodayWidget::Upcoming,
];

choice! {
    /// The Calendar's ways of seeing the same events.
    CalendarMode {
        #[default]
        Soonest => "soonest", "Soonest";
        Timeline => "timeline", "Timeline";
        Month => "month", "Month";
    }
}

choice! {
    /// A game page's tabs.
    GameTab {
        #[default]
        Track => "track", "Track";
        Quests => "quests", "Quests";
        Achievements => "achievements", "Achievements";
        CodesEvents => "codes-events", "Codes & Events";
    }
}

choice! {
    /// Backlog rows by kind.
    BacklogFilter {
        #[default]
        All => "all", "All";
        Story => "story", "Story";
        Quests => "quests", "Quests";
        Achievements => "achievements", "Achievements";
    }
}

impl BacklogFilter {
    pub fn admits(self, kind: BacklogKind) -> bool {
        match self {
            BacklogFilter::All => true,
            BacklogFilter::Story => kind == BacklogKind::Story,
            BacklogFilter::Quests => kind == BacklogKind::Quest,
            BacklogFilter::Achievements => kind == BacklogKind::Achievement,
        }
    }
}

choice! {
    /// Backlog rows by progress.
    BacklogProgress {
        #[default]
        Open => "open", "Open";
        Done => "done", "Done";
        Any => "any", "Any";
    }
}

impl BacklogProgress {
    pub fn admits(self, done: bool) -> bool {
        match self {
            BacklogProgress::Open => !done,
            BacklogProgress::Done => done,
            BacklogProgress::Any => true,
        }
    }
}

choice! {
    /// Settings' sections, in menu order.
    SettingsSection {
        #[default]
        Appearance => "appearance", "Appearance";
        Sync => "sync", "Sync";
        Reminders => "reminders", "Reminders";
        Backup => "backup", "Backup";
        Connectors => "connectors", "Connectors";
    }
}

choice! {
    /// A look: the app's form. Every look works under every palette and theme.
    LookId {
        #[default]
        Classic => "classic", "Classic";
        Instrument => "instrument", "Instrument";
        Hud => "hud", "Soft HUD";
        Clean => "clean", "Clean";
        Glass => "glass", "Glass";
        Arcade => "arcade", "Arcade";
        Paper => "paper", "Paper";
        Neon => "neon", "Neon";
    }
}

impl LookId {
    /// One line under its name in Settings.
    pub fn blurb(self) -> &'static str {
        match self {
            LookId::Classic => "Quiet graphite, hairline rules",
            LookId::Instrument => "Monochrome readout, one red live dot",
            LookId::Hud => "Dot grid, glow only on what is live",
            LookId::Clean => "Flat tonal fills, heavy friendly type",
            LookId::Glass => "Frosted panels over your games’ colours",
            LookId::Arcade => "Stepped corners, blocky meters",
            LookId::Paper => "Serif headings, ink rules",
            LookId::Neon => "Game colours as neon outlines",
        }
    }

    /// The faces a look sets, for a shell that bundles fonts. Classic uses the body face.
    pub fn faces(self) -> &'static [&'static str] {
        match self {
            LookId::Classic | LookId::Clean | LookId::Glass => &["DM Sans"],
            LookId::Instrument => &["Doto", "Space Mono"],
            LookId::Hud => &["Share Tech Mono"],
            LookId::Arcade => &["Pixelify Sans"],
            LookId::Paper => &["Fraunces"],
            LookId::Neon => &["Zen Dots"],
        }
    }
}

choice! {
    /// What the player chose. System follows the device.
    ThemeMode {
        #[default]
        System => "system", "System";
        Light => "light", "Light";
        Dark => "dark", "Dark";
    }
}

/// The theme actually painted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }
}

impl ThemeMode {
    pub fn resolve(self, system: Theme) -> Theme {
        match self {
            ThemeMode::System => system,
            ThemeMode::Light => Theme::Light,
            ThemeMode::Dark => Theme::Dark,
        }
    }
}

choice! {
    /// Elaborate shows the words; Minimal shows only the figures and controls.
    Detail {
        #[default]
        Elaborate => "elaborate", "Elaborate";
        Minimal => "minimal", "Minimal";
    }
}

choice! {
    /// Where the navigation sits. Auto follows orientation: a rail down the side
    /// on a landscape screen, a dock along the bottom on a portrait one.
    NavLayout {
        #[default]
        Auto => "auto", "Auto";
        Rail => "rail", "Rail";
        Dock => "dock", "Dock";
    }
}

choice! {
    /// Colour palettes, by flavour. Memoria's own is the stylesheet's base tokens.
    PaletteId {
        #[default]
        Memoria => "memoria", "Memoria";
        CatppuccinMocha => "catppuccin-mocha", "Catppuccin Mocha";
        CatppuccinMacchiato => "catppuccin-macchiato", "Catppuccin Macchiato";
        CatppuccinFrappe => "catppuccin-frappe", "Catppuccin Frappé";
        KanagawaWave => "kanagawa-wave", "Kanagawa Wave";
        KanagawaDragon => "kanagawa-dragon", "Kanagawa Dragon";
        RosePine => "rose-pine", "Rosé Pine";
        RosePineMoon => "rose-pine-moon", "Rosé Pine Moon";
        Gruvbox => "gruvbox", "Gruvbox";
        TokyoNight => "tokyo-night", "Tokyo Night";
        TokyoNightStorm => "tokyo-night-storm", "Tokyo Night Storm";
    }
}

/// One theme's colours for a palette, `rrggbb` without the `#`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteVariant {
    pub ground: &'static str,
    /// Missing: mixed from raised and ground.
    pub panel: Option<&'static str>,
    pub raised: &'static str,
    /// Missing: the ground pushed toward black or white.
    pub inset: Option<&'static str>,
    pub fg: &'static str,
    pub soft: Option<&'static str>,
    pub muted: &'static str,
    pub faint: &'static str,
    /// The family's default accent.
    pub accent: &'static str,
}

const fn variant(
    ground: &'static str,
    panel: Option<&'static str>,
    raised: &'static str,
    inset: Option<&'static str>,
    inks: [&'static str; 4],
    accent: &'static str,
) -> PaletteVariant {
    let soft = if inks[1].is_empty() { None } else { Some(inks[1]) };
    PaletteVariant {
        ground,
        panel,
        raised,
        inset,
        fg: inks[0],
        soft,
        muted: inks[2],
        faint: inks[3],
        accent,
    }
}

const CATPPUCCIN_LATTE: PaletteVariant = variant(
    "eff1f5",
    Some("f7f8fa"),
    "e6e9ef",
    Some("e6e9ef"),
    ["4c4f69", "5c5f77", "6c6f85", "9ca0b0"],
    "8839ef",
);
const KANAGAWA_LOTUS: PaletteVariant = variant(
    "f2ecbc",
    Some("f6f1cc"),
    "e5ddb0",
    Some("e7dba0"),
    ["545464", "43436c", "716e61", "8a8980"],
    "4d699b",
);
const ROSE_PINE_DAWN: PaletteVariant = variant(
    "faf4ed",
    Some("fffaf3"),
    "f2e9e1",
    Some("f2e9e1"),
    ["575279", "", "797593", "9893a5"],
    "907aa9",
);
const TOKYO_DAY: PaletteVariant = variant(
    "e1e2e7",
    Some("e9e9ed"),
    "d0d5e3",
    Some("d0d5e3"),
    ["3760bf", "4a5a9a", "6172b0", "a8aecb"],
    "2e7de9",
);
const TOKYO_INKS: [&str; 4] = ["c0caf5", "a9b1d6", "737aa2", "565f89"];

impl PaletteId {
    /// The family name the picker groups by.
    pub fn family(self) -> &'static str {
        match self {
            PaletteId::Memoria => "Memoria",
            PaletteId::CatppuccinMocha | PaletteId::CatppuccinMacchiato | PaletteId::CatppuccinFrappe => "Catppuccin",
            PaletteId::KanagawaWave | PaletteId::KanagawaDragon => "Kanagawa",
            PaletteId::RosePine | PaletteId::RosePineMoon => "Rosé Pine",
            PaletteId::Gruvbox => "Gruvbox",
            PaletteId::TokyoNight | PaletteId::TokyoNightStorm => "Tokyo Night",
        }
    }

    /// The colours under a theme. Each family has one light variant its dark flavours share.
    pub fn variant(self, theme: Theme) -> PaletteVariant {
        match (self, theme) {
            (PaletteId::Memoria, Theme::Dark) => variant(
                "121317",
                Some("1a1b20"),
                "23242a",
                Some("0d0e11"),
                ["f3f3f6", "d9dae1", "c5c7d1", "4a4c58"],
                "5aaeff",
            ),
            (PaletteId::Memoria, Theme::Light) => variant(
                "f7f7fa",
                Some("ffffff"),
                "eef0f5",
                Some("eceef3"),
                ["1d1d22", "34353d", "43444c", "b9bbc6"],
                "0a5bd3",
            ),
            (PaletteId::CatppuccinMocha, Theme::Dark) => variant(
                "1e1e2e",
                None,
                "313244",
                Some("181825"),
                ["cdd6f4", "bac2de", "a6adc8", "6c7086"],
                "cba6f7",
            ),
            (PaletteId::CatppuccinMacchiato, Theme::Dark) => variant(
                "24273a",
                None,
                "363a4f",
                Some("1e2030"),
                ["cad3f5", "b8c0e0", "a5adcb", "6e738d"],
                "c6a0f6",
            ),
            (PaletteId::CatppuccinFrappe, Theme::Dark) => variant(
                "303446",
                None,
                "414559",
                Some("292c3c"),
                ["c6d0f5", "b5bfe2", "a5adce", "737994"],
                "ca9ee6",
            ),
            (PaletteId::CatppuccinMocha | PaletteId::CatppuccinMacchiato | PaletteId::CatppuccinFrappe, _) => {
                CATPPUCCIN_LATTE
            }
            (PaletteId::KanagawaWave, Theme::Dark) => variant(
                "1f1f28",
                None,
                "2a2a37",
                Some("16161d"),
                ["dcd7ba", "c8c093", "9a988c", "54546d"],
                "7e9cd8",
            ),
            (PaletteId::KanagawaDragon, Theme::Dark) => variant(
                "181616",
                None,
                "282727",
                Some("12120f"),
                ["c5c9c5", "a6a69c", "9e9b93", "625e5a"],
                "8ba4b0",
            ),
            (PaletteId::KanagawaWave | PaletteId::KanagawaDragon, _) => KANAGAWA_LOTUS,
            (PaletteId::RosePine, Theme::Dark) => variant(
                "191724",
                Some("1f1d2e"),
                "26233a",
                None,
                ["e0def4", "", "908caa", "6e6a86"],
                "c4a7e7",
            ),
            (PaletteId::RosePineMoon, Theme::Dark) => variant(
                "232136",
                Some("2a273f"),
                "393552",
                None,
                ["e0def4", "", "908caa", "6e6a86"],
                "c4a7e7",
            ),
            (PaletteId::RosePine | PaletteId::RosePineMoon, _) => ROSE_PINE_DAWN,
            (PaletteId::Gruvbox, Theme::Dark) => variant(
                "282828",
                Some("32302f"),
                "3c3836",
                Some("1d2021"),
                ["ebdbb2", "d5c4a1", "a89984", "665c54"],
                "fabd2f",
            ),
            (PaletteId::Gruvbox, Theme::Light) => variant(
                "fbf1c7",
                Some("f9f5d7"),
                "ebdbb2",
                Some("f2e5bc"),
                ["3c3836", "504945", "7c6f64", "bdae93"],
                "b57614",
            ),
            (PaletteId::TokyoNight, Theme::Dark) => {
                variant("1a1b26", None, "292e42", Some("16161e"), TOKYO_INKS, "7aa2f7")
            }
            (PaletteId::TokyoNightStorm, Theme::Dark) => {
                variant("24283b", None, "2f344d", Some("1f2335"), TOKYO_INKS, "7aa2f7")
            }
            (PaletteId::TokyoNight | PaletteId::TokyoNightStorm, _) => TOKYO_DAY,
        }
    }
}

/// Today's options sheet: view, pace, time, away and the folded widgets.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TodayOptionsState {
    /// Whether the sheet is open. Session only.
    #[serde(skip)]
    pub open: bool,
    pub view: TodayViewMode,
    pub pace: TodayPace,
    /// The game Focus narrows Today to.
    pub focus_game: Option<String>,
    pub budget: TimeBudget,
    /// Away until this moment; `None` when home.
    pub away_until: Option<Millis>,
    pub widgets: Vec<TodayWidget>,
    /// Whether the Widgets fold is open. Session only.
    #[serde(skip)]
    pub widgets_open: bool,
}

impl Default for TodayOptionsState {
    fn default() -> Self {
        Self {
            open: false,
            view: TodayViewMode::Steps,
            pace: TodayPace::Full,
            focus_game: None,
            budget: TimeBudget::All,
            away_until: None,
            widgets: DEFAULT_WIDGETS.to_vec(),
            widgets_open: false,
        }
    }
}

impl TodayOptionsState {
    pub fn is_away(&self, now: Millis) -> bool {
        self.away_until.is_some_and(|until| until > now)
    }

    /// Whether anything narrows the plan: the pill then names it.
    pub fn narrows(&self, now: Millis) -> bool {
        self.pace != TodayPace::Full || self.budget != TimeBudget::All || self.is_away(now)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarState {
    pub mode: CalendarMode,
    /// Games the Calendar hides. Its own filter: opening a game never sets it.
    pub hidden_games: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamesState {
    /// The game whose detail is open.
    pub selected: Option<String>,
    pub tab: GameTab,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BacklogState {
    pub query: String,
    pub filter: BacklogFilter,
    pub progress: BacklogProgress,
    /// Parent rows shown open.
    pub expanded: BTreeSet<String>,
    /// Whether the progress popover is open. Session only.
    #[serde(skip)]
    pub progress_open: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToastTone {
    #[default]
    Info,
    Success,
    Error,
}

impl ToastTone {
    pub fn as_str(self) -> &'static str {
        match self {
            ToastTone::Info => "info",
            ToastTone::Success => "success",
            ToastTone::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Toast {
    pub id: u64,
    pub tone: ToastTone,
    pub text: String,
}

/// How the snapshot is seen. Preferences persist; fields marked session-only do not.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub tab: Tab,
    pub look: LookId,
    pub theme: ThemeMode,
    pub palette: PaletteId,
    pub detail: Detail,
    pub nav: NavLayout,
    /// The one game Today, Calendar and Backlog narrow to, shared so moving between them keeps it.
    pub scope: Option<String>,
    pub today: TodayOptionsState,
    pub calendar: CalendarState,
    pub games: GamesState,
    pub backlog: BacklogState,
    pub settings_section: SettingsSection,
    /// The bar whose reading is being typed. Session only.
    #[serde(skip)]
    pub editing_energy: Option<String>,
    #[serde(skip)]
    pub toasts: Vec<Toast>,
    #[serde(skip)]
    pub next_toast: u64,
}

/// Every change a control can make to [`UiState`].
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    SetTab(Tab),
    /// Opens a game's detail on the Games tab.
    OpenGame(String),
    CloseGame,
    SetGameTab(GameTab),
    SetLook(LookId),
    SetTheme(ThemeMode),
    SetPalette(PaletteId),
    SetDetail(Detail),
    SetNav(NavLayout),
    SetScope(Option<String>),
    OpenTodayOptions,
    CloseTodayOptions,
    SetTodayView(TodayViewMode),
    SetPace(TodayPace),
    SetFocusGame(Option<String>),
    SetBudget(TimeBudget),
    SetAway(Option<Millis>),
    ToggleWidget(TodayWidget),
    ToggleWidgetsOpen,
    SetCalendarMode(CalendarMode),
    ToggleCalendarGame(String),
    ShowAllCalendarGames,
    SetBacklogQuery(String),
    SetBacklogFilter(BacklogFilter),
    SetBacklogProgress(BacklogProgress),
    ToggleBacklogProgressOpen,
    ToggleBacklogExpanded(String),
    SetSettingsSection(SettingsSection),
    BeginEnergyEdit(String),
    EndEnergyEdit,
    PushToast(ToastTone, String),
    DismissToast(u64),
}

/// The toasts kept on screen at once; older ones fall off.
pub const MAX_TOASTS: usize = 3;

impl UiState {
    /// Applies one action. Returns whether a persisted preference changed, so
    /// the shell knows when to hand the state to [`MemoriaActions::ui_changed`].
    pub fn apply(&mut self, action: UiAction) -> bool {
        let before = self.persisted();
        match action {
            UiAction::SetTab(tab) => {
                self.tab = tab;
                self.today.open = false;
                self.editing_energy = None;
            }
            UiAction::OpenGame(id) => {
                self.tab = Tab::Games;
                self.games.selected = Some(id);
                self.today.open = false;
            }
            UiAction::CloseGame => self.games.selected = None,
            UiAction::SetGameTab(tab) => self.games.tab = tab,
            UiAction::SetLook(look) => self.look = look,
            UiAction::SetTheme(theme) => self.theme = theme,
            UiAction::SetPalette(palette) => self.palette = palette,
            UiAction::SetDetail(detail) => self.detail = detail,
            UiAction::SetNav(nav) => self.nav = nav,
            UiAction::SetScope(scope) => self.scope = scope,
            UiAction::OpenTodayOptions => self.today.open = true,
            UiAction::CloseTodayOptions => self.today.open = false,
            UiAction::SetTodayView(view) => self.today.view = view,
            UiAction::SetPace(pace) => {
                self.today.pace = pace;
                if pace != TodayPace::Focus {
                    self.today.focus_game = None;
                }
            }
            UiAction::SetFocusGame(game) => {
                self.today.pace = TodayPace::Focus;
                self.today.focus_game = game;
            }
            UiAction::SetBudget(budget) => self.today.budget = budget,
            UiAction::SetAway(until) => self.today.away_until = until,
            UiAction::ToggleWidget(widget) => {
                if let Some(at) = self.today.widgets.iter().position(|shown| *shown == widget) {
                    self.today.widgets.remove(at);
                } else {
                    self.today.widgets.push(widget);
                }
            }
            UiAction::ToggleWidgetsOpen => self.today.widgets_open = !self.today.widgets_open,
            UiAction::SetCalendarMode(mode) => self.calendar.mode = mode,
            UiAction::ToggleCalendarGame(id) => {
                if !self.calendar.hidden_games.remove(&id) {
                    self.calendar.hidden_games.insert(id);
                }
            }
            UiAction::ShowAllCalendarGames => self.calendar.hidden_games.clear(),
            UiAction::SetBacklogQuery(query) => self.backlog.query = query,
            UiAction::SetBacklogFilter(filter) => self.backlog.filter = filter,
            UiAction::SetBacklogProgress(progress) => {
                self.backlog.progress = progress;
                self.backlog.progress_open = false;
            }
            UiAction::ToggleBacklogProgressOpen => self.backlog.progress_open = !self.backlog.progress_open,
            UiAction::ToggleBacklogExpanded(id) => {
                if !self.backlog.expanded.remove(&id) {
                    self.backlog.expanded.insert(id);
                }
            }
            UiAction::SetSettingsSection(section) => self.settings_section = section,
            UiAction::BeginEnergyEdit(id) => self.editing_energy = Some(id),
            UiAction::EndEnergyEdit => self.editing_energy = None,
            UiAction::PushToast(tone, text) => {
                self.next_toast += 1;
                self.toasts.push(Toast {
                    id: self.next_toast,
                    tone,
                    text,
                });
                let overflow = self.toasts.len().saturating_sub(MAX_TOASTS);
                self.toasts.drain(..overflow);
            }
            UiAction::DismissToast(id) => self.toasts.retain(|toast| toast.id != id),
        }
        before != self.persisted()
    }

    /// The state with session-only fields cleared: what a shell persists.
    pub fn persisted(&self) -> UiState {
        UiState {
            today: TodayOptionsState {
                open: false,
                widgets_open: false,
                ..self.today.clone()
            },
            backlog: BacklogState {
                progress_open: false,
                ..self.backlog.clone()
            },
            editing_energy: None,
            toasts: Vec::new(),
            next_toast: 0,
            ..self.clone()
        }
    }

    pub fn widget_shown(&self, widget: TodayWidget) -> bool {
        self.today.widgets.contains(&widget)
    }
}

/// What the backend made of an intent.
#[derive(Clone, Debug, PartialEq)]
pub enum Dispatch {
    /// Done as shown: keep the optimistic edit.
    Applied,
    /// Underway; the host will write the authoritative snapshot when it lands.
    Pending,
    /// The backend's own snapshot, replacing the optimistic one.
    Replace(Box<Snapshot>),
    /// Refused: the optimistic edit is undone and the reason shown as a toast.
    Rejected(String),
}

/// The bridge to a real backend. A desktop shell implements it over
/// `memoria-core` / `memoria-host` / `memoria-sync`; a phone over the same
/// crates through its own host. Every method has a default, so a shell
/// implements only what it supports.
pub trait MemoriaActions {
    /// A change the player asked for, already applied optimistically to the snapshot.
    fn dispatch(&self, intent: &Intent) -> Dispatch {
        let _ = intent;
        Dispatch::Applied
    }

    /// A persisted preference changed: look, theme, palette, filters. Store it.
    fn ui_changed(&self, state: &UiState) {
        let _ = state;
    }

    /// The player opened a link (a game's site, a code page).
    fn open_url(&self, url: &str) {
        let _ = url;
    }
}

/// A backend that accepts everything as shown: demos, previews and tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalActions;

impl MemoriaActions for LocalActions {}

/// A shared, comparable handle to a shell's [`MemoriaActions`], fit for props and context.
#[derive(Clone)]
pub struct ActionsHandle(Rc<dyn MemoriaActions>);

impl ActionsHandle {
    pub fn new(actions: impl MemoriaActions + 'static) -> Self {
        Self(Rc::new(actions))
    }

    pub fn from_rc(actions: Rc<dyn MemoriaActions>) -> Self {
        Self(actions)
    }
}

impl Default for ActionsHandle {
    fn default() -> Self {
        Self::new(LocalActions)
    }
}

impl std::ops::Deref for ActionsHandle {
    type Target = dyn MemoriaActions;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl PartialEq for ActionsHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for ActionsHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ActionsHandle")
    }
}

/// Which demo snapshot to show: first run, a light roster, or every surface filled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DemoDataset {
    Empty,
    Starter,
    #[default]
    Full,
}

impl DemoDataset {
    /// The demo snapshot at `now`.
    pub fn snapshot(self, now: Millis) -> Snapshot {
        crate::demo::snapshot(self, now)
    }
}
