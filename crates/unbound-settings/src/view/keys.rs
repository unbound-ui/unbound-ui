use unbound_app::settings::select_option_key;
use unbound_app::{const_fnv1a_hash, mix_key};
use unbound_gpu::PresentSyncMode;
use unbound_math::Color;
use unbound_platform::{FrameRateCap, InteractiveFrameRateCap};
use unbound_theme::{
    AccentBrand, DateFormatPreference, DateTimeRegionPolicy, TimeClockPreference,
    TimeSecondsPreference,
};

use crate::module::BuiltinSettingsModule;

pub(crate) const ACTION_TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
pub(crate) const ACTION_TAG: u64 = 0x5E77_0000_0000_0000;

pub(crate) const KIND_NAV_MODULE: u16 = 0x0001;
pub(crate) const KIND_SEARCH_HIT: u16 = 0x0002;
pub(crate) const KIND_NAV_BACK: u16 = 0x0003;
pub(crate) const KIND_COMPOSITE_BUILTIN_DRILL_IN: u16 = 0x0004;
pub(crate) const KIND_THEME_PREF: u16 = 0x0010;
pub(crate) const KIND_BACKDROP: u16 = 0x0012;
pub(crate) const KIND_SURFACE_STYLE: u16 = 0x0019;
pub(crate) const KIND_ACCENT_SYSTEM: u16 = 0x0013;
pub(crate) const KIND_ACCENT_BRAND: u16 = 0x0014;
pub(crate) const KIND_ACCENT_PALETTE: u16 = 0x0015;
pub(crate) const KIND_ACCENT_RECENT: u16 = 0x0016;
pub(crate) const KIND_ACCENT_HEX_APPLY: u16 = 0x0017;
pub(crate) const KIND_TITLE_BAR_ACCENT: u16 = 0x0018;
pub(crate) const KIND_BG_MODE: u16 = 0x0020;
pub(crate) const KIND_BG_BROWSE_PICTURE: u16 = 0x0021;
pub(crate) const KIND_BG_RECENT_PICTURE: u16 = 0x0022;
pub(crate) const KIND_BG_FIT: u16 = 0x0023;
pub(crate) const KIND_BG_OPACITY_PRESET: u16 = 0x0024;
pub(crate) const KIND_BG_SCRIM_PRESET: u16 = 0x0025;
pub(crate) const KIND_BG_SOLID_PALETTE: u16 = 0x0026;
pub(crate) const KIND_BG_SOLID_HEX_APPLY: u16 = 0x0027;
pub(crate) const KIND_BG_BROWSE_FOLDER: u16 = 0x0028;
pub(crate) const KIND_BG_SLIDESHOW_INTERVAL: u16 = 0x0029;
pub(crate) const KIND_BG_SLIDESHOW_SHUFFLE: u16 = 0x002A;
pub(crate) const KIND_BG_BROWSE_VIDEO: u16 = 0x002B;
pub(crate) const KIND_BG_BLUR_PRESET: u16 = 0x002C;
pub(crate) const KIND_BG_LIVE_MOTION_SYNC_ACCENT: u16 = 0x002D;
pub(crate) const KIND_BG_LIVE_MOTION_ROTATE_3D: u16 = 0x002E;
pub(crate) const KIND_BG_LIVE_MOTION_SLOW_UNFOCUSED: u16 = 0x002F;
pub(crate) const KIND_UI_SCALE_STEP: u16 = 0x0030;
pub(crate) const KIND_UI_SCALE_PRESET: u16 = 0x0031;
pub(crate) const KIND_UI_FONT_PRESET: u16 = 0x0032;
pub(crate) const KIND_MONO_FONT_PRESET: u16 = 0x0033;
pub(crate) const KIND_FONT_SCALE_PRESET: u16 = 0x0034;
pub(crate) const KIND_LOW_LATENCY_INTERACTION: u16 = 0x0035;
pub(crate) const KIND_BG_SOLID_PICKER_TOGGLE: u16 = 0x0036;
pub(crate) const KIND_BG_LM_PICKER_TOGGLE: u16 = 0x0037;
pub(crate) const KIND_BG_LM_PALETTE: u16 = 0x0038;
pub(crate) const KIND_BG_LM_HEX_APPLY: u16 = 0x0039;
pub(crate) const KIND_LOCALE_SELECT: u16 = 0x0040;
pub(crate) const KIND_ANIM_SPEED_PRESET: u16 = 0x0050;
pub(crate) const KIND_REDUCED_MOTION: u16 = 0x0051;
pub(crate) const KIND_ANIMATIONS_MASTER: u16 = 0x0052;
pub(crate) const KIND_MOTION_CATEGORY_TOGGLE: u16 = 0x0053;
pub(crate) const KIND_RESET_MODULE: u16 = 0x0060;
pub(crate) const KIND_RESET_ALL: u16 = 0x0061;
pub(crate) const KIND_INPUT_FIELD: u16 = 0x0070;
pub(crate) const KIND_UPDATE_CHECK: u16 = 0x0080;
pub(crate) const KIND_UPDATE_DOWNLOAD: u16 = 0x0081;
pub(crate) const KIND_UPDATE_CANCEL: u16 = 0x0082;
pub(crate) const KIND_UPDATE_RESTART: u16 = 0x0083;
pub(crate) const KIND_UPDATE_AUTO_CHECK: u16 = 0x0084;
pub(crate) const KIND_UPDATE_APPLY_ON_EXIT: u16 = 0x0085;
pub(crate) const KIND_UPDATE_OPEN_NETWORK: u16 = 0x0086;
pub(crate) const KIND_UPDATE_PAUSE: u16 = 0x0087;
pub(crate) const KIND_UPDATE_RESUME: u16 = 0x0088;
pub(crate) const KIND_UPDATE_COPY_LINK: u16 = 0x0089;
pub(crate) const KIND_UPDATE_OPEN_LINK: u16 = 0x008A;
pub(crate) const KIND_UPDATE_INSTALL_LOCAL_PACKAGE: u16 = 0x008B;
pub(crate) const KIND_UPDATE_AUTO_DOWNLOAD: u16 = 0x008C;
pub(crate) const KIND_NETWORK_SAVE: u16 = 0x0090;
pub(crate) const KIND_NETWORK_DISCARD: u16 = 0x0091;
pub(crate) const KIND_NETWORK_IMPORT: u16 = 0x0092;
pub(crate) const KIND_NETWORK_EXPORT: u16 = 0x0093;
pub(crate) const KIND_NETWORK_DETECT_PROXY: u16 = 0x0094;
pub(crate) const KIND_NETWORK_TEST_CONN: u16 = 0x0095;
pub(crate) const KIND_NETWORK_PROBE_ALL: u16 = 0x0096;
pub(crate) const KIND_NETWORK_SORT_LATENCY: u16 = 0x0097;
pub(crate) const KIND_NETWORK_ADD_SKELETON: u16 = 0x0098;
pub(crate) const KIND_NETWORK_APPLY_PROXY_TEXT: u16 = 0x0099;
pub(crate) const KIND_NETWORK_RESTORE_BUILTIN_MIRRORS: u16 = 0x009A;
pub(crate) const KIND_MIRROR_TOGGLE_ENABLED: u16 = 0x00A0;
pub(crate) const KIND_MIRROR_TOGGLE_MODE: u16 = 0x00A1;
pub(crate) const KIND_MIRROR_TOGGLE_BYPASS: u16 = 0x00A4;
pub(crate) const KIND_MIRROR_TOGGLE_FALLBACK: u16 = 0x00A5;
pub(crate) const KIND_MIRROR_PROBE_ONE: u16 = 0x00A6;
pub(crate) const KIND_MIRROR_REMOVE: u16 = 0x00A7;
pub(crate) const KIND_MIRROR_TOGGLE_EXPANDED: u16 = 0x00A8;
pub(crate) const KIND_MIRROR_UNDO_REMOVE: u16 = 0x00A9;
pub(crate) const KIND_MIRROR_RULE_NAME_INPUT: u16 = 0x00AA;
pub(crate) const KIND_MIRROR_RULE_HOSTS_INPUT: u16 = 0x00AB;
pub(crate) const KIND_MIRROR_RULE_TARGET_INPUT: u16 = 0x00AC;
pub(crate) const KIND_MIRROR_TOGGLE_EXPANDED_ID: u16 = 0x00AD;
pub(crate) const KIND_MIRROR_RULE_MODE_SELECT_ID: u16 = 0x00AE;
pub(crate) const KIND_PROMPT_DECISION_CLEAR_ONE: u16 = 0x00B0;
pub(crate) const KIND_PROMPT_DECISION_CLEAR_ALL: u16 = 0x00B1;
pub(crate) const KIND_DEVTOOLS_OPEN: u16 = 0x00B2;
pub(crate) const KIND_INSTALL_ARTIFACT_REFRESH: u16 = 0x00C0;
pub(crate) const KIND_INSTALL_ARTIFACT_TOGGLE: u16 = 0x00C1;
pub(crate) const KIND_INSTALL_ARTIFACT_REPAIR: u16 = 0x00C2;
pub(crate) const KIND_INSTALL_ARTIFACT_APPLY_BATCH: u16 = 0x00C3;
pub(crate) const KIND_INSTALL_ARTIFACT_DISCARD_PENDING: u16 = 0x00C4;
pub(crate) const KIND_DECLARATIVE_TOGGLE: u16 = 0x00D0;
pub(crate) const KIND_DECLARATIVE_RESET_ITEM: u16 = 0x00D1;
pub(crate) const KIND_DECLARATIVE_NUMBER_DEC: u16 = 0x00D2;
pub(crate) const KIND_DECLARATIVE_NUMBER_INC: u16 = 0x00D3;
pub(crate) const KIND_DECLARATIVE_EXPANDER: u16 = 0x00D4;
pub(crate) const KIND_DECLARATIVE_CONTROL: u16 = 0x00D5;
pub(crate) const KIND_DECLARATIVE_ACTION: u16 = 0x00D6;
pub(crate) const KIND_PAGE_FOOTER_ACTION: u16 = 0x00E0;
pub(crate) const KIND_SOFT_RESTART: u16 = 0x00E1;
pub(crate) const KIND_MODAL_ACTION: u16 = 0x00E2;
pub(crate) const KIND_ACCENT_RECENT_CLEAR: u16 = 0x001B;
pub(crate) const KIND_BG_RECENT_PICTURE_REMOVE: u16 = 0x003A;
pub(crate) const KIND_BG_RECENT_PICTURE_CLEAR: u16 = 0x003B;
pub(crate) const KIND_BG_SLIDESHOW_NEXT: u16 = 0x003C;
pub(crate) const KIND_SEARCH_CLEAR: u16 = 0x003D;
pub(crate) const KIND_SHORTCUT_UNBIND_ONE: u16 = 0x00F0;
pub(crate) const KIND_SHORTCUT_RESET_ONE: u16 = 0x00F1;
pub(crate) const KIND_SHORTCUT_IMPORT_OPEN: u16 = 0x00F2;

