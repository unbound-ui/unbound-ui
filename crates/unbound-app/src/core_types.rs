use crate::AppContext;
use crate::key_scope::KeyScope;
use crate::scheduler::AppWaker;
use crate::scheduler::TimerToken;
use crate::state_store::WidgetStateStore;
use crate::ui_state_scope::UiStateScope;
use crossbeam_channel::Sender;
use std::any::Any;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;
use unbound_a11y::A11yAction;
use unbound_abi::Dim;
use unbound_abi::NodeCursorIcon;
use unbound_abi::RawNodeDesc;
use unbound_input::CommandId;
use unbound_input::CursorKind;
use unbound_input::KeyChord;
use unbound_input::KeyName;
use unbound_input::PointerButton;
use unbound_input::TriggerPhase;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_text::TextEngine;
use unbound_text::TextStyle;
use unbound_theme::ThemeKind;
use unbound_widgets::ControlState;
use unbound_widgets::WidgetOutput;
use unbound_workspace::DragPayloadSummary;
use unbound_workspace::DropEffect;

#[must_use]
pub(crate) const fn z_band_for_base(z_base: u16) -> unbound_abi::LayerTier {
    unbound_abi::LayerTier::classify(z_base)
}

#[must_use]
pub const fn cursor_kind_from_node_icon(icon: NodeCursorIcon) -> Option<CursorKind> {
    match icon {
        NodeCursorIcon::Inherit => None,
        NodeCursorIcon::Default => Some(CursorKind::Default),
        NodeCursorIcon::Pointer => Some(CursorKind::Pointer),
        NodeCursorIcon::Text => Some(CursorKind::Text),
        NodeCursorIcon::Grab => Some(CursorKind::Grab),
        NodeCursorIcon::Grabbing => Some(CursorKind::Grabbing),
        NodeCursorIcon::Crosshair => Some(CursorKind::Crosshair),
        NodeCursorIcon::Move => Some(CursorKind::Move),
        NodeCursorIcon::NsResize => Some(CursorKind::ResizeNorthSouth),
        NodeCursorIcon::EwResize => Some(CursorKind::ResizeEastWest),
        NodeCursorIcon::NwseResize => Some(CursorKind::ResizeNorthWestSouthEast),
        NodeCursorIcon::NeswResize => Some(CursorKind::ResizeNorthEastSouthWest),
        NodeCursorIcon::NotAllowed => Some(CursorKind::NotAllowed),
        NodeCursorIcon::Hidden => Some(CursorKind::Hidden),
    }
}

#[must_use]
pub const fn cursor_icon_from_kind(kind: CursorKind) -> unbound_platform::CursorIcon {
    use unbound_platform::CursorIcon as Icon;
    match kind {
        CursorKind::Default => Icon::Default,
        CursorKind::Pointer => Icon::Pointer,
        CursorKind::Text => Icon::Text,
        CursorKind::Grab => Icon::Grab,
        CursorKind::Grabbing => Icon::Grabbing,
        CursorKind::Crosshair => Icon::Crosshair,
        CursorKind::Move => Icon::Move,
        CursorKind::ResizeNorthSouth => Icon::NsResize,
        CursorKind::ResizeEastWest => Icon::EwResize,
        CursorKind::ResizeNorthWestSouthEast => Icon::NwseResize,
        CursorKind::ResizeNorthEastSouthWest => Icon::NeswResize,
        CursorKind::NotAllowed => Icon::NotAllowed,
        CursorKind::Hidden => Icon::Hidden,
        CursorKind::Custom(id) => Icon::Custom(id),
    }
}

pub use unbound_input::FocusChanged;
pub use unbound_platform::SystemSessionEvent;
pub use unbound_widgets::ergonomics::UiWidget;
pub const fn const_fnv1a_hash(file: &str, line: u32, column: u32) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET_BASIS;
    let bytes = file.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash ^= bytes[i] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        i += 1;
    }
    hash ^= line as u64;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash ^= column as u64;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash
}

#[inline]
pub(crate) fn scale_text_style(style: &TextStyle, font_scale: f32) -> TextStyle {
    let mut scaled = style.clone();
    if (font_scale - 1.0).abs() > 1e-4 {
        scaled.font_size = (style.font_size * font_scale).max(1.0);
        if style.line_height > 0.0 {
            scaled.line_height = style.line_height * font_scale;
        }
    }
    scaled
}

#[inline]
#[must_use]
pub fn combine_widget_zoom(local_zoom: f32, font_scale: f32) -> f32 {
    let local = unbound_widgets::sanitize_widget_zoom(local_zoom);
    let global = if font_scale.is_finite() && font_scale > 0.0 {
        font_scale
    } else {
        1.0
    };
    (local * global).clamp(0.5, 4.0)
}

pub(crate) fn apply_settings_trailing_slot_width(widget: &mut dyn Any, desc: &mut RawNodeDesc) {
    use unbound_theme::typography::geometry as geo;

    if let Some(select) = widget.downcast_mut::<unbound_widgets::SelectDesc>() {
        if select.rect.width() <= 0.0 {
            select.rect.size.x = geo::SETTINGS_SELECT_WIDTH;
        }
    } else if let Some(combo) = widget.downcast_mut::<unbound_widgets::ComboboxDesc>() {
        if combo.rect.width() <= 0.0 {
            combo.rect.size.x = geo::SETTINGS_SELECT_WIDTH;
        }
    } else if let Some(input) = widget.downcast_mut::<unbound_widgets::TextInputDesc>() {
        if input.rect.width() <= 0.0 {
            input.rect.size.x = geo::SETTINGS_INPUT_WIDTH;
        }
    } else if let Some(slider) = widget.downcast_mut::<unbound_widgets::SliderDesc>() {
        if slider.orientation == unbound_widgets::Orientation::Horizontal
            && slider.rect.width() <= 0.0
        {
            slider.rect.size.x = geo::SETTINGS_SLIDER_WIDTH;
        }
    } else if let Some(btn) = widget.downcast_mut::<unbound_widgets::ButtonDesc>()
        && !btn.label.is_empty()
        && btn.rect.width() <= 0.0
        && desc.min_width.unit == unbound_abi::DimUnit::Auto as u8
    {
        desc.min_width = Dim::px(geo::SETTINGS_BUTTON_MIN_WIDTH);
    }
}

