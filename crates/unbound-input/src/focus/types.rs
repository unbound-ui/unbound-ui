use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, BitXor, BitXorAssign, Sub, SubAssign};

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

pub const DEFAULT_LAST_FOCUSED_CAPACITY: usize = 256;

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct FocusId(pub u64);

impl FocusId {
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0
    }

    #[must_use]
    pub const fn as_u64(self) -> u64 {
        self.0
    }
}

impl From<u64> for FocusId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<FocusId> for u64 {
    fn from(id: FocusId) -> Self {
        id.0
    }
}

impl fmt::Display for FocusId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(
    Copy, Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct ScopeId(pub FocusId);

impl ScopeId {
    pub const ROOT: Self = Self(FocusId(0));

    #[must_use]
    pub const fn new(id: FocusId) -> Self {
        Self(id)
    }

    #[must_use]
    pub const fn from_raw(raw: u64) -> Self {
        Self(FocusId(raw))
    }

    #[must_use]
    pub const fn as_focus_id(self) -> FocusId {
        self.0
    }

    #[must_use]
    pub const fn raw(self) -> u64 {
        self.0.0
    }
}

impl From<FocusId> for ScopeId {
    fn from(id: FocusId) -> Self {
        Self(id)
    }
}

impl From<ScopeId> for FocusId {
    fn from(id: ScopeId) -> Self {
        id.0
    }
}

impl From<u64> for ScopeId {
    fn from(raw: u64) -> Self {
        Self(FocusId(raw))
    }
}

impl From<ScopeId> for u64 {
    fn from(id: ScopeId) -> Self {
        id.0.0
    }
}

impl fmt::Display for ScopeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.0)
    }
}

const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV1A_PRIME: u64 = 0x0000_0100_0000_01b3;
const DOMAIN_SCOPE_ID: u64 = 0x5343_4f50_455f_4944;
const DOMAIN_FOCUS_ID: u64 = 0x464f_4355_535f_4944;
const DOMAIN_ITEM_ID: u64 = 0x4954_454d_5f49_4400;

const fn fnv1a_mix_u64(mut hash: u64, value: u64) -> u64 {
    let bytes = value.to_le_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV1A_PRIME);
        i += 1;
    }
    hash
}

const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

const fn derive_key_raw(domain: u64, parent: u64, salt: u64) -> u64 {
    let h = fnv1a_mix_u64(FNV1A_OFFSET_BASIS, domain);
    let h = fnv1a_mix_u64(h, parent);
    let h = fnv1a_mix_u64(h, salt);
    let mixed = splitmix64(h);
    if mixed == 0 { 1 } else { mixed }
}

#[must_use]
pub const fn derive_scope_id(parent: FocusId, salt: u64) -> ScopeId {
    ScopeId::from_raw(derive_key_raw(DOMAIN_SCOPE_ID, parent.raw(), salt))
}

#[must_use]
pub const fn derive_focus_id(parent: FocusId, salt: u64) -> FocusId {
    FocusId::new(derive_key_raw(DOMAIN_FOCUS_ID, parent.raw(), salt))
}