pub const SETTINGS_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 1);
pub const SETTINGS_ACCENT_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 2);
pub const SETTINGS_BG_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 3);
pub const SETTINGS_PROXY_HOST_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 4);
pub const SETTINGS_PROXY_PORT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 5);
pub const SETTINGS_PROXY_BYPASS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 6);
pub const SETTINGS_ACCENT_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 7);
pub const SETTINGS_UPDATE_LOCAL_PACKAGE_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 8);
pub const SETTINGS_UPDATE_LOCAL_SHA256_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 9);
pub const SETTINGS_SLIDER_CORNER_N_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 10);
pub const SETTINGS_BG_PICTURE_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 11);
pub const SETTINGS_BG_SLIDESHOW_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 12);
pub const SETTINGS_BG_VIDEO_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 13);
pub const SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 14);
pub const SETTINGS_CORNER_PREVIEW_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 15);
pub(crate) const CORNER_PREVIEW_STACK_BREAKPOINT: f32 = 640.0;
pub const SETTINGS_SEARCH_DROPDOWN_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 16);
pub const SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 17);
pub const SETTINGS_SLIDER_OUTLINE_WIDTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 18);
pub const SETTINGS_SLIDER_OUTLINE_GAP_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 19);
pub const SETTINGS_SLIDER_LOADING_DELAY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 20);
pub const SETTINGS_SLIDER_TAB_FIXED_WIDTH_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 21);
pub const SETTINGS_BG_SOLID_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 22);
pub const SETTINGS_BG_LM_COLOR_PICKER_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 23);
pub const SETTINGS_BG_LM_HEX_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 24);
pub const SETTINGS_SLIDER_BG_LIVE_MOTION_DENSITY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 25);
pub const SETTINGS_SLIDER_BG_LIVE_MOTION_SPEED_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 26);
pub const SETTINGS_SLIDER_BG_OPACITY_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 27);
pub const SETTINGS_SLIDER_BG_BLUR_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 28);
pub const SETTINGS_SLIDER_BG_SCRIM_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 29);
pub const TAB_FIXED_WIDTH_UI_STEP_DP: f32 = 10.0;
pub const MAX_LOADING_DELAY_UI_MS: u32 = 1000;
pub const LOADING_DELAY_UI_STEP_MS: u32 = 50;
pub const SETTINGS_BREADCRUMB_HEADER_KEY: u64 = encode_action_key(KIND_NAV_BACK, 1);
pub const SETTINGS_PAGE_TRANSITION_KEY: u64 = encode_action_key(KIND_NAV_BACK, 2);

pub(crate) const KIND_SELECT_DROPDOWN: u16 = 0x0071;
pub(crate) const KIND_EXPANDER_TOGGLE: u16 = 0x0072;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinSelect {
    Theme,
    Backdrop,
    AccentMode,
    BgMode,
    BgFit,
    BgOpacity,
    BgScrim,
    SlideshowInterval,
    UiScale,
    UiFont,
    MonoFont,
    FontScale,
    AnimSpeed,
    ReducedMotion,
    NetworkProfile,
    ProxyMode,
    ProxyProtocol,
    NetworkTimeout,
    UpdateChannel,
    SurfaceStyle,
    BgBlur,
    WindowClose,
    DevToolsPolicy,
    CornerPreset,
    CornerScale,
    MirrorRouting,
    FocusPolicy,
    DateTimeRegion,
    DateFormat,
    ClockFormat,
    SecondsDisplay,
    TabWidthMode,
    BaseFrameCap,
    InteractiveFrameCap,
    PresentSyncMode,
    UnfocusedIdleFps,
    OutlineWidth,
    OutlineGap,
    DownloadMode,
    PageBgMode,
    BgSource,
    BgLiveMotionPreset,
    BgLiveMotionDimension,
}