pub(crate) fn apply_global_font_scale_to_widget(any: &mut dyn Any, font_scale: f32) -> Option<f32> {
    let scale_active = font_scale.is_finite() && (font_scale - 1.0).abs() > 1e-4;
    if let Some(d) = any.downcast_mut::<unbound_widgets::CodeEditorDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::CodeBlockDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::TerminalViewDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::HexViewDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::TextAreaDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::MarkdownTextBlockDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    if let Some(d) = any.downcast_mut::<unbound_widgets::RichTextDesc>() {
        if scale_active {
            d.zoom = unbound_widgets::sanitize_widget_zoom(combine_widget_zoom(d.zoom, font_scale));
        }
        return Some(d.effective_zoom());
    }
    None
}

pub(crate) fn scale_erased_ui_widget_for_font_scale(
    widget: Arc<dyn ErasedUiWidget>,
    font_scale: f32,
) -> (Arc<dyn ErasedUiWidget>, Option<f32>) {
    let scale_active = font_scale.is_finite() && (font_scale - 1.0).abs() > 1e-4;
    let any = widget.as_any();
    if let Some(d) = any.downcast_ref::<unbound_widgets::CodeEditorDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::CodeBlockDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::TerminalViewDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    if let Some(d) = any.downcast_ref::<unbound_widgets::HexViewDesc>() {
        if scale_active {
            let scaled = d.clone().with_zoom(combine_widget_zoom(d.zoom, font_scale));
            let zoom = scaled.effective_zoom();
            return (Arc::new(scaled), Some(zoom));
        }
        let zoom = d.effective_zoom();
        return (widget, Some(zoom));
    }
    (widget, None)
}

pub(crate) fn hash_text_style_for_measure(style: &TextStyle, hasher: &mut rustc_hash::FxHasher) {
    use core::hash::Hash as _;
    style.font_size.to_bits().hash(hasher);
    style.line_height.to_bits().hash(hasher);
    style.letter_spacing.to_bits().hash(hasher);
    style.weight.hash(hasher);
    style.italic.hash(hasher);
    style.family.as_deref().hash(hasher);
}

#[must_use]
pub(crate) fn compute_text_measure_fingerprint(
    style: &TextStyle,
    word_wrap: bool,
    font_scale: f32,
) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5458_5431_u32.hash(&mut hasher);
    hash_text_style_for_measure(style, &mut hasher);
    word_wrap.hash(&mut hasher);
    font_scale.to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

#[must_use]
pub(crate) fn compute_rich_text_line_measure_fingerprint(
    desc: &unbound_widgets::RichTextLineDesc,
    font_scale: f32,
) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5254_4C31_u32.hash(&mut hasher);
    hash_text_style_for_measure(&desc.base_style, &mut hasher);
    desc.monospace.hash(&mut hasher);
    desc.word_wrap.hash(&mut hasher);
    desc.max_width.map(f32::to_bits).hash(&mut hasher);
    font_scale.to_bits().hash(&mut hasher);
    desc.spans.len().hash(&mut hasher);
    for span in &desc.spans {
        span.range.start.hash(&mut hasher);
        span.range.end.hash(&mut hasher);
        hash_text_style_for_measure(&span.style, &mut hasher);
    }
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

#[must_use]
pub(crate) fn compute_alert_measure_fingerprint(desc: &unbound_widgets::AlertDesc) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x414C_5254_u32.hash(&mut hasher);
    desc.title.hash(&mut hasher);
    desc.message.hash(&mut hasher);
    desc.copyable.hash(&mut hasher);
    desc.dismissible.hash(&mut hasher);
    desc.rect.width().to_bits().hash(&mut hasher);
    desc.rect.height().to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

#[must_use]
pub(crate) fn compute_zoom_measure_fingerprint(effective_zoom: f32) -> u64 {
    use core::hash::{Hash as _, Hasher as _};
    let mut hasher = rustc_hash::FxHasher::default();
    0x5A4F_4F4D_u32.hash(&mut hasher);
    effective_zoom.to_bits().hash(&mut hasher);
    let fp = hasher.finish();
    if fp == 0 { 1 } else { fp }
}

pub(crate) fn apply_font_families_to_engine(
    engine: &mut TextEngine,
    ui_font_family: Option<&str>,
    mono_font_family: Option<&str>,
) {
    let db = engine.font_system_mut().db_mut();
    if let Some(ui_family) = ui_font_family {
        db.set_sans_serif_family(ui_family);
    } else {
        #[cfg(windows)]
        {
            let has_variable_ui_font = db.faces().any(|face| {
                face.families
                    .iter()
                    .any(|(family, _)| family == "Segoe UI Variable")
            });
            db.set_sans_serif_family(if has_variable_ui_font {
                "Segoe UI Variable"
            } else {
                "Segoe UI"
            });
        }
        #[cfg(not(windows))]
        {
            let sans = unbound_text::shaping::select_linux_sans_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_sans_serif_family(sans);
        }
    }
    if let Some(mono_family) = mono_font_family {
        db.set_monospace_family(mono_family);
    } else {
        #[cfg(windows)]
        {
            let mono = unbound_text::shaping::select_windows_mono_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_monospace_family(mono);
        }
        #[cfg(not(windows))]
        {
            let mono = unbound_text::shaping::select_linux_mono_family(|candidate| {
                db.faces()
                    .any(|face| face.families.iter().any(|(family, _)| family == candidate))
            });
            db.set_monospace_family(mono);
        }
    }
    engine.clear_caches();
}

pub const fn mix_key(base: u64, discriminator: u64) -> u64 {
    const FNV_PRIME: u64 = 0x100000001b3;
    let mut hash = base ^ discriminator;
    hash = hash.wrapping_mul(FNV_PRIME);
    hash
}

pub trait KeyDiscriminator {
    fn into_u64(self) -> u64;
}

impl KeyDiscriminator for u64 {
    #[inline]
    fn into_u64(self) -> u64 {
        self
    }
}

impl KeyDiscriminator for usize {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for u32 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i32 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for &str {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self, 0, 0)
    }
}

impl KeyDiscriminator for &String {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self.as_str(), 0, 0)
    }
}

impl KeyDiscriminator for String {
    #[inline]
    fn into_u64(self) -> u64 {
        const_fnv1a_hash(self.as_str(), 0, 0)
    }
}