#[must_use]
pub const fn derive_item_id(container: FocusId, item_key: u64) -> FocusId {
    FocusId::new(derive_key_raw(DOMAIN_ITEM_ID, container.raw(), item_key))
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TabNavigationMode {
    #[default]
    Local,
    Cycle,
    Once,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingOrientation {
    #[default]
    Horizontal,
    Vertical,
    Both,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ActivationPolicy {
    #[default]
    None,
    Button,
    Toggle,
    Link,
    Custom,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingActivation {
    FollowFocus,
    #[default]
    ManualActivate,
}

#[repr(transparent)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeyCapturePolicy(u8);

impl KeyCapturePolicy {
    pub const EMPTY: Self = Self(0);
    pub const CAPTURE_TAB: Self = Self(1 << 0);
    pub const CAPTURE_ARROWS: Self = Self(1 << 1);
    pub const CAPTURE_SPACE: Self = Self(1 << 2);
    pub const TYPE_TO_FILTER: Self = Self(1 << 3);
    pub const CAPTURE_PAGE_KEYS: Self = Self(1 << 4);
    pub const ALL: Self = Self(
        Self::CAPTURE_TAB.0
            | Self::CAPTURE_ARROWS.0
            | Self::CAPTURE_SPACE.0
            | Self::TYPE_TO_FILTER.0
            | Self::CAPTURE_PAGE_KEYS.0,
    );

    #[must_use]
    pub const fn empty() -> Self {
        Self::EMPTY
    }

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self(bits & Self::ALL.0)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    #[must_use]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    #[must_use]
    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn remove(&mut self, other: Self) {
        self.0 &= !other.0;
    }
}

impl BitOr for KeyCapturePolicy {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for KeyCapturePolicy {
    fn bitor_assign(&mut self, rhs: Self) {
        self.insert(rhs);
    }
}

impl BitAnd for KeyCapturePolicy {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for KeyCapturePolicy {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl BitXor for KeyCapturePolicy {
    type Output = Self;

    fn bitxor(self, rhs: Self) -> Self::Output {
        Self(self.0 ^ rhs.0)
    }
}

impl BitXorAssign for KeyCapturePolicy {
    fn bitxor_assign(&mut self, rhs: Self) {
        self.0 ^= rhs.0;
    }
}

impl Sub for KeyCapturePolicy {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self::Output {
        self.difference(rhs)
    }
}

impl SubAssign for KeyCapturePolicy {
    fn sub_assign(&mut self, rhs: Self) {
        self.remove(rhs);
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DefaultActionPolicy {
    Confirm(u64),
    CancelSafe(u64),
    #[default]
    None,
}

impl DefaultActionPolicy {
    #[must_use]
    pub const fn target(self) -> Option<u64> {
        match self {
            Self::Confirm(id) | Self::CancelSafe(id) => Some(id),
            Self::None => None,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EscapePolicy {
    #[default]
    Dismiss,
    StrongModal,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingPolicy {
    Linear {
        orientation: RovingOrientation,
        wrap: bool,
        activation: RovingActivation,
    },
    Grid {
        columns: usize,
        wrap: bool,
        activation: RovingActivation,
    },
    Tree {
        wrap: bool,
        activation: RovingActivation,
    },
}

impl RovingPolicy {
    #[must_use]
    pub const fn linear(orientation: RovingOrientation, wrap: bool) -> Self {
        Self::Linear {
            orientation,
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    #[must_use]
    pub const fn grid(columns: usize, wrap: bool) -> Self {
        Self::Grid {
            columns,
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    #[must_use]
    pub const fn tree(wrap: bool) -> Self {
        Self::Tree {
            wrap,
            activation: RovingActivation::ManualActivate,
        }
    }

    #[must_use]
    pub const fn with_activation(self, activation: RovingActivation) -> Self {
        match self {
            Self::Linear {
                orientation, wrap, ..
            } => Self::Linear {
                orientation,
                wrap,
                activation,
            },
            Self::Grid { columns, wrap, .. } => Self::Grid {
                columns,
                wrap,
                activation,
            },
            Self::Tree { wrap, .. } => Self::Tree { wrap, activation },
        }
    }

    #[must_use]
    pub const fn activation(self) -> RovingActivation {
        match self {
            Self::Linear { activation, .. }
            | Self::Grid { activation, .. }
            | Self::Tree { activation, .. } => activation,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RovingKey {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DirectionalNavigationMode {
    #[default]
    Disabled,
    Enabled {
        cross_scope: bool,
        include_self_focusable: bool,
    },
}

impl DirectionalNavigationMode {
    #[must_use]
    pub const fn enabled() -> Self {
        Self::Enabled {
            cross_scope: true,
            include_self_focusable: false,
        }
    }

    #[must_use]
    pub const fn is_enabled(self) -> bool {
        matches!(self, Self::Enabled { .. })
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusDirection {
    Up,
    Down,
    Left,
    Right,
}

impl FocusDirection {
    #[must_use]
    pub const fn from_roving_key(key: RovingKey) -> Option<Self> {
        match key {
            RovingKey::Up => Some(Self::Up),
            RovingKey::Down => Some(Self::Down),
            RovingKey::Left => Some(Self::Left),
            RovingKey::Right => Some(Self::Right),
            RovingKey::Home | RovingKey::End => None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusKey {
    Tab,
    ShiftTab,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum TextInputMode {
    #[default]
    None,
    Active {
        ime_allowed: bool,
        cursor_area: Option<[f32; 4]>,
    },
}

impl TextInputMode {
    #[must_use]
    pub const fn active(ime_allowed: bool) -> Self {
        Self::Active {
            ime_allowed,
            cursor_area: None,
        }
    }

    #[must_use]
    pub const fn active_with_cursor_area(ime_allowed: bool, cursor_area: [f32; 4]) -> Self {
        Self::Active {
            ime_allowed,
            cursor_area: Some(cursor_area),
        }
    }

    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active { .. })
    }

    #[must_use]
    pub const fn is_ime_allowed(self) -> bool {
        matches!(
            self,
            Self::Active {
                ime_allowed: true,
                ..
            }
        )
    }

    #[must_use]
    pub const fn cursor_area(self) -> Option<[f32; 4]> {
        match self {
            Self::None => None,
            Self::Active { cursor_area, .. } => cursor_area,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InputSourceKind {
    #[default]
    Keyboard,
    Mouse,
    Gamepad,
    Touch,
}

impl InputSourceKind {
    #[must_use]
    pub const fn shows_focus_ring(self) -> bool {
        matches!(self, Self::Keyboard | Self::Gamepad)
    }

    #[must_use]
    pub const fn is_gamepad(self) -> bool {
        matches!(self, Self::Gamepad)
    }

    #[must_use]
    pub const fn is_pointer(self) -> bool {
        matches!(self, Self::Mouse | Self::Touch)
    }

    #[must_use]
    pub const fn to_focus_cause(self) -> FocusCause {
        match self {
            Self::Keyboard => FocusCause::Keyboard,
            Self::Gamepad => FocusCause::Gamepad,
            Self::Mouse | Self::Touch => FocusCause::Pointer,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusCause {
    Keyboard,
    Gamepad,
    Pointer,
    Programmatic,
    Restoration { inherit_visible: bool },
    Fallback,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusVisualPolicy {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusVisualState {
    pub focused: bool,
    pub show_focus_ring: bool,
}

mod smallvec_scope_ids {
    use serde::ser::SerializeSeq;
    use serde::{Deserialize, Deserializer, Serializer};
    use smallvec::SmallVec;

    use super::ScopeId;

    pub fn serialize<S>(scopes: &SmallVec<[ScopeId; 4]>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut seq = serializer.serialize_seq(Some(scopes.len()))?;
        for scope in scopes {
            seq.serialize_element(scope)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<SmallVec<[ScopeId; 4]>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let items = Vec::<ScopeId>::deserialize(deserializer)?;
        Ok(SmallVec::from_vec(items))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusChanged {
    pub from: Option<FocusId>,
    pub to: Option<FocusId>,
    pub cause: FocusCause,
    #[serde(with = "smallvec_scope_ids")]
    pub left_scopes: SmallVec<[ScopeId; 4]>,
    #[serde(with = "smallvec_scope_ids")]
    pub entered_scopes: SmallVec<[ScopeId; 4]>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FocusTrapLevel {
    Modal,
    LightDismiss,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusTrapEntry {
    pub scope: ScopeId,
    pub level: FocusTrapLevel,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusTrap {
    pub scope: ScopeId,
    pub level: FocusTrapLevel,
    pub initial_focus: Option<FocusId>,
}

impl FocusTrap {
    #[must_use]
    pub const fn modal(scope: ScopeId) -> Self {
        Self {
            scope,
            level: FocusTrapLevel::Modal,
            initial_focus: None,
        }
    }

    #[must_use]
    pub const fn light_dismiss(scope: ScopeId) -> Self {
        Self {
            scope,
            level: FocusTrapLevel::LightDismiss,
            initial_focus: None,
        }
    }

    #[must_use]
    pub const fn with_initial_focus(mut self, target: FocusId) -> Self {
        self.initial_focus = Some(target);
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReturnFocusEntry {
    pub overlay_scope: ScopeId,
    pub target: Option<FocusId>,
    pub fallback_scope: Option<ScopeId>,
    pub prior_visual_active: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReturnFocusOutcome {
    Exact(FocusId),
    NearestAncestor { scope: ScopeId, target: FocusId },
    DefaultFallback(FocusId),
    Skipped,
    Cleared,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReturnFocus {
    pub overlay_scope: ScopeId,
    pub outcome: ReturnFocusOutcome,
    pub changed: Option<FocusChanged>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum F6Result {
    Moved(FocusChanged),
    Consumed,
    PassThrough,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusConfig {
    pub visual_policy: FocusVisualPolicy,
    pub last_focused_capacity: usize,
}

impl Default for FocusConfig {
    fn default() -> Self {
        Self {
            visual_policy: FocusVisualPolicy::Auto,
            last_focused_capacity: DEFAULT_LAST_FOCUSED_CAPACITY,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FocusScope {
    pub id: ScopeId,
    pub navigation: TabNavigationMode,
    pub is_landmark: bool,
    #[serde(default)]
    pub landmark_order: i32,
    pub self_focusable: bool,
    pub roving: Option<RovingPolicy>,
    #[serde(default)]
    pub directional_navigation: DirectionalNavigationMode,
    pub key_capture: KeyCapturePolicy,
    #[serde(default)]
    pub input_passthrough: bool,
    #[serde(default, skip_deserializing)]
    pub shortcut_context: Option<&'static str>,
    pub enabled: bool,
}

impl FocusScope {
    #[must_use]
    pub const fn new(id: ScopeId) -> Self {
        Self {
            id,
            navigation: TabNavigationMode::Local,
            is_landmark: false,
            landmark_order: 0,
            self_focusable: false,
            roving: None,
            directional_navigation: DirectionalNavigationMode::Disabled,
            key_capture: KeyCapturePolicy::EMPTY,
            shortcut_context: None,
            input_passthrough: false,
            enabled: true,
        }
    }

    #[must_use]
    pub const fn with_navigation(mut self, navigation: TabNavigationMode) -> Self {
        self.navigation = navigation;
        self
    }

    #[must_use]
    pub const fn with_landmark(mut self, is_landmark: bool) -> Self {
        self.is_landmark = is_landmark;
        self
    }

    #[must_use]
    pub const fn with_landmark_order(mut self, order: i32) -> Self {
        self.landmark_order = order;
        self
    }

    #[must_use]
    pub const fn with_self_focusable(mut self, self_focusable: bool) -> Self {
        self.self_focusable = self_focusable;
        self
    }

    #[must_use]
    pub const fn with_roving(mut self, roving: RovingPolicy) -> Self {
        self.roving = Some(roving);
        self
    }

    #[must_use]
    pub const fn with_directional_navigation(mut self, mode: DirectionalNavigationMode) -> Self {
        self.directional_navigation = mode;
        self
    }

    #[must_use]
    pub const fn with_key_capture(mut self, key_capture: KeyCapturePolicy) -> Self {
        self.key_capture = key_capture;
        self
    }

    #[must_use]
    pub const fn with_shortcut_context(mut self, shortcut_context: &'static str) -> Self {
        self.shortcut_context = Some(shortcut_context);
        self
    }

    #[must_use]
    pub const fn with_input_passthrough(mut self, input_passthrough: bool) -> Self {
        self.input_passthrough = input_passthrough;
        self
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FocusNode {
    pub id: FocusId,
    pub tab_index: i32,
    pub tab_stop: bool,
    pub enabled: bool,
    pub focusable_when_disabled: bool,
    pub text_input: TextInputMode,
    pub activation: ActivationPolicy,
    #[serde(default)]
    pub input_passthrough: bool,
    #[serde(default, skip_deserializing)]
    pub shortcut_context: Option<&'static str>,
}

impl FocusNode {
    #[must_use]
    pub const fn new(id: FocusId) -> Self {
        Self {
            id,
            tab_index: 0,
            tab_stop: true,
            enabled: true,
            focusable_when_disabled: false,
            text_input: TextInputMode::None,
            activation: ActivationPolicy::None,
            shortcut_context: None,
            input_passthrough: false,
        }
    }

    #[must_use]
    pub const fn with_tab_index(mut self, tab_index: i32) -> Self {
        self.tab_index = tab_index;
        self
    }

    #[must_use]
    pub const fn with_tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    #[must_use]
    pub const fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[must_use]
    pub const fn with_focusable_when_disabled(mut self, focusable_when_disabled: bool) -> Self {
        self.focusable_when_disabled = focusable_when_disabled;
        self
    }

    #[must_use]
    pub const fn with_text_input(mut self, text_input: TextInputMode) -> Self {
        self.text_input = text_input;
        self
    }

    #[must_use]
    pub const fn with_activation(mut self, activation: ActivationPolicy) -> Self {
        self.activation = activation;
        self
    }

    #[must_use]
    pub const fn with_shortcut_context(mut self, shortcut_context: &'static str) -> Self {
        self.shortcut_context = Some(shortcut_context);
        self
    }

    #[must_use]
    pub const fn with_input_passthrough(mut self, input_passthrough: bool) -> Self {
        self.input_passthrough = input_passthrough;
        self
    }
}