impl BuiltinSelect {
    pub const ALL: &'static [Self] = &[
        Self::Theme,
        Self::Backdrop,
        Self::AccentMode,
        Self::BgMode,
        Self::BgFit,
        Self::BgOpacity,
        Self::BgScrim,
        Self::SlideshowInterval,
        Self::UiScale,
        Self::UiFont,
        Self::MonoFont,
        Self::FontScale,
        Self::AnimSpeed,
        Self::ReducedMotion,
        Self::NetworkProfile,
        Self::ProxyMode,
        Self::ProxyProtocol,
        Self::NetworkTimeout,
        Self::UpdateChannel,
        Self::SurfaceStyle,
        Self::BgBlur,
        Self::WindowClose,
        Self::DevToolsPolicy,
        Self::CornerPreset,
        Self::CornerScale,
        Self::MirrorRouting,
        Self::FocusPolicy,
        Self::DateTimeRegion,
        Self::DateFormat,
        Self::ClockFormat,
        Self::SecondsDisplay,
        Self::TabWidthMode,
        Self::BaseFrameCap,
        Self::InteractiveFrameCap,
        Self::PresentSyncMode,
        Self::UnfocusedIdleFps,
        Self::OutlineWidth,
        Self::OutlineGap,
        Self::DownloadMode,
        Self::PageBgMode,
        Self::BgSource,
        Self::BgLiveMotionPreset,
        Self::BgLiveMotionDimension,
    ];

    #[must_use]
    pub const fn action_key(self) -> u64 {
        let slot: u32 = match self {
            Self::Theme => 1,
            Self::Backdrop => 2,
            Self::AccentMode => 3,
            Self::BgMode => 4,
            Self::BgFit => 5,
            Self::BgOpacity => 6,
            Self::BgScrim => 7,
            Self::SlideshowInterval => 8,
            Self::UiScale => 9,
            Self::UiFont => 10,
            Self::MonoFont => 11,
            Self::FontScale => 12,
            Self::AnimSpeed => 14,
            Self::ReducedMotion => 15,
            Self::NetworkProfile => 16,
            Self::ProxyMode => 17,
            Self::ProxyProtocol => 18,
            Self::NetworkTimeout => 19,
            Self::UpdateChannel => 20,
            Self::SurfaceStyle => 22,
            Self::BgBlur => 23,
            Self::WindowClose => 24,
            Self::DevToolsPolicy => 25,
            Self::CornerPreset => 26,
            Self::CornerScale => 27,
            Self::MirrorRouting => 28,
            Self::FocusPolicy => 35,
            Self::DateTimeRegion => 36,
            Self::DateFormat => 37,
            Self::ClockFormat => 38,
            Self::SecondsDisplay => 39,
            Self::TabWidthMode => 40,
            Self::BaseFrameCap => 41,
            Self::InteractiveFrameCap => 42,
            Self::PresentSyncMode => 43,
            Self::UnfocusedIdleFps => 44,
            Self::OutlineWidth => 45,
            Self::OutlineGap => 46,
            Self::DownloadMode => 47,
            Self::PageBgMode => 49,
            Self::BgLiveMotionPreset => 50,
            Self::BgLiveMotionDimension => 54,
            Self::BgSource => 55,
        };
        encode_action_key(KIND_SELECT_DROPDOWN, slot << 16)
    }

    #[must_use]
    pub const fn option_count(self) -> usize {
        match self {
            Self::Theme => 4,
            Self::Backdrop => 4,
            Self::AccentMode => 2,
            Self::BgMode => 6,
            Self::BgFit => 6,
            Self::BgOpacity => BG_OPACITY_PRESETS.len(),
            Self::BgScrim => BG_SCRIM_PRESETS.len(),
            Self::SlideshowInterval => SLIDESHOW_INTERVAL_PRESETS.len(),
            Self::UiScale => UI_SCALE_DROPDOWN_PRESETS.len(),
            Self::UiFont => UI_FONT_PRESETS.len(),
            Self::MonoFont => MONO_FONT_PRESETS.len(),
            Self::FontScale => FONT_SCALE_PRESETS.len(),
            Self::AnimSpeed => ANIMATION_SPEED_PRESETS.len(),
            Self::ReducedMotion => 3,
            Self::NetworkProfile => 2,
            Self::ProxyMode => 3,
            Self::ProxyProtocol => 3,
            Self::NetworkTimeout => NETWORK_TIMEOUT_PRESETS.len(),
            Self::UpdateChannel => 2,
            Self::SurfaceStyle => 4,
            Self::BgBlur => BG_BLUR_PRESETS.len(),
            Self::WindowClose => 3,
            Self::DevToolsPolicy => 3,
            Self::CornerPreset => 5,
            Self::CornerScale => 4,
            Self::MirrorRouting => 3,
            Self::FocusPolicy => 2,
            Self::DateTimeRegion => DateTimeRegionPolicy::ALL.len(),
            Self::DateFormat => DateFormatPreference::ALL.len(),
            Self::ClockFormat => TimeClockPreference::ALL.len(),
            Self::SecondsDisplay => TimeSecondsPreference::ALL.len(),
            Self::TabWidthMode => 2,
            Self::BaseFrameCap => BASE_FRAME_RATE_CAP_PRESETS.len(),
            Self::InteractiveFrameCap => INTERACTIVE_FRAME_RATE_CAP_PRESETS.len(),
            Self::PresentSyncMode => PRESENT_SYNC_MODE_PRESETS.len(),
            Self::UnfocusedIdleFps => UNFOCUSED_IDLE_FPS_PRESETS.len(),
            Self::OutlineWidth => OUTLINE_PRIMARY_WIDTH_PRESETS.len() + 1,
            Self::OutlineGap => OUTLINE_OUTSET_GAP_PRESETS.len() + 1,
            Self::DownloadMode => 2,
            Self::PageBgMode => 2,
            Self::BgSource => 2,
            Self::BgLiveMotionPreset => unbound_theme::LIVE_MOTION_PRESET_IDS.len(),
            Self::BgLiveMotionDimension => 2,
        }
    }

    #[must_use]
    pub const fn from_action_key(key: u64) -> Option<Self> {
        let Some((kind, payload)) = decode_action_key(key) else {
            return None;
        };
        if kind != KIND_SELECT_DROPDOWN || (payload & 0xFFFF) != 0 {
            return None;
        }
        match payload >> 16 {
            1 => Some(Self::Theme),
            2 => Some(Self::Backdrop),
            3 => Some(Self::AccentMode),
            4 => Some(Self::BgMode),
            5 => Some(Self::BgFit),
            6 => Some(Self::BgOpacity),
            7 => Some(Self::BgScrim),
            8 => Some(Self::SlideshowInterval),
            9 => Some(Self::UiScale),
            10 => Some(Self::UiFont),
            11 => Some(Self::MonoFont),
            12 => Some(Self::FontScale),
            14 => Some(Self::AnimSpeed),
            15 => Some(Self::ReducedMotion),
            16 => Some(Self::NetworkProfile),
            17 => Some(Self::ProxyMode),
            18 => Some(Self::ProxyProtocol),
            19 => Some(Self::NetworkTimeout),
            20 => Some(Self::UpdateChannel),
            22 => Some(Self::SurfaceStyle),
            23 => Some(Self::BgBlur),
            24 => Some(Self::WindowClose),
            25 => Some(Self::DevToolsPolicy),
            26 => Some(Self::CornerPreset),
            27 => Some(Self::CornerScale),
            28 => Some(Self::MirrorRouting),
            35 => Some(Self::FocusPolicy),
            36 => Some(Self::DateTimeRegion),
            37 => Some(Self::DateFormat),
            38 => Some(Self::ClockFormat),
            39 => Some(Self::SecondsDisplay),
            40 => Some(Self::TabWidthMode),
            41 => Some(Self::BaseFrameCap),
            42 => Some(Self::InteractiveFrameCap),
            43 => Some(Self::PresentSyncMode),
            44 => Some(Self::UnfocusedIdleFps),
            45 => Some(Self::OutlineWidth),
            46 => Some(Self::OutlineGap),
            47 => Some(Self::DownloadMode),
            49 => Some(Self::PageBgMode),
            50 => Some(Self::BgLiveMotionPreset),
            54 => Some(Self::BgLiveMotionDimension),
            55 => Some(Self::BgSource),
            _ => None,
        }
    }

    #[must_use]
    pub fn decode_option_index(self, option_key: u64) -> Option<usize> {
        let select_key = self.action_key();
        (0..self.option_count()).find(|&idx| select_option_key(select_key, idx) == option_key)
    }

    #[must_use]
    pub fn decode_option_key(option_key: u64) -> Option<(Self, usize)> {
        Self::ALL.iter().copied().find_map(|select| {
            select
                .decode_option_index(option_key)
                .map(|idx| (select, idx))
        })
    }
}