impl KeyDiscriminator for u16 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for u8 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i64 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i16 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for i8 {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for char {
    #[inline]
    fn into_u64(self) -> u64 {
        self as u64
    }
}

impl KeyDiscriminator for KeyScope {
    #[inline]
    fn into_u64(self) -> u64 {
        self.raw()
    }
}

#[macro_export]
macro_rules! ui_key {
    () => {{
        const KEY: u64 = $crate::const_fnv1a_hash(file!(), line!(), column!());
        KEY
    }};
    ($discriminator:expr) => {{ $crate::KeyDiscriminator::into_u64($discriminator) }};
}

#[derive(Clone, Debug)]
pub(crate) struct ControlledAddressBarWidget {
    pub(crate) desc: unbound_widgets::AddressBarDesc,
    pub(crate) external_state: Box<unbound_widgets::AddressBarState>,
}

impl unbound_widgets::UiWidget for ControlledAddressBarWidget {
    type State = unbound_widgets::AddressBarState;
    const FOCUS_CONTRACT: unbound_widgets::FocusContract =
        unbound_widgets::FocusContract::TextInput { ime_allowed: true };

    fn initial_state(&self) -> Self::State {
        (*self.external_state).clone()
    }

    fn sync_state(&self, state: &mut Self::State) {
        *state = (*self.external_state).clone();
    }