pub const SETTINGS_SELECT_THEME_KEY: u64 = BuiltinSelect::Theme.action_key();
pub const SETTINGS_THEME_CARD_DARK_KEY: u64 = encode_action_key(KIND_THEME_PREF, 2);
pub const SETTINGS_THEME_CARD_LIGHT_KEY: u64 = encode_action_key(KIND_THEME_PREF, 1);
pub const SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY: u64 = encode_action_key(KIND_THEME_PREF, 3);
pub const SETTINGS_THEME_CARD_SYSTEM_KEY: u64 = encode_action_key(KIND_THEME_PREF, 0);
pub const SETTINGS_SELECT_BACKDROP_KEY: u64 = BuiltinSelect::Backdrop.action_key();
pub const SETTINGS_SELECT_ACCENT_MODE_KEY: u64 = BuiltinSelect::AccentMode.action_key();
pub const SETTINGS_SELECT_BG_MODE_KEY: u64 = BuiltinSelect::BgMode.action_key();
pub const SETTINGS_SELECT_PAGE_BG_MODE_KEY: u64 = BuiltinSelect::PageBgMode.action_key();
pub const SETTINGS_SELECT_BG_FIT_KEY: u64 = BuiltinSelect::BgFit.action_key();
pub const SETTINGS_SELECT_BG_OPACITY_KEY: u64 = BuiltinSelect::BgOpacity.action_key();
pub const SETTINGS_SELECT_BG_SCRIM_KEY: u64 = BuiltinSelect::BgScrim.action_key();
pub const SETTINGS_SELECT_SLIDESHOW_INTERVAL_KEY: u64 =
    BuiltinSelect::SlideshowInterval.action_key();
pub const SETTINGS_SELECT_UI_SCALE_KEY: u64 = BuiltinSelect::UiScale.action_key();
pub const SETTINGS_SELECT_UI_FONT_KEY: u64 = BuiltinSelect::UiFont.action_key();
pub const SETTINGS_SELECT_CJK_FONT_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 56 << 16);
pub const SETTINGS_SELECT_MONO_FONT_KEY: u64 = BuiltinSelect::MonoFont.action_key();
pub const SETTINGS_SELECT_FONT_SCALE_KEY: u64 = BuiltinSelect::FontScale.action_key();
pub const SETTINGS_SELECT_LOCALE_KEY: u64 = encode_action_key(KIND_SELECT_DROPDOWN, 13 << 16);
pub const SETTINGS_SELECT_ANIM_SPEED_KEY: u64 = BuiltinSelect::AnimSpeed.action_key();
pub const SETTINGS_SELECT_REDUCED_MOTION_KEY: u64 = BuiltinSelect::ReducedMotion.action_key();
pub const SETTINGS_SELECT_NETWORK_PROFILE_KEY: u64 = BuiltinSelect::NetworkProfile.action_key();
pub const SETTINGS_SELECT_PROXY_MODE_KEY: u64 = BuiltinSelect::ProxyMode.action_key();
pub const SETTINGS_SELECT_PROXY_PROTOCOL_KEY: u64 = BuiltinSelect::ProxyProtocol.action_key();
pub const SETTINGS_SELECT_NETWORK_TIMEOUT_KEY: u64 = BuiltinSelect::NetworkTimeout.action_key();
pub const SETTINGS_SELECT_UPDATE_CHANNEL_KEY: u64 = BuiltinSelect::UpdateChannel.action_key();
pub const SETTINGS_SELECT_SURFACE_STYLE_KEY: u64 = BuiltinSelect::SurfaceStyle.action_key();
pub const SETTINGS_SELECT_BG_BLUR_KEY: u64 = BuiltinSelect::BgBlur.action_key();
pub const SETTINGS_SELECT_WINDOW_CLOSE_KEY: u64 = BuiltinSelect::WindowClose.action_key();
pub const SETTINGS_SELECT_DEVTOOLS_POLICY_KEY: u64 = BuiltinSelect::DevToolsPolicy.action_key();
pub const SETTINGS_SELECT_CORNER_PRESET_KEY: u64 = BuiltinSelect::CornerPreset.action_key();
pub const SETTINGS_SELECT_CORNER_SCALE_KEY: u64 = BuiltinSelect::CornerScale.action_key();
pub const SETTINGS_SELECT_MIRROR_ROUTING_KEY: u64 = BuiltinSelect::MirrorRouting.action_key();
pub const SETTINGS_SELECT_MIRROR_PRESET_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 29 << 16);
pub const SETTINGS_SELECT_FOCUS_POLICY_KEY: u64 = BuiltinSelect::FocusPolicy.action_key();
pub const SETTINGS_SELECT_DATE_TIME_REGION_KEY: u64 = BuiltinSelect::DateTimeRegion.action_key();
pub const SETTINGS_SELECT_DATE_FORMAT_KEY: u64 = BuiltinSelect::DateFormat.action_key();
pub const SETTINGS_SELECT_CLOCK_FORMAT_KEY: u64 = BuiltinSelect::ClockFormat.action_key();
pub const SETTINGS_SELECT_SECONDS_DISPLAY_KEY: u64 = BuiltinSelect::SecondsDisplay.action_key();
pub const SETTINGS_SELECT_TAB_WIDTH_MODE_KEY: u64 = BuiltinSelect::TabWidthMode.action_key();
pub const SETTINGS_SELECT_BASE_FRAME_CAP_KEY: u64 = BuiltinSelect::BaseFrameCap.action_key();
pub const SETTINGS_SELECT_INTERACTIVE_FRAME_CAP_KEY: u64 =
    BuiltinSelect::InteractiveFrameCap.action_key();
pub const SETTINGS_SELECT_PRESENT_SYNC_MODE_KEY: u64 = BuiltinSelect::PresentSyncMode.action_key();
pub const SETTINGS_SELECT_UNFOCUSED_IDLE_FPS_KEY: u64 =
    BuiltinSelect::UnfocusedIdleFps.action_key();
pub const SETTINGS_SELECT_OUTLINE_WIDTH_KEY: u64 = BuiltinSelect::OutlineWidth.action_key();
pub const SETTINGS_SELECT_OUTLINE_GAP_KEY: u64 = BuiltinSelect::OutlineGap.action_key();
pub const SETTINGS_SELECT_DOWNLOAD_MODE_KEY: u64 = BuiltinSelect::DownloadMode.action_key();
pub const SETTINGS_SELECT_DOWNLOAD_THREADS_KEY: u64 =
    encode_action_key(KIND_SELECT_DROPDOWN, 48 << 16);
pub const SETTINGS_SELECT_BG_SOURCE_KEY: u64 = BuiltinSelect::BgSource.action_key();
pub const SETTINGS_SELECT_BG_LIVE_MOTION_PRESET_KEY: u64 =
    BuiltinSelect::BgLiveMotionPreset.action_key();
pub const SETTINGS_SELECT_BG_LIVE_MOTION_DIMENSION_KEY: u64 =
    BuiltinSelect::BgLiveMotionDimension.action_key();
pub const SETTINGS_MIRROR_RULES_LIST_KEY: u64 = encode_action_key(KIND_EXPANDER_TOGGLE, 100);
pub const SETTINGS_MIRROR_UNDO_REMOVE_KEY: u64 = encode_action_key(KIND_MIRROR_UNDO_REMOVE, 0);
pub const SETTINGS_PROMPT_CLEAR_ALL_KEY: u64 = encode_action_key(KIND_PROMPT_DECISION_CLEAR_ALL, 0);
pub const SETTINGS_DEVTOOLS_OPEN_KEY: u64 = encode_action_key(KIND_DEVTOOLS_OPEN, 0);
pub const SETTINGS_INSTALL_ARTIFACT_REFRESH_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_REFRESH, 0);
pub const SETTINGS_INSTALL_ARTIFACT_APPLY_BATCH_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_APPLY_BATCH, 0);
pub const SETTINGS_INSTALL_ARTIFACT_DISCARD_PENDING_KEY: u64 =
    encode_action_key(KIND_INSTALL_ARTIFACT_DISCARD_PENDING, 0);

#[must_use]
pub const fn settings_install_artifact_toggle_key(idx: usize) -> u64 {
    encode_action_key(KIND_INSTALL_ARTIFACT_TOGGLE, idx as u32)
}

#[must_use]
pub const fn settings_install_artifact_repair_key(idx: usize) -> u64 {
    encode_action_key(KIND_INSTALL_ARTIFACT_REPAIR, idx as u32)
}

#[must_use]
pub const fn settings_prompt_decision_select_key(row_idx: usize) -> u64 {
    encode_action_key(KIND_SELECT_DROPDOWN, (100_u32 + (row_idx as u32)) << 16)
}

#[must_use]
pub const fn settings_prompt_decision_clear_key(row_idx: usize) -> u64 {
    encode_action_key(KIND_PROMPT_DECISION_CLEAR_ONE, row_idx as u32)
}
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinExpander {
    Accent,
    CornerSystem,
    OutlineFocus,
    Animations,
    Typography,
    FramePacing,
    NetworkAdvanced,
    NetworkMirrors,
    DragGuard,
    ReleaseNotes,
    ManualDownload,
    LocalPackage,
}

impl BuiltinExpander {
    pub const ALL: &'static [Self] = &[
        Self::Accent,
        Self::CornerSystem,
        Self::OutlineFocus,
        Self::Animations,
        Self::Typography,
        Self::FramePacing,
        Self::NetworkAdvanced,
        Self::NetworkMirrors,
        Self::DragGuard,
        Self::ReleaseNotes,
        Self::ManualDownload,
        Self::LocalPackage,
    ];

    #[must_use]
    pub const fn action_key(self) -> u64 {
        match self {
            Self::Accent => encode_action_key(KIND_EXPANDER_TOGGLE, 1),
            Self::ReleaseNotes => encode_action_key(KIND_EXPANDER_TOGGLE, 2),
            Self::ManualDownload => encode_action_key(KIND_EXPANDER_TOGGLE, 3),
            Self::LocalPackage => encode_action_key(KIND_EXPANDER_TOGGLE, 4),
            Self::CornerSystem => encode_action_key(KIND_EXPANDER_TOGGLE, 5),
            Self::Animations => encode_action_key(KIND_EXPANDER_TOGGLE, 6),
            Self::OutlineFocus => encode_action_key(KIND_EXPANDER_TOGGLE, 7),
            Self::FramePacing => encode_action_key(KIND_EXPANDER_TOGGLE, 8),
            Self::NetworkAdvanced => encode_action_key(KIND_EXPANDER_TOGGLE, 9),
            Self::NetworkMirrors => encode_action_key(KIND_EXPANDER_TOGGLE, 10),
            Self::DragGuard => encode_action_key(KIND_EXPANDER_TOGGLE, 11),
            Self::Typography => encode_action_key(KIND_EXPANDER_TOGGLE, 13),
        }
    }

    #[must_use]
    pub const fn section_id(self) -> &'static str {
        match self {
            Self::Accent => "appearance.accent",
            Self::CornerSystem => "appearance.corner_system",
            Self::OutlineFocus => "appearance.outline_focus",
            Self::Animations => "appearance.animations",
            Self::Typography => "display.typography",
            Self::FramePacing => "display.frame_pacing",
            Self::NetworkAdvanced => "network.advanced",
            Self::NetworkMirrors => "network.mirrors",
            Self::DragGuard => "input_and_search.drag_guard.advanced",
            Self::ReleaseNotes => "updates.release_notes",
            Self::ManualDownload => "updates.manual_download",
            Self::LocalPackage => "updates.local_package",
        }
    }

    #[must_use]
    pub const fn from_action_key(key: u64) -> Option<Self> {
        let Some((kind, payload)) = decode_action_key(key) else {
            return None;
        };
        if kind != KIND_EXPANDER_TOGGLE {
            return None;
        }
        match payload {
            1 => Some(Self::Accent),
            2 => Some(Self::ReleaseNotes),
            3 => Some(Self::ManualDownload),
            4 => Some(Self::LocalPackage),
            5 => Some(Self::CornerSystem),
            6 => Some(Self::Animations),
            7 => Some(Self::OutlineFocus),
            8 => Some(Self::FramePacing),
            9 => Some(Self::NetworkAdvanced),
            10 => Some(Self::NetworkMirrors),
            11 => Some(Self::DragGuard),
            13 => Some(Self::Typography),
            _ => None,
        }
    }
}