    fn intrinsic_size(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.desc.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
    ) -> unbound_widgets::WidgetReduceOutcome {
        if matches!(event, unbound_widgets::WidgetInputEvent::TextInput(_)) {
            return unbound_widgets::WidgetReduceOutcome::ignored();
        }
        self.desc.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput {
        self.desc
            .emit_laid_out(node, rect, control, state, text_ctx)
    }
}

pub trait ErasedUiWidget: Send + Sync + core::fmt::Debug {
    fn as_any(&self) -> &dyn core::any::Any;
    fn intrinsic_size_erased(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2;
    fn accepts_pointer_button_erased(&self, button: PointerButton) -> bool;
    fn claims_pointer_drag_erased(&self) -> bool;
    fn reduce_erased(
        &self,
        key: u64,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetReduceOutcome;
    fn ensure_state_erased(&self, key: u64, store: &mut WidgetStateStore);
    fn tick_erased(
        &self,
        key: u64,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetTickOutcome;
    fn supports_tier2_direct_patch_erased(&self) -> bool;
    fn layout_transition_snapshot_erased(
        &self,
        key: u64,
        rect: Rect,
        store: &WidgetStateStore,
    ) -> Option<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot>;
    fn emit_laid_out_erased(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        store: &WidgetStateStore,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput;
}

impl<W: unbound_widgets::UiWidget> ErasedUiWidget for W {
    fn as_any(&self) -> &dyn core::any::Any {
        self
    }

    fn intrinsic_size_erased(&self, text_ctx: &mut unbound_widgets::TextCtx<'_>) -> Vec2 {
        self.intrinsic_size(text_ctx)
    }

    fn ensure_state_erased(&self, key: u64, store: &mut WidgetStateStore) {
        let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
        self.sync_state(state);
    }

    fn accepts_pointer_button_erased(&self, button: PointerButton) -> bool {
        self.accepts_pointer_button(button)
    }

    fn claims_pointer_drag_erased(&self) -> bool {
        self.claims_pointer_drag()
    }

    fn reduce_erased(
        &self,
        key: u64,
        rect: Rect,
        event: &unbound_widgets::WidgetInputEvent,
        ctx: &unbound_widgets::WidgetReduceCtx,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetReduceOutcome {
        let outcome = {
            let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
            self.reduce(state, rect, event, ctx)
        };
        if outcome.is_consumed()
            && let Some(nav_desc) = self
                .as_any()
                .downcast_ref::<unbound_widgets::NavigationViewDesc>()
        {
            sync_navigation_view_reorder_to_store(key, nav_desc, store);
        }
        outcome
    }

    fn tick_erased(
        &self,
        key: u64,
        dt: f32,
        policy: unbound_anim::MotionPolicy,
        store: &mut WidgetStateStore,
    ) -> unbound_widgets::WidgetTickOutcome {
        let state = store.use_state_or_init::<W::State>(key, || self.initial_state());
        self.tick(state, dt, policy)
    }

    fn supports_tier2_direct_patch_erased(&self) -> bool {
        self.supports_tier2_direct_patch()
    }

    fn layout_transition_snapshot_erased(
        &self,
        key: u64,
        rect: Rect,
        store: &WidgetStateStore,
    ) -> Option<unbound_widgets::layout_transition::WidgetLayoutTransitionSnapshot> {
        if let Some(state) = store.get::<W::State>(key) {
            self.layout_transition_snapshot(rect, state)
        } else {
            let init = self.initial_state();
            self.layout_transition_snapshot(rect, &init)
        }
    }

    fn emit_laid_out_erased(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        store: &WidgetStateStore,
        text_ctx: &mut unbound_widgets::TextCtx<'_>,
    ) -> WidgetOutput {
        let out = if let Some(state) = store.get::<W::State>(node) {
            self.emit_laid_out(node, rect, control, state, text_ctx)
        } else {
            let default_state = self.initial_state();
            self.emit_laid_out(node, rect, control, &default_state, text_ctx)
        };
        if out.focus_contract.is_none() {
            out.with_focus_contract(W::FOCUS_CONTRACT)
        } else {
            out
        }
    }
}

pub(crate) fn sync_navigation_view_reorder_to_store(
    widget_key: u64,
    nav_desc: &unbound_widgets::NavigationViewDesc,
    store: &mut WidgetStateStore,
) {
    if !nav_desc.allow_reorder || !nav_desc.reorder_persistence.is_persistent() {
        return;
    }
    let committed = {
        let Some(nav_state) = store.get_mut::<unbound_widgets::NavigationViewState>(widget_key)
        else {
            return;
        };
        if !nav_state.take_reorder_dirty() {
            return;
        }
        (
            nav_state.export_reorder_overlay(nav_desc),
            nav_state.export_footer_reorder_overlay(nav_desc),
        )
    };
    let config = nav_desc.reorder_sanitize_config();
    if let Some(main_key) = nav_desc.reorder_persist_key() {
        let scope = UiStateScope::Persistent(main_key.clone());
        if let Some(overlay) = committed.0 {
            let _ = store.reorder_layouts_mut().set_with_config(
                widget_key,
                &scope,
                unbound_widgets::PersistedReorderLayout::Hierarchical(overlay),
                &config,
            );
        } else {
            let _ = store.reorder_layouts_mut().remove(widget_key, &scope);
        }
    }
    if let Some(footer_key) = nav_desc.footer_reorder_persist_key() {
        let scope = UiStateScope::Persistent(footer_key);
        if let Some(overlay) = committed.1 {
            let _ = store.reorder_layouts_mut().set_with_config(
                widget_key,
                &scope,
                unbound_widgets::PersistedReorderLayout::Linear(overlay),
                &config,
            );
        } else {
            let _ = store.reorder_layouts_mut().remove(widget_key, &scope);
        }
    }
}

pub(crate) fn sync_navigation_view_reorder_on_mount(
    widget_key: u64,
    nav_desc: &unbound_widgets::NavigationViewDesc,
    store: &mut WidgetStateStore,
) {
    if !nav_desc.allow_reorder || !nav_desc.reorder_persistence.is_persistent() {
        return;
    }
    let has_dirty = store
        .get::<unbound_widgets::NavigationViewState>(widget_key)
        .is_some_and(unbound_widgets::NavigationViewState::is_reorder_dirty);
    if has_dirty {
        sync_navigation_view_reorder_to_store(widget_key, nav_desc, store);
        return;
    }
    let (need_main, need_footer) =
        match store.get::<unbound_widgets::NavigationViewState>(widget_key) {
            Some(nav_state) if nav_state.reorder_revision() == 0 => (
                nav_state.reorder_overlay.is_none(),
                nav_state.footer_reorder_overlay.is_none(),
            ),
            _ => return,
        };
    let stored_main = if need_main {
        nav_desc.reorder_persist_key().and_then(|key| {
            let scope = UiStateScope::Persistent(key.clone());
            match store.reorder_layouts().get(widget_key, &scope) {
                Some(unbound_widgets::PersistedReorderLayout::Hierarchical(overlay)) => {
                    Some(overlay.clone())
                }
                _ => None,
            }
        })
    } else {
        None
    };
    let stored_footer = if need_footer {
        nav_desc.footer_reorder_persist_key().and_then(|key| {
            let scope = UiStateScope::Persistent(key);
            match store.reorder_layouts().get(widget_key, &scope) {
                Some(unbound_widgets::PersistedReorderLayout::Linear(overlay)) => {
                    Some(overlay.clone())
                }
                _ => None,
            }
        })
    } else {
        None
    };
    if (stored_main.is_some() || stored_footer.is_some())
        && let Some(nav_state) = store.get_mut::<unbound_widgets::NavigationViewState>(widget_key)
    {
        if let Some(overlay) = stored_main {
            nav_state.hydrate_reorder_overlay(nav_desc, &overlay);
        }
        if let Some(overlay) = stored_footer {
            nav_state.hydrate_footer_reorder_overlay(&overlay);
        }
    }
}

pub const ROOT: u64 = 1;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct DirtyFlags {
    pub(crate) bits: u8,
}

impl DirtyFlags {
    pub const NONE: Self = Self { bits: 0 };
    pub const PAINT: Self = Self { bits: 1 };
    pub const LAYOUT: Self = Self { bits: 1 << 1 };
    pub const A11Y: Self = Self { bits: 1 << 2 };
    pub const TEXT: Self = Self { bits: 1 << 3 };
    pub const THEME_LUT: Self = Self { bits: 1 << 4 };
    pub const CHROME_PAINT: Self = Self { bits: 1 << 5 };
    pub const ALL: Self = Self { bits: 0b0011_1111 };

    #[must_use]
    pub const fn bits(self) -> u8 {
        self.bits
    }

    #[must_use]
    pub const fn from_bits_truncate(bits: u8) -> Self {
        Self {
            bits: bits & Self::ALL.bits,
        }
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.bits & other.bits == other.bits
    }

    #[must_use]
    pub const fn merge(self, other: Self) -> Self {
        Self {
            bits: self.bits | other.bits,
        }
    }

    #[must_use]
    pub const fn is_theme_lut_only(self) -> bool {
        self.bits == Self::THEME_LUT.bits
    }

    #[must_use]
    pub const fn needs_rebuild(self) -> bool {
        self.contains(Self::LAYOUT) || self.contains(Self::ALL)
    }

    #[must_use]
    pub const fn needs_layout(self) -> bool {
        self.contains(Self::LAYOUT) || self.contains(Self::ALL)
    }

    #[must_use]
    pub const fn needs_a11y(self) -> bool {
        self.contains(Self::A11Y) || self.needs_rebuild()
    }
}

impl core::ops::BitOr for DirtyFlags {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        self.merge(rhs)
    }
}

impl core::ops::BitOrAssign for DirtyFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.merge(rhs);
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnimationDemand {
    Continuous,
    AtFps(u32),
    After(Duration),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AnimationDemandTracker {
    pub(crate) continuous: bool,
    pub(crate) target_fps: Option<u32>,
    pub(crate) discrete_after: Option<Duration>,
}

impl AnimationDemandTracker {
    pub(crate) fn clear(&mut self) {
        self.continuous = false;
        self.target_fps = None;
        self.discrete_after = None;
    }

    pub(crate) fn request(&mut self, demand: AnimationDemand) {
        match demand {
            AnimationDemand::Continuous => {
                self.continuous = true;
            }
            AnimationDemand::AtFps(fps) => {
                let clamped = fps.max(1);
                self.target_fps = Some(self.target_fps.map_or(clamped, |prev| prev.max(clamped)));
            }
            AnimationDemand::After(delay) => {
                self.discrete_after =
                    Some(self.discrete_after.map_or(delay, |prev| prev.min(delay)));
            }
        }
    }

    pub(crate) const fn has_continuous(&self) -> bool {
        self.continuous || self.target_fps.is_some()
    }

    pub(crate) const fn target_fps(&self) -> Option<u32> {
        if self.continuous {
            None
        } else {
            self.target_fps
        }
    }

    pub(crate) const fn discrete_wake_in(&self) -> Option<Duration> {
        self.discrete_after
    }

    pub(crate) const fn has_any(&self) -> bool {
        self.continuous || self.target_fps.is_some() || self.discrete_after.is_some()
    }

    pub(crate) fn merge_from(&mut self, other: &Self) {
        if other.continuous {
            self.continuous = true;
        }
        if let Some(fps) = other.target_fps {
            self.target_fps = Some(self.target_fps.map_or(fps, |prev| prev.max(fps)));
        }
        if let Some(delay) = other.discrete_after {
            self.discrete_after = Some(self.discrete_after.map_or(delay, |prev| prev.min(delay)));
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum AppKey {
    Tab,
    Escape,
    Enter,
    Space,
    Backspace,
    Delete,
    Insert,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    ContextMenu,
    CapsLock,
    F(u8),
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
    Character(char),
}

impl AppKey {
    #[must_use]
    pub const fn chord_name(self) -> Option<&'static str> {
        Some(match self {
            Self::Tab => "Tab",
            Self::Escape => "Escape",
            Self::Enter => "Enter",
            Self::Space => "Space",
            Self::Backspace => "Backspace",
            Self::Delete => "Delete",
            Self::Insert => "Insert",
            Self::Left => "ArrowLeft",
            Self::Right => "ArrowRight",
            Self::Up => "ArrowUp",
            Self::Down => "ArrowDown",
            Self::Home => "Home",
            Self::End => "End",
            Self::PageUp => "PageUp",
            Self::PageDown => "PageDown",
            Self::ContextMenu => "ContextMenu",
            Self::CapsLock => "CapsLock",
            Self::Copy => "Copy",
            Self::Cut => "Cut",
            Self::Paste => "Paste",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::F(_) | Self::Character(_) => return None,
        })
    }

    #[must_use]
    pub fn chord(self, modifiers: Modifiers) -> KeyChord {
        let key = match self {
            Self::Character(character) => KeyName::Char(character.to_ascii_lowercase()),
            Self::F(number) => KeyName::Function(number),
            other => KeyName::Named(other.chord_name().unwrap_or("Unidentified")),
        };
        KeyChord {
            key,
            ctrl: modifiers.ctrl,
            shift: modifiers.shift,
            alt: modifiers.alt,
            meta: modifiers.meta,
        }
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeUpdate {
    pub enabled: bool,
    pub preedit: String,
    pub cursor_range: Option<(usize, usize)>,
    pub commit: Option<String>,
    pub cancelled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    FocusChanged(FocusChanged),
    PointerMove {
        pos: Vec2,
        hovered: Option<u64>,
    },
    NodePointerEnter {
        node: u64,
        local_pos: Vec2,
    },
    NodePointerMove {
        node: u64,
        local_pos: Vec2,
    },
    NodePointerLeave {
        node: u64,
    },
    PointerDown {
        pos: Vec2,
        target: Option<u64>,
        button: PointerButton,
        click_count: u8,
    },
    PointerUp {
        pos: Vec2,
        target: Option<u64>,
        button: PointerButton,
    },
    Click {
        node: u64,
        pos: Vec2,
        count: u8,
    },
    DoubleClick {
        node: u64,
        pos: Vec2,
    },
    DragStart {
        node: u64,
        pos: Vec2,
        button: PointerButton,
    },
    Drag {
        node: u64,
        pos: Vec2,
        delta: Vec2,
    },
    DragEnd {
        node: u64,
        pos: Vec2,
        button: PointerButton,
    },
    PointerCancel {
        target: Option<u64>,
    },
    Wheel {
        pos: Vec2,
        delta: Vec2,
        target: Option<u64>,
    },
    ScrollChanged {
        target: u64,
        offset: Vec2,
    },
    LogicalScrollRatioChanged {
        target: u64,
        axis: unbound_widgets::ScrollbarAxis,
        ratio: f64,
        source: LogicalScrollSource,
    },
    LogicalScrollWheel {
        target: u64,
        pos: Vec2,
        delta_px: Vec2,
    },
    ContextMenu {
        node: u64,
        pos: Vec2,
    },
    Shortcut {
        action: u64,
    },
    Command {
        id: CommandId,
        target: Option<u64>,
        phase: TriggerPhase,
    },
    Key {
        key: AppKey,
        pressed: bool,
        modifiers: Modifiers,
    },
    ModifiersChanged {
        modifiers: Modifiers,
    },
    Text {
        text: String,
    },
    Ime {
        update: ImeUpdate,
    },
    Resize {
        size: Vec2,
    },
    Moved {
        x: i32,
        y: i32,
    },
    CloseRequested,
    WindowOccluded(bool),
    WindowMinimized(bool),
    WindowVisibilityChanged(bool),
    WindowFocused(bool),
    Theme {
        kind: ThemeKind,
    },
    SystemAccentChanged {
        color: unbound_math::Color,
    },
    SystemTransparencyChanged {
        enabled: bool,
    },
    SystemWallpaperChanged,
    DisplayTopologyChanged,
    MonitorChanged {
        monitor_id: isize,
    },
    VirtualDesktopChanged,
    SystemSession(SystemSessionEvent),
    A11y {
        target: u64,
        action: A11yAction,
        value: Option<String>,
    },
    Tick {
        dt: f32,
    },
    Timer {
        token: TimerToken,
    },
    FileHover {
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    },
    FileDrop {
        paths: Vec<std::path::PathBuf>,
        pos: Option<Vec2>,
        modifiers: Modifiers,
    },
    FileHoverCancelled,
    InboundDragPayload {
        payload: unbound_platform::PlatformDragPayload,
        dropped: bool,
        phase: unbound_platform::InboundDragPhase,
        pos: Option<Vec2>,
        modifiers: Modifiers,
        allowed_effects: unbound_platform::DropEffectMask,
        preferred_effect: Option<unbound_platform::DropEffect>,
        is_right_drag: bool,
        negotiated_effect: unbound_platform::DropEffect,
        virtual_file_drop: Option<unbound_platform::VirtualFileDropHandle>,
        virtual_files_rejected_reason: Option<String>,
    },
    ElevatedDragHover {
        hovering: bool,
        pos: Option<Vec2>,
        cursor_screen: (i32, i32),
    },
    ExternalDragFeedback(unbound_platform::ExternalDragFeedback),
    FloatingWindowCreated {
        tag: u64,
        id: unbound_platform::WindowId,
    },
    FloatingWindowClosed {
        id: unbound_platform::WindowId,
    },
    UiScaleChanged {
        scale: f32,
    },
    LocaleChanged {
        locale: String,
    },
    Custom {
        id: u64,
        payload: String,
    },
    ExternalFileDragFinished(unbound_platform::OutboundFileDragOutcome),
    NativePopupDismissed {
        id: u64,
    },
    OverlayDismissed {
        node: u64,
    },
    ContextMenuAction {
        menu: u64,
        path: Vec<usize>,
    },
    ContextMenuSliderChanged {
        menu: u64,
        path: Vec<usize>,
        value: f32,
        committed: bool,
    },
    ContextMenuQuickAction {
        menu: u64,
        item_id: unbound_widgets::MenuItemId,
    },
    ContextMenuSubmenuOpening {
        session: unbound_widgets::SessionToken,
        item_id: unbound_widgets::MenuItemId,
    },
    Tray(unbound_platform::TrayEvent),
    PathPickerDialogCompleted {
        key: u64,
        path: Option<std::path::PathBuf>,
    },
    PathCompletionReady {
        key: u64,
        query_seq: u64,
        query: String,
        suggestions: Vec<String>,
    },
}

impl AppEvent {
    #[must_use]
    pub fn target_node(&self) -> Option<u64> {
        match self {
            AppEvent::Click { node, .. }
            | AppEvent::DoubleClick { node, .. }
            | AppEvent::ContextMenu { node, .. }
            | AppEvent::DragStart { node, .. }
            | AppEvent::Drag { node, .. }
            | AppEvent::DragEnd { node, .. } => Some(*node),
            AppEvent::PathPickerDialogCompleted { key, .. }
            | AppEvent::PathCompletionReady { key, .. } => Some(*key),
            AppEvent::PointerDown { target, .. }
            | AppEvent::PointerUp { target, .. }
            | AppEvent::Wheel { target, .. } => *target,
            AppEvent::A11y { target, .. }
            | AppEvent::ScrollChanged { target, .. }
            | AppEvent::LogicalScrollRatioChanged { target, .. }
            | AppEvent::LogicalScrollWheel { target, .. } => Some(*target),
            AppEvent::OverlayDismissed { node }
            | AppEvent::NodePointerEnter { node, .. }
            | AppEvent::NodePointerMove { node, .. }
            | AppEvent::NodePointerLeave { node } => Some(*node),
            AppEvent::ContextMenuAction { menu, .. }
            | AppEvent::ContextMenuQuickAction { menu, .. }
            | AppEvent::ContextMenuSliderChanged { menu, .. } => Some(*menu),
            _ => None,
        }
    }

    #[must_use]
    pub fn action<A: Clone + Send + Sync + 'static>(&self, ctx: &AppContext) -> Option<A> {
        self.target_node().and_then(|node| ctx.action::<A>(node))
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum LogicalScrollSource {
    ThumbDrag,
    TrackClick,
    PersistenceRestore,
    KeyboardPage,
    BringIntoView,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavigationContentPageConfig {
    pub centered: bool,
    pub max_width: f32,
    pub padding: unbound_abi::Edges,
    pub gap: f32,
}

impl Default for NavigationContentPageConfig {
    fn default() -> Self {
        Self {
            centered: true,
            max_width: unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH,
            padding: unbound_abi::Edges::ltrb(28.0, 24.0, 28.0, 32.0),
            gap: 20.0,
        }
    }
}

impl NavigationContentPageConfig {
    #[must_use]
    pub const fn full_width(mut self) -> Self {
        self.centered = false;
        self
    }

    #[must_use]
    pub const fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = max_width;
        self
    }

    #[must_use]
    pub const fn padding(mut self, padding: unbound_abi::Edges) -> Self {
        self.padding = padding;
        self
    }

    #[must_use]
    pub const fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }
}

#[derive(Clone, Debug)]
pub struct ScrollViewConfig {
    pub desc: Option<RawNodeDesc>,
    pub axes: unbound_widgets::ScrollAxis,
    pub visibility: unbound_widgets::ScrollBarVisibility,
    pub style: unbound_widgets::ScrollBarStyle,
    pub persistence: unbound_widgets::ScrollPersistence,
    pub adaptive: bool,
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
}

impl Default for ScrollViewConfig {
    fn default() -> Self {
        Self {
            desc: None,
            axes: unbound_widgets::ScrollAxis::Vertical,
            visibility: unbound_widgets::ScrollBarVisibility::Auto,
            style: unbound_widgets::ScrollBarStyle::DEFAULT,
            persistence: unbound_widgets::ScrollPersistence::Ephemeral,
            adaptive: false,
            overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
        }
    }
}

impl ScrollViewConfig {
    #[must_use]
    pub fn vertical() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Vertical)
    }

    #[must_use]
    pub fn horizontal() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Horizontal)
    }

    #[must_use]
    pub fn both() -> Self {
        Self::default().axes(unbound_widgets::ScrollAxis::Both)
    }

    #[must_use]
    pub fn layout(mut self, desc: RawNodeDesc) -> Self {
        self.desc = Some(desc);
        self
    }

    #[must_use]
    pub const fn axes(mut self, axes: unbound_widgets::ScrollAxis) -> Self {
        self.axes = axes;
        self
    }

    #[must_use]
    pub const fn visibility(mut self, visibility: unbound_widgets::ScrollBarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    #[must_use]
    pub const fn with_overscroll_behavior(
        mut self,
        behavior: unbound_widgets::OverscrollBehavior,
    ) -> Self {
        self.overscroll_behavior = behavior;
        self
    }

    #[must_use]
    pub const fn style(mut self, style: unbound_widgets::ScrollBarStyle) -> Self {
        self.style = style;
        self
    }

    #[must_use]
    pub fn persistence(mut self, persistence: unbound_widgets::ScrollPersistence) -> Self {
        self.persistence = persistence;
        self
    }

    #[must_use]
    pub const fn adaptive(mut self, adaptive: bool) -> Self {
        self.adaptive = adaptive;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct VirtualViewportConfig {
    pub scroll_ratio: f64,
    pub viewport_fraction: f64,
    pub min_thumb_px: f64,
    pub axis: unbound_widgets::ScrollbarAxis,
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
    pub persistence: unbound_widgets::ScrollPersistence,
    pub content_ready: bool,
}

impl VirtualViewportConfig {
    #[must_use]
    pub fn new(
        scroll_ratio: f64,
        viewport_fraction: f64,
        axis: unbound_widgets::ScrollbarAxis,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self {
            scroll_ratio: if scroll_ratio.is_finite() {
                scroll_ratio.clamp(0.0, 1.0)
            } else {
                0.0
            },
            viewport_fraction: if viewport_fraction.is_finite() {
                viewport_fraction.clamp(0.0, 1.0)
            } else {
                1.0
            },
            min_thumb_px: f64::from(unbound_widgets::scroll::MIN_THUMB),
            axis,
            scrollbar_visibility: unbound_widgets::ScrollBarVisibility::Auto,
            scrollbar_style: unbound_widgets::ScrollBarStyle::DEFAULT,
            overscroll_behavior: unbound_widgets::OverscrollBehavior::Auto,
            persistence,
            content_ready: true,
        }
    }

    #[must_use]
    pub fn vertical(
        scroll_ratio: f64,
        viewport_fraction: f64,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self::new(
            scroll_ratio,
            viewport_fraction,
            unbound_widgets::ScrollbarAxis::Vertical,
            persistence,
        )
    }

    #[must_use]
    pub fn horizontal(
        scroll_ratio: f64,
        viewport_fraction: f64,
        persistence: unbound_widgets::ScrollPersistence,
    ) -> Self {
        Self::new(
            scroll_ratio,
            viewport_fraction,
            unbound_widgets::ScrollbarAxis::Horizontal,
            persistence,
        )
    }

    #[must_use]
    pub fn with_min_thumb_px(mut self, min_thumb_px: f64) -> Self {
        self.min_thumb_px = if min_thumb_px.is_finite() && min_thumb_px > 0.0 {
            min_thumb_px
        } else {
            f64::from(unbound_widgets::scroll::MIN_THUMB)
        };
        self
    }

    #[must_use]
    pub fn with_visibility(mut self, visibility: unbound_widgets::ScrollBarVisibility) -> Self {
        self.scrollbar_visibility = visibility;
        self
    }

    #[must_use]
    pub fn with_scrollbar_style(mut self, style: unbound_widgets::ScrollBarStyle) -> Self {
        self.scrollbar_style = style;
        self
    }

    #[must_use]
    pub fn with_overscroll_behavior(
        mut self,
        behavior: unbound_widgets::OverscrollBehavior,
    ) -> Self {
        self.overscroll_behavior = behavior;
        self
    }

    #[must_use]
    pub fn with_content_ready(mut self, ready: bool) -> Self {
        self.content_ready = ready;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogicalViewportArea {
    pub id: u64,
    pub viewport: Rect,
    pub scroll_ratio: f64,
    pub viewport_fraction: f64,
    pub min_thumb_px: f64,
    pub axis: unbound_widgets::ScrollbarAxis,
    pub scrollbar_visibility: unbound_widgets::ScrollBarVisibility,
    pub scrollbar_style: unbound_widgets::ScrollBarStyle,
    pub overscroll_behavior: unbound_widgets::OverscrollBehavior,
    pub persistence: unbound_widgets::ScrollPersistence,
    pub content_ready: bool,
    pub z: u16,
    pub layer: unbound_input::HitLayer,
    pub clip_idx: Option<u32>,
    pub synthesize_scrollbar: bool,
}

impl LogicalViewportArea {
    #[must_use]
    pub fn scrollbar_desc(&self) -> unbound_widgets::LogicalScrollBarDesc {
        let mut desc = unbound_widgets::LogicalScrollBarDesc::new(
            self.viewport,
            self.scroll_ratio,
            self.viewport_fraction,
            self.axis,
        )
        .with_min_thumb_px(self.min_thumb_px)
        .with_visibility(self.scrollbar_visibility);
        desc.z = self.z;
        desc.layer = self.layer;
        desc.width = self.scrollbar_style.hit_width.max(1.0);
        desc.idle_thumb_thickness = self.scrollbar_style.idle_thumb_thickness;
        desc.expanded_thumb_thickness = self.scrollbar_style.expanded_thumb_thickness;
        desc.intercept_track_click = self.scrollbar_style.intercept_track_click;
        desc
    }
}

#[derive(Clone, Default)]
pub(crate) struct SharedAppWaker {
    pub(crate) inner: Arc<RwLock<Option<Arc<dyn AppWaker>>>>,
}

impl SharedAppWaker {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn set(&self, waker: Arc<dyn AppWaker>) {
        let mut guard = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(waker);
    }

    pub(crate) fn wake(&self) {
        let waker = self
            .inner
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

#[derive(Clone)]
pub struct AppEventSender {
    pub(crate) sender: Sender<AppEvent>,
    pub(crate) waker: SharedAppWaker,
}

impl core::fmt::Debug for AppEventSender {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("AppEventSender").finish_non_exhaustive()
    }
}

impl AppEventSender {
    pub fn send(&self, event: AppEvent) -> bool {
        let ok = self.sender.send(event).is_ok();
        if ok {
            self.waker.wake();
        }
        ok
    }

    pub fn send_custom(&self, id: u64, payload: impl Into<String>) -> bool {
        self.send(AppEvent::Custom {
            id,
            payload: payload.into(),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TabHitTarget {
    pub index: usize,
    pub id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabSubHit {
    Item {
        target: TabHitTarget,
        closable: bool,
    },
    Close(TabHitTarget),
    Add,
    AddDropdown,
    TabListDropdown,
    ScrollLeft,
    ScrollRight,
    Action(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScrollCommand {
    ScrollTo {
        id: u64,
        offset: Vec2,
        immediate: bool,
    },
    ScrollBy {
        id: u64,
        delta: Vec2,
        immediate: bool,
    },
    ScrollIntoView {
        id: u64,
        target: Rect,
        immediate: bool,
    },
    Reset {
        id: u64,
    },
    MarkContentReady {
        key: unbound_widgets::PersistKey,
    },
    OverridePendingTarget {
        key: unbound_widgets::PersistKey,
        offset: Vec2,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CaptureRequest {
    Grab(u64),
    Release,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeAutoScrollLease {
    pub scroll_area_id: u64,
    pub viewport: Rect,
    pub pointer_viewport: Vec2,
    pub axes: unbound_widgets::EdgeScrollAxes,
    pub config: unbound_widgets::EdgeAutoScrollConfig,
}

impl EdgeAutoScrollLease {
    #[must_use]
    pub fn new(
        scroll_area_id: u64,
        viewport: Rect,
        pointer_viewport: Vec2,
        axes: unbound_widgets::EdgeScrollAxes,
    ) -> Self {
        Self {
            scroll_area_id,
            viewport,
            pointer_viewport,
            axes,
            config: unbound_widgets::EdgeAutoScrollConfig::default(),
        }
    }

    #[must_use]
    pub const fn with_config(mut self, config: unbound_widgets::EdgeAutoScrollConfig) -> Self {
        self.config = config;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MarqueeDragRequest {
    Begin(u64),
    Finish(u64),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ItemReorderDragRequest {
    Begin { list_id: u64, item_id: u64 },
    Finish { list_id: u64, item_id: u64 },
    Cancel,
}

#[derive(Clone, Debug)]
pub(crate) enum DataDragRequest {
    Begin {
        summary: DragPayloadSummary,
        cursor: Option<Vec2>,
        effect: DropEffect,
    },
    Update {
        summary: Option<DragPayloadSummary>,
        cursor: Option<Vec2>,
        effect: Option<DropEffect>,
    },
    End,
    Cancel,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PresentShortCircuitInput {
    pub diff_identical: bool,
    pub first_frame_presented: bool,
    pub swapchain_recreated_or_dirty: bool,
    pub frame_dropped: bool,
    pub aux_changed: bool,
    pub theme_changed: bool,
    pub blur_backfilled: bool,
    pub has_gpu_resource_or_atlas_ops: bool,
    pub has_pending_window_transition_or_splash: bool,
    pub has_pending_render_capture: bool,
    pub has_active_live_motion: bool,
}

#[must_use]
pub const fn is_live_motion_actively_rendering(
    mode: unbound_theme::BackgroundMode,
    reduced_motion: bool,
    anim_decorative: bool,
    window_minimized: bool,
    window_visible: bool,
) -> bool {
    matches!(mode, unbound_theme::BackgroundMode::LiveMotion)
        && !reduced_motion
        && anim_decorative
        && !window_minimized
        && window_visible
}

#[must_use]
pub const fn should_short_circuit_identical_present(input: PresentShortCircuitInput) -> bool {
    input.diff_identical
        && input.first_frame_presented
        && !input.swapchain_recreated_or_dirty
        && !input.frame_dropped
        && !input.aux_changed
        && !input.theme_changed
        && !input.blur_backfilled
        && !input.has_gpu_resource_or_atlas_ops
        && !input.has_pending_window_transition_or_splash
        && !input.has_pending_render_capture
        && !input.has_active_live_motion
}

pub fn apply_pointer_move_frame_pacing(
    pacer: &mut unbound_platform::FramePacer,
    dirty: DirtyFlags,
    now: Instant,
) -> bool {
    if dirty != DirtyFlags::NONE {
        pacer.note_interaction(now);
        true
    } else {
        pacer.note_activity(now);
        false
    }
}

#[inline]
pub(crate) const fn default_frame_pacing_telemetry() -> unbound_platform::FramePacingTelemetry {
    unbound_platform::FramePacingTelemetry {
        display_refresh_hz: unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ,
        effective_cap_hz: Some(unbound_platform::DEFAULT_DISPLAY_REFRESH_HZ),
        throttle_state: unbound_platform::RenderThrottleState::Active,
        present_sync_mode: unbound_gpu::PresentSyncMode::Auto,
        actual_present_mode: None,
        interactive_boost_active: false,
        measured_present_fps: 0.0,
        gpu_frame_ms: None,
        gpu_blur_pass_ms: None,
        gpu_timestamp_supported: false,
        gpu_sample_seq: 0,
        cpu_frame_ms: 0.0,
    }
}

#[cfg(test)]
mod dirty_flags_tests {
    use super::DirtyFlags;

    #[test]
    fn dirty_flags_theme_lut_and_chrome_paint_decoupled_from_layout_and_rebuild() {
        assert_eq!(DirtyFlags::THEME_LUT.bits(), 1 << 4);
        assert_eq!(DirtyFlags::CHROME_PAINT.bits(), 1 << 5);
        assert!(DirtyFlags::ALL.contains(DirtyFlags::PAINT));
        assert!(DirtyFlags::ALL.contains(DirtyFlags::LAYOUT));
        assert!(DirtyFlags::ALL.contains(DirtyFlags::A11Y));
        assert!(DirtyFlags::ALL.contains(DirtyFlags::TEXT));
        assert!(DirtyFlags::ALL.contains(DirtyFlags::THEME_LUT));
        assert!(DirtyFlags::ALL.contains(DirtyFlags::CHROME_PAINT));
        assert_eq!(DirtyFlags::from_bits_truncate(0xFF), DirtyFlags::ALL);

        let non_layout = DirtyFlags::PAINT
            | DirtyFlags::A11Y
            | DirtyFlags::TEXT
            | DirtyFlags::THEME_LUT
            | DirtyFlags::CHROME_PAINT;
        assert!(!DirtyFlags::NONE.needs_rebuild());
        assert!(!DirtyFlags::NONE.needs_layout());
        assert!(!DirtyFlags::THEME_LUT.needs_rebuild());
        assert!(!DirtyFlags::THEME_LUT.needs_layout());
        assert!(!DirtyFlags::CHROME_PAINT.needs_rebuild());
        assert!(!DirtyFlags::CHROME_PAINT.needs_layout());
        assert!(!non_layout.needs_rebuild());
        assert!(!non_layout.needs_layout());

        assert!(DirtyFlags::LAYOUT.needs_rebuild());
        assert!(DirtyFlags::LAYOUT.needs_layout());
        assert!((DirtyFlags::LAYOUT | DirtyFlags::CHROME_PAINT).needs_rebuild());
        assert!((DirtyFlags::LAYOUT | DirtyFlags::CHROME_PAINT).needs_layout());
        assert!(DirtyFlags::ALL.needs_rebuild());
        assert!(DirtyFlags::ALL.needs_layout());

        assert!(DirtyFlags::THEME_LUT.is_theme_lut_only());
        assert!(!DirtyFlags::NONE.is_theme_lut_only());
        assert!(!DirtyFlags::CHROME_PAINT.is_theme_lut_only());
        assert!(!(DirtyFlags::THEME_LUT | DirtyFlags::CHROME_PAINT).is_theme_lut_only());
    }
}