#[must_use]
pub fn is_builtin_expander_key(key: u64) -> bool {
    if BuiltinExpander::from_action_key(key).is_some() {
        return true;
    }
    matches!(
        decode_action_key(key),
        Some((
            KIND_MIRROR_TOGGLE_EXPANDED
                | KIND_MIRROR_TOGGLE_EXPANDED_ID
                | KIND_DECLARATIVE_EXPANDER,
            _
        ))
    )
}

pub const SETTINGS_EXPANDER_ACCENT_KEY: u64 = BuiltinExpander::Accent.action_key();
pub(crate) const KIND_NAV_DRAWER: u16 = 0x0073;
pub const SETTINGS_NAV_DRAWER_TOGGLE_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 1);
pub const SETTINGS_NAV_DRAWER_SCRIM_KEY: u64 = encode_action_key(KIND_NAV_DRAWER, 2);
pub const SETTINGS_EXPANDER_RELEASE_NOTES_KEY: u64 = BuiltinExpander::ReleaseNotes.action_key();
pub const SETTINGS_EXPANDER_MANUAL_DOWNLOAD_KEY: u64 = BuiltinExpander::ManualDownload.action_key();
pub const SETTINGS_EXPANDER_LOCAL_PACKAGE_KEY: u64 = BuiltinExpander::LocalPackage.action_key();
pub const SETTINGS_EXPANDER_CORNER_KEY: u64 = BuiltinExpander::CornerSystem.action_key();
pub const SETTINGS_EXPANDER_ANIMATIONS_KEY: u64 = BuiltinExpander::Animations.action_key();
pub const SETTINGS_EXPANDER_OUTLINE_FOCUS_KEY: u64 = BuiltinExpander::OutlineFocus.action_key();
pub const SETTINGS_EXPANDER_TYPOGRAPHY_KEY: u64 = BuiltinExpander::Typography.action_key();
pub const SETTINGS_EXPANDER_FRAME_PACING_KEY: u64 = BuiltinExpander::FramePacing.action_key();
pub const SETTINGS_EXPANDER_NETWORK_ADVANCED_KEY: u64 =
    BuiltinExpander::NetworkAdvanced.action_key();
pub const SETTINGS_EXPANDER_NETWORK_MIRRORS_KEY: u64 = BuiltinExpander::NetworkMirrors.action_key();
pub const SETTINGS_EXPANDER_DRAG_GUARD_KEY: u64 = BuiltinExpander::DragGuard.action_key();
pub const SETTINGS_SWITCH_LOW_LATENCY_INTERACTION_KEY: u64 =
    encode_action_key(KIND_LOW_LATENCY_INTERACTION, 0);
pub const SETTINGS_SWITCH_ANIMATIONS_MASTER_KEY: u64 = encode_action_key(KIND_ANIMATIONS_MASTER, 0);

#[must_use]
pub const fn settings_motion_category_speed_key(category: unbound_anim::MotionCategory) -> u64 {
    encode_action_key(
        KIND_SELECT_DROPDOWN,
        (30_u32 + (category.index() as u32)) << 16,
    )
}

#[must_use]
pub const fn settings_motion_category_toggle_key(category: unbound_anim::MotionCategory) -> u64 {
    encode_action_key(KIND_MOTION_CATEGORY_TOGGLE, category.index() as u32)
}

#[must_use]
pub const fn settings_mirror_rule_expander_key(idx: usize) -> u64 {
    encode_action_key(KIND_MIRROR_TOGGLE_EXPANDED, idx as u32)
}

#[must_use]
pub fn mirror_rule_key_hash(rule_id: &str) -> u64 {
    let trimmed = rule_id.trim();
    mix_key(const_fnv1a_hash(trimmed, 0, 0), 0x4D49_5252)
}

#[must_use]
pub fn settings_mirror_rule_expander_key_for_id(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_TOGGLE_EXPANDED_ID, h)
}

#[must_use]
pub fn settings_mirror_rule_name_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_NAME_INPUT, h)
}

#[must_use]
pub fn settings_mirror_rule_hosts_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_HOSTS_INPUT, h)
}

#[must_use]
pub fn settings_mirror_rule_target_input_key(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_TARGET_INPUT, h)
}

#[must_use]
pub const fn settings_mirror_rule_mode_select_key(idx: usize) -> u64 {
    encode_action_key(KIND_SELECT_DROPDOWN, (200_u32 + (idx as u32)) << 16)
}

#[must_use]
pub fn settings_mirror_rule_mode_select_key_for_id(rule_id: &str) -> u64 {
    let h = (mirror_rule_key_hash(rule_id) & 0xFFFF_FFFF) as u32;
    encode_action_key(KIND_MIRROR_RULE_MODE_SELECT_ID, h)
}

pub(crate) fn parse_mirror_hosts_csv(raw: &str) -> Vec<String> {
    raw.split([',', ';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

#[must_use]
pub fn mirror_rule_section_key(rule_id: &str, idx: usize) -> String {
    let trimmed = rule_id.trim();
    if trimmed.is_empty() {
        format!("network.mirror.idx-{idx}")
    } else {
        format!("network.mirror.{trimmed}")
    }
}
pub const NETWORK_TIMEOUT_PRESETS: [u16; 5] = [10, 30, 60, 120, 300];

pub const DEFAULT_SETTINGS_SIDEBAR_WIDTH: f32 = 260.0;
pub(crate) const SETTINGS_HERO_PREVIEW_TO_CARDS_GAP: f32 = 18.0;
pub const NARROW_SETTINGS_SIDEBAR_WIDTH: f32 = 240.0;
pub const SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT: f32 = 760.0;
pub const DEFAULT_SETTINGS_MAX_SEARCH_RESULTS: usize = 8;

pub const UI_SCALE_PRESETS: [f32; 5] = [1.0, 1.25, 1.5, 2.0, 3.0];
pub const UI_SCALE_DROPDOWN_PRESETS: [f32; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 3.0, 3.5];
pub const FONT_SCALE_PRESETS: [f32; 6] = [0.75, 0.9, 1.0, 1.15, 1.25, 1.5];
pub const BASE_FRAME_RATE_CAP_PRESETS: [FrameRateCap; 9] = [
    FrameRateCap::MatchDisplay,
    FrameRateCap::Fixed(30),
    FrameRateCap::Fixed(60),
    FrameRateCap::Fixed(90),
    FrameRateCap::Fixed(120),
    FrameRateCap::Fixed(144),
    FrameRateCap::Fixed(165),
    FrameRateCap::Fixed(240),
    FrameRateCap::Unlimited,
];
pub const INTERACTIVE_FRAME_RATE_CAP_PRESETS: [InteractiveFrameRateCap; 5] = [
    InteractiveFrameRateCap::Unlimited,
    InteractiveFrameRateCap::FollowInputWithCap(120),
    InteractiveFrameRateCap::FollowInputWithCap(240),
    InteractiveFrameRateCap::FollowInputWithCap(360),
    InteractiveFrameRateCap::MatchDisplay,
];
pub const PRESENT_SYNC_MODE_PRESETS: [PresentSyncMode; 3] = [
    PresentSyncMode::Auto,
    PresentSyncMode::StrictVSync,
    PresentSyncMode::LowLatencyTearing,
];
pub const UNFOCUSED_IDLE_FPS_PRESETS: [Option<u32>; 5] =
    [None, Some(5), Some(10), Some(15), Some(30)];
pub const ANIMATION_SPEED_PRESETS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
pub const OUTLINE_PRIMARY_WIDTH_PRESETS: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 4.0];
pub const OUTLINE_OUTSET_GAP_PRESETS: [f32; 5] = [0.0, 1.0, 2.0, 3.0, 4.0];

#[must_use]
pub fn match_outline_primary_width_preset(width: f32) -> Option<usize> {
    OUTLINE_PRIMARY_WIDTH_PRESETS
        .iter()
        .position(|&preset| (width - preset).abs() < 0.01)
}

#[must_use]
pub fn match_outline_outset_gap_preset(gap: f32) -> Option<usize> {
    OUTLINE_OUTSET_GAP_PRESETS
        .iter()
        .position(|&preset| (gap - preset).abs() < 0.01)
}
pub const BG_OPACITY_PRESETS: [f32; 4] = [0.4, 0.6, 0.8, 1.0];
pub const BG_BLUR_PRESETS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
pub const BG_SCRIM_PRESETS: [f32; 4] = [0.25, 0.55, 0.75, 0.9];
pub const SLIDESHOW_INTERVAL_PRESETS: [(u64, &str); 6] = [
    (60, "1 min"),
    (600, "10 min"),
    (1800, "30 min"),
    (3600, "1 hour"),
    (21_600, "6 hours"),
    (86_400, "1 day"),
];
pub const UI_FONT_PRESETS: [Option<&str>; 4] = [
    None,
    Some("Segoe UI Variable"),
    Some("Inter"),
    Some("Noto Sans"),
];
pub const MONO_FONT_PRESETS: [Option<&str>; 4] = [
    None,
    Some("Cascadia Code"),
    Some("JetBrains Mono"),
    Some("Consolas"),
];

#[must_use]
pub const fn encode_action_key(kind: u16, payload: u32) -> u64 {
    ACTION_TAG | ((kind as u64) << 32) | (payload as u64)
}

#[must_use]
pub const fn decode_action_key(key: u64) -> Option<(u16, u32)> {
    if (key & ACTION_TAG_MASK) != ACTION_TAG {
        return None;
    }
    let kind = ((key >> 32) & 0xFFFF) as u16;
    let payload = (key & 0xFFFF_FFFF) as u32;
    Some((kind, payload))
}

#[must_use]
pub fn parse_hex_rgb(raw: &str) -> Option<u32> {
    let trimmed = raw.trim();
    let hex = trimmed
        .strip_prefix('#')
        .or_else(|| trimmed.strip_prefix("0x"))
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok().map(|v| v & 0x00FF_FFFF),
        3 => {
            let mut bytes = [0u8; 3];
            for (idx, ch) in hex.chars().enumerate() {
                let digit = ch.to_digit(16)? as u8;
                bytes[idx] = (digit << 4) | digit;
            }
            Some((u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]))
        }
        _ => None,
    }
}

#[must_use]
pub(crate) fn color_to_hex_rgb(color: Color) -> u32 {
    let to_u8 = |v: f32| -> u32 {
        (unbound_math::color::linear_to_srgb(v.clamp(0.0, 1.0)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u32
    };
    (to_u8(color.r) << 16) | (to_u8(color.g) << 8) | to_u8(color.b)
}

pub fn format_hex_rgb(rgb: u32) -> String {
    format!("#{:06X}", rgb & 0x00FF_FFFF)
}

pub(crate) const fn accent_brand_name(brand: AccentBrand) -> &'static str {
    match brand {
        AccentBrand::Blue => "Blue",
        AccentBrand::Indigo => "Indigo",
        AccentBrand::Violet => "Violet",
        AccentBrand::Emerald => "Emerald",
        AccentBrand::Teal => "Teal",
        AccentBrand::Amber => "Amber",
        AccentBrand::Rose => "Rose",
        AccentBrand::Crimson => "Crimson",
        AccentBrand::Cyan => "Cyan",
        AccentBrand::Slate => "Slate",
    }
}

pub(crate) const fn builtin_module_index(module: BuiltinSettingsModule) -> u32 {
    match module {
        BuiltinSettingsModule::Appearance => 0,
        BuiltinSettingsModule::Background => 1,
        BuiltinSettingsModule::Display => 2,
        BuiltinSettingsModule::Language => 3,
        BuiltinSettingsModule::Workspace => 4,
        BuiltinSettingsModule::InputAndSearch => 5,
        BuiltinSettingsModule::Shortcuts => 6,
        BuiltinSettingsModule::Network => 7,
        BuiltinSettingsModule::PromptsAndBehavior => 8,
        BuiltinSettingsModule::Storage => 9,
        BuiltinSettingsModule::Diagnostics => 10,
        BuiltinSettingsModule::Mcp => 11,
        BuiltinSettingsModule::SystemAndPermissions => 12,
        BuiltinSettingsModule::Installation => 13,
        BuiltinSettingsModule::Updates => 14,
    }
}

pub(crate) fn nearest_preset_index(presets: &[f32], current: f32) -> usize {
    presets
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - current).abs().total_cmp(&(*b - current).abs()))
        .map_or(0, |(idx, _)| idx)
}

pub const SETTINGS_PAGE_FOOTER_DIRTY_BADGE_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 1);
pub const SETTINGS_PAGE_FOOTER_EXPORT_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 2);
pub const SETTINGS_PAGE_FOOTER_IMPORT_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 3);
pub const SETTINGS_PAGE_FOOTER_RESET_PAGE_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 4);
pub const SETTINGS_PAGE_FOOTER_RESET_ALL_KEY: u64 = encode_action_key(KIND_PAGE_FOOTER_ACTION, 5);
pub(crate) const SETTINGS_BACKUP_SECTION_IMPORT_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 6);
pub(crate) const SETTINGS_BACKUP_SECTION_EXPORT_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 7);
pub(crate) const SETTINGS_BACKUP_SECTION_RESET_ALL_KEY: u64 =
    encode_action_key(KIND_PAGE_FOOTER_ACTION, 8);

pub const SETTINGS_SOFT_RESTART_NOW_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 1);
pub const SETTINGS_SOFT_RESTART_LATER_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 2);
pub const SETTINGS_SOFT_RESTART_REVERT_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 3);
pub const SETTINGS_SOFT_RESTART_DISMISS_APPLIED_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 4);
pub const SETTINGS_SOFT_RESTART_DETAILS_TOGGLE_KEY: u64 = encode_action_key(KIND_SOFT_RESTART, 5);

pub const SETTINGS_UNKNOWN_FIELDS_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 1);
pub const SETTINGS_UNKNOWN_FIELDS_ACK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 2);
pub const SETTINGS_RESET_CONFIRM_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 3);
pub const SETTINGS_RESET_CONFIRM_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 4);
pub const SETTINGS_RESET_CONFIRM_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 5);

pub const SETTINGS_MCP_UI_CONTROL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 10);
pub const SETTINGS_MCP_UI_CONTROL_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 11);
pub const SETTINGS_MCP_UI_CONTROL_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 12);

pub const SETTINGS_MCP_REMOTE_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 13);
pub const SETTINGS_MCP_REMOTE_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 14);
pub const SETTINGS_MCP_REMOTE_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 15);

pub const SETTINGS_SHORTCUTS_CONFLICT_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 16);
pub const SETTINGS_SHORTCUTS_CONFLICT_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 17);
pub const SETTINGS_SHORTCUTS_CONFLICT_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 18);

pub const SETTINGS_SHORTCUTS_RESET_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 19);
pub const SETTINGS_SHORTCUTS_RESET_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 20);
pub const SETTINGS_SHORTCUTS_RESET_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 21);

pub const SETTINGS_STORAGE_MIGRATION_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 22);
pub const SETTINGS_STORAGE_MIGRATION_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 23);
pub const SETTINGS_STORAGE_MIGRATION_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 24);

pub const SETTINGS_RESET_TARGETS_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 25);
pub const SETTINGS_RESET_TARGETS_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 26);
pub const SETTINGS_RESET_TARGETS_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 27);
pub const SETTINGS_RESET_TARGETS_ACK_CHECKBOX_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 28);

pub const SETTINGS_STORAGE_CACHE_DIR_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 30);
pub const SETTINGS_STORAGE_CUSTOM_ROOT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 31);
pub const SETTINGS_SHORTCUTS_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 32);
pub const SETTINGS_MCP_BIND_HOST_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 33);
pub const SETTINGS_MCP_PORT_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 34);
pub const SETTINGS_MCP_ALLOWED_HOSTS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 35);
pub const SETTINGS_MCP_ALLOWED_ORIGINS_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 36);
pub const SETTINGS_SHORTCUTS_IMPORT_JSON_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 37);
pub const SETTINGS_FONT_SEARCH_INPUT_KEY: u64 = encode_action_key(KIND_INPUT_FIELD, 38);

pub const SETTINGS_UNKNOWN_FIELDS_DISMISS_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 29);

pub const SETTINGS_RESET_ALL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 30);
pub const SETTINGS_RESET_ALL_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 31);
pub const SETTINGS_RESET_ALL_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 32);

pub const SETTINGS_MCP_ADMIN_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 33);
pub const SETTINGS_MCP_ADMIN_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 34);
pub const SETTINGS_MCP_ADMIN_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 35);

pub const SETTINGS_PROMPT_CLEAR_CONFIRM_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 36);
pub const SETTINGS_PROMPT_CLEAR_CONFIRM_OK_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 37);
pub const SETTINGS_PROMPT_CLEAR_CONFIRM_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 38);

pub const SETTINGS_LEAVE_GUARD_MODAL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 39);
pub const SETTINGS_LEAVE_GUARD_STAY_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 40);
pub const SETTINGS_LEAVE_GUARD_DISCARD_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 41);
pub const SETTINGS_LEAVE_GUARD_SAVE_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 42);

pub const SETTINGS_UPDATE_CANCEL_DIALOG_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 43);
pub const SETTINGS_UPDATE_CANCEL_CONFIRM_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 44);
pub const SETTINGS_UPDATE_CANCEL_KEEP_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 45);

pub const SETTINGS_STORAGE_MIGRATION_STRATEGY_RADIO_KEY: u64 =
    encode_action_key(KIND_MODAL_ACTION, 46);

pub const SETTINGS_SHORTCUTS_IMPORT_MODAL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 47);
pub const SETTINGS_SHORTCUTS_IMPORT_CONFIRM_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 48);
pub const SETTINGS_SHORTCUTS_IMPORT_CANCEL_KEY: u64 = encode_action_key(KIND_MODAL_ACTION, 49);

pub const SETTINGS_SEARCH_CLEAR_KEY: u64 = encode_action_key(KIND_SEARCH_CLEAR, 0);
pub const SETTINGS_ACCENT_RECENT_CLEAR_KEY: u64 = encode_action_key(KIND_ACCENT_RECENT_CLEAR, 0);
pub const SETTINGS_BG_RECENT_PICTURE_CLEAR_KEY: u64 =
    encode_action_key(KIND_BG_RECENT_PICTURE_CLEAR, 0);
pub const SETTINGS_BG_SLIDESHOW_NEXT_KEY: u64 = encode_action_key(KIND_BG_SLIDESHOW_NEXT, 0);
pub const SETTINGS_SHORTCUTS_IMPORT_OPEN_KEY: u64 = encode_action_key(KIND_SHORTCUT_IMPORT_OPEN, 0);

pub const SETTINGS_ACCENT_RECENT_CONTEXT_MENU_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.appearance.accent_recent_context_menu",
    0,
    0,
);

pub const SETTINGS_BG_RECENT_PICTURE_CONTEXT_MENU_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.background.recent_picture_context_menu",
    0,
    0,
);

pub const SETTINGS_BG_RECENT_PICTURE_STRIP_SCROLL_KEY: u64 = const_fnv1a_hash(
    "unbound_settings.background.recent_picture_strip_scroll",
    0,
    0,
);

#[must_use]
pub const fn settings_bg_recent_picture_remove_key(idx: usize) -> u64 {
    encode_action_key(KIND_BG_RECENT_PICTURE_REMOVE, idx as u32)
}

#[must_use]
pub fn settings_shortcut_unbind_key(command_id: &str, binding_idx: usize) -> u64 {
    let h = const_fnv1a_hash(command_id.trim(), 0x5C07_0001, binding_idx as u32);
    encode_action_key(KIND_SHORTCUT_UNBIND_ONE, (h ^ (h >> 32)) as u32)
}

#[must_use]
pub fn settings_shortcut_reset_command_key(command_id: &str) -> u64 {
    let h = const_fnv1a_hash(command_id.trim(), 0x5C07_0002, 0);
    encode_action_key(KIND_SHORTCUT_RESET_ONE, (h ^ (h >> 32)) as u32)
}

#[must_use]
pub fn declarative_setting_hash(setting_id: &str) -> u32 {
    let h = const_fnv1a_hash(setting_id.trim(), 0xDEC1_A2A7, 0);
    (h ^ (h >> 32)) as u32
}

#[must_use]
pub fn declarative_item_card_key(setting_id: &str) -> u64 {
    mix_key(
        const_fnv1a_hash(setting_id.trim(), 0xDEC1_CA2D, 0),
        0x5E77_CA2D,
    )
}

#[must_use]
pub fn declarative_control_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_CONTROL,
        declarative_setting_hash(setting_id),
    )
}

#[must_use]
pub fn declarative_toggle_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_TOGGLE,
        declarative_setting_hash(setting_id),
    )
}

#[must_use]
pub fn declarative_item_reset_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_RESET_ITEM,
        declarative_setting_hash(setting_id),
    )
}

#[must_use]
pub fn declarative_modified_dot_key(setting_id: &str) -> u64 {
    mix_key(declarative_item_card_key(setting_id), 0x0D07_0001)
}

#[must_use]
pub fn declarative_number_dec_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_NUMBER_DEC,
        declarative_setting_hash(setting_id),
    )
}

#[must_use]
pub fn declarative_number_inc_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_NUMBER_INC,
        declarative_setting_hash(setting_id),
    )
}

#[must_use]
pub fn declarative_expander_key(section_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_EXPANDER,
        declarative_setting_hash(section_id),
    )
}

#[must_use]
pub fn declarative_action_key(setting_id: &str) -> u64 {
    encode_action_key(
        KIND_DECLARATIVE_ACTION,
        declarative_setting_hash(setting_id),
    )
}
