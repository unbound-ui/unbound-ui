use std::borrow::Cow;

use accesskit::Role;
use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::settings::{ContentSection, SectionStack};
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_input::ScopeId;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{CornerRole, Token, typography};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, CheckboxDesc, ControlState,
    FocusContract, PaginationDesc, PaginationStyle, ShellIconDesc, SwitchDesc, TextCtx, UiWidget,
    WidgetInputEvent, WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};
use unbound_world::NodeId;

use super::event::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_RECENT_CLEAR_ALL_KEY,
    WELCOME_RECENT_DISMISS_UNDO_KEY, WELCOME_RECENT_UNDO_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WELCOME_WIZARD_FINISH_KEY, WELCOME_WIZARD_NEXT_KEY,
    WELCOME_WIZARD_PREV_KEY, WelcomeActionDecoder,
};
use super::i18n::WelcomeStrings;
use super::model::{
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeLayoutMode, WelcomePageModel,
    WelcomeQuickAction, WelcomeRecentItem, WelcomeSection, WelcomeStep,
};
use super::state::{WelcomeRecentUndoBuffer, WelcomeViewState};

pub const DEFAULT_WELCOME_MAX_WIDTH_TAB: f32 = 960.0;
pub const DEFAULT_WELCOME_MAX_WIDTH_STANDALONE: f32 = 760.0;
pub const DEFAULT_WELCOME_MAX_WIDTH_WIZARD: f32 = 700.0;
pub const DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT: f32 = 840.0;

#[must_use]
pub fn resolve_welcome_columns(viewport_width: f32, breakpoint: f32) -> usize {
    if viewport_width.is_finite()
        && viewport_width > 0.0
        && breakpoint.is_finite()
        && breakpoint > 0.0
        && viewport_width >= breakpoint
    {
        2
    } else {
        1
    }
}

#[inline]
const fn is_unsafe_display_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{0000}'..='\u{001F}'
            | '\u{007F}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn sanitize_display_text(raw: &str) -> Cow<'_, str> {
    if !raw.chars().any(is_unsafe_display_control) {
        return Cow::Borrowed(raw);
    }
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\n' | '\r' | '\t') {
            out.push(' ');
        } else if !is_unsafe_display_control(ch) {
            out.push(ch);
        }
    }
    Cow::Owned(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeViewConfig {
    pub locale: Locale,
    pub strings_override: Option<WelcomeStrings>,
    pub max_content_width: Option<f32>,
    pub two_column_breakpoint: f32,
}

impl Default for WelcomeViewConfig {
    fn default() -> Self {
        Self {
            locale: Locale::EnUs,
            strings_override: None,
            max_content_width: None,
            two_column_breakpoint: DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT,
        }
    }
}

impl WelcomeViewConfig {
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            ..Self::default()
        }
    }

    #[must_use]
    pub fn with_strings(mut self, strings: WelcomeStrings) -> Self {
        self.strings_override = Some(strings);
        self
    }

    #[must_use]
    pub fn with_max_content_width(mut self, max_width: f32) -> Self {
        if max_width.is_finite() && max_width > 0.0 {
            self.max_content_width = Some(max_width);
        }
        self
    }

    #[must_use]
    pub fn with_two_column_breakpoint(mut self, breakpoint: f32) -> Self {
        if breakpoint.is_finite() && breakpoint > 0.0 {
            self.two_column_breakpoint = breakpoint;
        }
        self
    }

    #[must_use]
    pub fn resolved_strings(&self) -> WelcomeStrings {
        self.strings_override
            .clone()
            .unwrap_or_else(|| WelcomeStrings::for_locale(self.locale))
    }

    #[must_use]
    pub fn effective_max_width(&self, layout_mode: WelcomeLayoutMode) -> f32 {
        self.max_content_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(match layout_mode {
                WelcomeLayoutMode::WorkspaceTab => DEFAULT_WELCOME_MAX_WIDTH_TAB,
                WelcomeLayoutMode::StandaloneCentered => DEFAULT_WELCOME_MAX_WIDTH_STANDALONE,
            })
    }
}

pub trait WelcomeRenderHooks {
    fn render_hero_extra(&mut self, _view: &mut ViewBuilder<'_>) {}

    fn render_card_trailing(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _card_id: &str,
        _slot_id: &str,
    ) {
    }

    fn render_section_extra(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _section_id: &str,
        _slot_id: &str,
    ) {
    }

    fn render_footer_extra(&mut self, _view: &mut ViewBuilder<'_>) {}
}

#[derive(Copy, Clone, Debug, Default)]
pub struct NoopWelcomeHooks;

impl WelcomeRenderHooks for NoopWelcomeHooks {}

#[must_use]
const fn badge_variant(tone: WelcomeBadgeTone) -> BadgeVariant {
    match tone {
        WelcomeBadgeTone::Neutral => BadgeVariant::Neutral,
        WelcomeBadgeTone::Accent => BadgeVariant::Primary,
        WelcomeBadgeTone::Success => BadgeVariant::Success,
        WelcomeBadgeTone::Warning => BadgeVariant::Warning,
        WelcomeBadgeTone::Danger => BadgeVariant::Error,
    }
}

#[derive(Clone, Debug)]
struct DisableableWidget<W> {
    inner: W,
    disabled: bool,
}

impl<W> DisableableWidget<W> {
    const fn new(inner: W, disabled: bool) -> Self {
        Self { inner, disabled }
    }
}

impl<W: UiWidget> UiWidget for DisableableWidget<W> {
    type State = W::State;

    const FOCUS_CONTRACT: FocusContract = W::FOCUS_CONTRACT;

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.inner.intrinsic_size(text_ctx)
    }

    fn reduce(
        &self,
        state: &mut Self::State,
        rect: Rect,
        event: &WidgetInputEvent,
        ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        if self.disabled {
            return WidgetReduceOutcome::ignored();
        }
        self.inner.reduce(state, rect, event, ctx)
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let effective = ControlState {
            disabled: control.disabled || self.disabled,
            ..control
        };
        self.inner
            .emit_laid_out(node, rect, effective, state, text_ctx)
    }
}

pub fn render_welcome_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &WelcomeViewConfig,
    model: &WelcomePageModel,
    view_state: &WelcomeViewState,
    hooks: &mut dyn WelcomeRenderHooks,
) -> NodeId {
    let owned_strings;
    let strings: &WelcomeStrings = match config.strings_override.as_ref() {
        Some(overridden) => overridden,
        None => {
            owned_strings = WelcomeStrings::for_locale(config.locale);
            &owned_strings
        }
    };
    let viewport = view.viewport_rect();
    let effective_breakpoint =
        if config.two_column_breakpoint.is_finite() && config.two_column_breakpoint > 0.0 {
            config.two_column_breakpoint
        } else {
            DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT
        };
    let columns = resolve_welcome_columns(viewport.size.x, effective_breakpoint);
    let is_narrow = columns == 1;
    let is_wizard = model.is_wizard();
    let max_width = if is_wizard {
        config
            .max_content_width
            .filter(|w| w.is_finite() && *w > 0.0)
            .unwrap_or(DEFAULT_WELCOME_MAX_WIDTH_WIZARD)
    } else {
        config.effective_max_width(view_state.layout_mode)
    };

    let mut root_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .gap(0.0);
    root_desc.min_width = Dim::px(0.0);
    root_desc.min_height = Dim::px(0.0);

    let mut root_node = NodeId::default();
    view.landmark_scope(ScopeId::from_raw(mix_key(key, 0x5745_f600)), |view| {
        view.declare_semantic(key, Role::Region, strings.page_landmark_label.as_ref());
        root_node = view.container(key, root_desc, |root| {
            let pad_x = if is_narrow { 16.0 } else { 28.0 };
            let pad_y = match view_state.layout_mode {
                WelcomeLayoutMode::WorkspaceTab => 24.0,
                WelcomeLayoutMode::StandaloneCentered => {
                    if is_narrow {
                        24.0
                    } else {
                        40.0
                    }
                }
            };

            let mut scroll_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .padding(Edges::ltrb(pad_x, pad_y, pad_x, pad_y));
            scroll_desc.flex_grow = 1.0;
            scroll_desc.flex_shrink = 1.0;
            scroll_desc.min_width = Dim::px(0.0);
            scroll_desc.min_height = Dim::px(0.0);

            let wizard_step_info = if is_wizard {
                let total_steps = model.steps.len();
                let step_idx = view_state.current_step.min(total_steps.saturating_sub(1));
                Some((step_idx, total_steps))
            } else {
                None
            };

            root.scroll_view(
                view_state.content_scroll.id,
                unbound_app::ScrollViewConfig::vertical()
                    .layout(scroll_desc)
                    .persistence(view_state.content_scroll.persistence.clone()),
                |scroll| {
                    let mut center_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .align(Align::Center);
                    if view_state.layout_mode == WelcomeLayoutMode::StandaloneCentered {
                        center_desc = center_desc.justify(Justify::Center);
                        let footer_reserve = if is_wizard { 72.0 } else { 0.0 };
                        let safe_vh = if viewport.size.y.is_finite() {
                            (viewport.size.y - pad_y * 2.0 - footer_reserve).max(0.0)
                        } else {
                            0.0
                        };
                        center_desc.min_height = Dim::px(safe_vh);
                    }
                    center_desc.flex_shrink = 0.0;

                    scroll.container(mix_key(key, 0x5745_c000), center_desc, |center| {
                        let content_key = mix_key(key, 0x5745_c001);
                        let section_density = if is_narrow {
                            typography::geometry::SectionDensity::Balanced
                        } else {
                            typography::geometry::SectionDensity::Spacious
                        };
                        let mut surface_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .gap(section_density.section_gap());
                        surface_desc.max_width = Dim::px(max_width);
                        surface_desc.min_width = Dim::px(0.0);
                        surface_desc.flex_shrink = 0.0;

                        if view_state.layout_mode == WelcomeLayoutMode::StandaloneCentered {
                            let inner_pad = if is_narrow { 18.0 } else { 28.0 };
                            surface_desc = surface_desc
                                .padding(Edges::all(inner_pad))
                                .radius(CornerRole::Overlay.base_radius())
                                .fill_token(u32::from(Token::CARD_BG.raw()))
                                .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
                        }

                        center.container(content_key, surface_desc, |col| {
                            if let Some((step_idx, _)) = wizard_step_info
                                && let Some(step) = model.steps.get(step_idx)
                            {
                                let render_step_body =
                                    |body: &mut ViewBuilder<'_>,
                                     hooks: &mut dyn WelcomeRenderHooks| {
                                        if step_idx == 0 {
                                            render_hero(
                                                body, key, model, strings, is_narrow, hooks,
                                            );
                                        }
                                        render_wizard_step_header(
                                            body, key, step_idx, step, is_narrow,
                                        );
                                        render_wizard_highlights(
                                            body,
                                            key,
                                            step_idx,
                                            &step.highlights,
                                        );
                                        render_sections_slice(
                                            body,
                                            key,
                                            &step.sections,
                                            Some(step.title.as_str()),
                                            view_state,
                                            strings,
                                            1,
                                            section_density,
                                            hooks,
                                        );
                                        let qa_columns = if is_narrow { 1 } else { 2 };
                                        render_quick_actions_slice(
                                            body,
                                            key,
                                            step.quick_actions_title
                                                .as_deref()
                                                .or(model.quick_actions_title.as_deref()),
                                            &step.quick_actions,
                                            strings,
                                            qa_columns,
                                            section_density,
                                        );
                                        render_wizard_step_note(body, key, step_idx, step);
                                    };

                                if is_narrow {
                                    render_step_body(col, hooks);
                                } else {
                                    let mut split_desc = RawNodeDesc::container()
                                        .row()
                                        .width(Dim::percent(100.0))
                                        .align(Align::FlexStart)
                                        .gap(20.0);
                                    split_desc.flex_shrink = 0.0;
                                    split_desc.min_width = Dim::px(0.0);
                                    col.container(mix_key(key, 0x5745_6000), split_desc, |split| {
                                        render_wizard_step_rail(split, key, &model.steps, step_idx);
                                        let mut main_desc = RawNodeDesc::container()
                                            .column()
                                            .gap(section_density.section_gap());
                                        main_desc.flex_grow = 1.0;
                                        main_desc.flex_basis = Dim::px(0.0);
                                        main_desc.min_width = Dim::px(0.0);
                                        split.container(
                                            mix_key(key, 0x5745_6002),
                                            main_desc,
                                            |main| {
                                                render_step_body(main, hooks);
                                            },
                                        );
                                    });
                                }
                            } else {
                                render_hero(col, key, model, strings, is_narrow, hooks);
                                render_recent_items_section(
                                    col, key, model, view_state, strings, is_narrow,
                                );
                                render_sections_slice(
                                    col,
                                    key,
                                    &model.sections,
                                    None,
                                    view_state,
                                    strings,
                                    columns,
                                    section_density,
                                    hooks,
                                );
                                render_quick_actions_slice(
                                    col,
                                    key,
                                    model.quick_actions_title.as_deref(),
                                    &model.quick_actions,
                                    strings,
                                    columns,
                                    section_density,
                                );
                                render_footer(col, key, model, strings, is_narrow, hooks);
                            }
                        });
                    });
                },
            );

            if let Some((step_idx, total_steps)) = wizard_step_info {
                render_wizard_sticky_footer(
                    root,
                    key,
                    model,
                    step_idx,
                    total_steps,
                    strings,
                    max_width,
                    pad_x,
                    viewport.size.x,
                    is_narrow,
                    hooks,
                );
            }
        });
    });
    root_node
}

fn render_hero(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    strings: &WelcomeStrings,
    is_narrow: bool,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let hero_key = mix_key(root_key, 0x5745_1000);
    let mut hero_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::all(if is_narrow { 16.0 } else { 20.0 }))
        .gap(10.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    hero_desc.flex_shrink = 0.0;
    hero_desc.min_width = Dim::px(0.0);

    col.landmark_scope(ScopeId::from_raw(mix_key(hero_key, 0x00f6)), |col| {
        col.declare_semantic(hero_key, Role::Region, strings.hero_landmark_label.as_ref());
        col.container(hero_key, hero_desc, |hero| {
            let mut top_row = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .gap(14.0);
            top_row.flex_shrink = 0.0;
            top_row.min_width = Dim::px(0.0);

            hero.container(mix_key(hero_key, 0x10), top_row, |row| {
                if let Some(icon) = model.hero.icon {
                    let mut icon_wrap = RawNodeDesc::container()
                        .row()
                        .align(Align::Center)
                        .justify(Justify::Center)
                        .width(Dim::px(48.0))
                        .height(Dim::px(48.0))
                        .radius(CornerRole::Card.base_radius())
                        .fill_token(u32::from(Token::SURFACE.raw()));
                    icon_wrap.flex_shrink = 0.0;
                    row.container(mix_key(hero_key, 0x11), icon_wrap, |slot| {
                        slot.shell_icon(
                            mix_key(hero_key, 0x12),
                            ShellIconDesc::new(icon).size(28.0),
                        );
                    });
                }

                let mut title_col = RawNodeDesc::container().column().gap(4.0);
                title_col.flex_grow = 1.0;
                title_col.min_width = Dim::px(0.0);
                row.container(mix_key(hero_key, 0x13), title_col, |tc| {
                    let mut title_row =
                        RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                    title_row.flex_shrink = 0.0;
                    tc.container(mix_key(hero_key, 0x14), title_row, |tr| {
                        tr.text_primary(
                            mix_key(hero_key, 0x15),
                            &model.hero.title,
                            if is_narrow {
                                typography::font_size::TITLE_LARGE
                            } else {
                                typography::font_size::PAGE_TITLE
                            },
                            typography::weight::SEMIBOLD,
                        );
                        if let Some(badge) = &model.hero.badge {
                            tr.badge(
                                mix_key(hero_key, 0x16),
                                BadgeDesc::new(Rect::ZERO, badge.clone())
                                    .variant(BadgeVariant::Neutral),
                            );
                        }
                        if let Some(version) = &model.hero.version_label {
                            tr.text_muted(
                                mix_key(hero_key, 0x17),
                                version,
                                typography::font_size::CAPTION,
                            );
                        }
                    });

                    if !model.hero.subtitle.is_empty() {
                        tc.text_muted_wrap(
                            mix_key(hero_key, 0x18),
                            &model.hero.subtitle,
                            TextStyle::sized(typography::font_size::BODY),
                        );
                    }
                });
            });

            hooks.render_hero_extra(hero);
        });
    });
}

fn render_recent_items_section(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    view_state: &WelcomeViewState,
    strings: &WelcomeStrings,
    is_narrow: bool,
) {
    if model.recent_items.is_empty()
        && !model.show_recent_empty_state
        && view_state.recent_undo.is_none()
    {
        return;
    }

    let recent_key = mix_key(root_key, 0x5745_7000);
    let heading = model
        .recent_items_title
        .as_deref()
        .unwrap_or(strings.recent_items_title.as_ref());

    let mut sec_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(10.0);
    sec_desc.flex_shrink = 0.0;
    sec_desc.min_width = Dim::px(0.0);

    col.landmark_scope(ScopeId::from_raw(mix_key(recent_key, 0x00f6)), |col| {
        col.declare_semantic(recent_key, Role::Region, heading);
        col.container(recent_key, sec_desc, |sec| {
            let mut hdr_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .align(Align::Center)
                .justify(Justify::SpaceBetween)
                .gap(8.0);
            hdr_desc.flex_shrink = 0.0;
            hdr_desc.min_width = Dim::px(0.0);
            sec.container(mix_key(recent_key, 0x0010), hdr_desc, |hdr| {
                hdr.text_primary(
                    mix_key(recent_key, 0x0011),
                    heading,
                    typography::font_size::TITLE,
                    typography::weight::SEMIBOLD,
                );
                if !model.recent_items.is_empty() {
                    hdr.unscoped(|ui| {
                        ui.button(
                            WELCOME_RECENT_CLEAR_ALL_KEY,
                            ButtonDesc::new(Rect::ZERO, strings.recent_clear_all_label.as_ref())
                                .with_variant(ButtonVariant::Subtle)
                                .with_size(ButtonSize::Sm),
                        );
                    });
                }
            });

            if let Some(undo) = &view_state.recent_undo {
                render_recent_undo_banner(sec, recent_key, undo, strings, is_narrow);
            }

            if model.recent_items.is_empty() {
                let mut empty_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(Edges::xy(16.0, 18.0))
                    .gap(4.0)
                    .radius(CornerRole::Card.base_radius())
                    .fill_token(u32::from(Token::CARD_BG.raw()))
                    .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
                empty_desc.flex_shrink = 0.0;
                empty_desc.min_width = Dim::px(0.0);
                sec.container(mix_key(recent_key, 0x0020), empty_desc, |empty| {
                    empty.text_primary(
                        mix_key(recent_key, 0x0021),
                        strings.recent_empty_title.as_ref(),
                        typography::font_size::BODY,
                        typography::weight::SEMIBOLD,
                    );
                    empty.text_muted_wrap(
                        mix_key(recent_key, 0x0022),
                        strings.recent_empty_description.as_ref(),
                        TextStyle::sized(typography::font_size::CAPTION),
                    );
                });
                return;
            }

            let has_pinned = model.recent_items.iter().any(|item| item.pinned);
            let has_unpinned = model.recent_items.iter().any(|item| !item.pinned);

            if has_pinned {
                render_recent_group(
                    sec,
                    mix_key(recent_key, 0x0100),
                    strings.recent_pinned_group_label.as_ref(),
                    true,
                    &model.recent_items,
                    strings,
                    is_narrow,
                );
            }

            if has_unpinned {
                render_recent_group(
                    sec,
                    mix_key(recent_key, 0x0200),
                    strings.recent_unpinned_group_label.as_ref(),
                    false,
                    &model.recent_items,
                    strings,
                    is_narrow,
                );
            }
        });
    });
}

fn render_recent_undo_banner(
    sec: &mut ViewBuilder<'_>,
    recent_key: u64,
    undo: &WelcomeRecentUndoBuffer,
    strings: &WelcomeStrings,
    is_narrow: bool,
) {
    let banner_key = mix_key(recent_key, 0x0030);
    let message = match undo {
        WelcomeRecentUndoBuffer::Single { item, .. } => {
            format!("{}: {}", strings.recent_undo_single_message, item.title)
        }
        WelcomeRecentUndoBuffer::ClearedAll(items) => {
            format!("{} ({})", strings.recent_undo_cleared_message, items.len())
        }
    };

    let mut banner_desc = if is_narrow {
        RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::xy(14.0, 10.0))
            .gap(8.0)
    } else {
        RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .justify(Justify::SpaceBetween)
            .padding(Edges::xy(14.0, 10.0))
            .gap(12.0)
    };
    banner_desc = banner_desc
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::ACCENT.raw()), 1.0);
    banner_desc.flex_shrink = 0.0;
    banner_desc.min_width = Dim::px(0.0);

    sec.declare_semantic(banner_key, Role::Status, &message);
    sec.container(banner_key, banner_desc, |banner| {
        let mut msg_wrap = RawNodeDesc::container().column();
        msg_wrap.flex_grow = 1.0;
        msg_wrap.min_width = Dim::px(0.0);
        banner.container(mix_key(banner_key, 0x01), msg_wrap, |mw| {
            mw.text_primary(
                mix_key(banner_key, 0x02),
                &message,
                typography::font_size::BODY,
                typography::weight::SEMIBOLD,
            );
        });

        let mut actions_desc = RawNodeDesc::container().row().align(Align::Center).gap(6.0);
        actions_desc.flex_shrink = 0.0;
        banner.container(mix_key(banner_key, 0x03), actions_desc, |actions| {
            actions.unscoped(|ui| {
                ui.button(
                    WELCOME_RECENT_UNDO_KEY,
                    ButtonDesc::new(Rect::ZERO, strings.recent_undo_action_label.as_ref())
                        .with_variant(ButtonVariant::Secondary)
                        .with_size(ButtonSize::Sm),
                );
                ui.button(
                    WELCOME_RECENT_DISMISS_UNDO_KEY,
                    ButtonDesc::new(Rect::ZERO, strings.recent_undo_dismiss_label.as_ref())
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm),
                );
            });
        });
    });
}

fn render_recent_group(
    sec: &mut ViewBuilder<'_>,
    group_key: u64,
    group_label: &str,
    pinned_filter: bool,
    items: &[WelcomeRecentItem],
    strings: &WelcomeStrings,
    is_narrow: bool,
) {
    let mut group_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(6.0);
    group_desc.flex_shrink = 0.0;
    group_desc.min_width = Dim::px(0.0);

    sec.container(group_key, group_desc, |group| {
        group.text_muted(
            mix_key(group_key, 0x01),
            group_label,
            typography::font_size::CAPTION,
        );
        for (orig_idx, item) in items.iter().enumerate() {
            if item.pinned == pinned_filter {
                render_recent_item_row(group, group_key, orig_idx, item, strings, is_narrow);
            }
        }
    });
}

fn render_recent_item_row(
    group: &mut ViewBuilder<'_>,
    group_key: u64,
    orig_idx: usize,
    item: &WelcomeRecentItem,
    strings: &WelcomeStrings,
    is_narrow: bool,
) {
    let row_key = mix_key(group_key, 0x100 + orig_idx as u64);
    let open_key = WelcomeActionDecoder::recent_item_open_key(orig_idx);
    let pin_key = WelcomeActionDecoder::recent_item_pin_key(orig_idx);
    let remove_key = WelcomeActionDecoder::recent_item_remove_key(orig_idx);

    let mut row_desc = if is_narrow {
        RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::xy(14.0, 10.0))
            .gap(8.0)
    } else {
        RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::xy(14.0, 10.0))
            .gap(12.0)
    };
    row_desc = row_desc
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    row_desc.flex_shrink = 0.0;
    row_desc.min_width = Dim::px(0.0);

    group.container(row_key, row_desc, |row| {
        let mut open_desc = RawNodeDesc::container()
            .row()
            .align(Align::Center)
            .gap(10.0)
            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
        open_desc.flex_grow = 1.0;
        open_desc.min_width = Dim::px(0.0);

        let safe_title = sanitize_display_text(&item.title);
        let safe_path = sanitize_display_text(&item.path);

        row.unscoped(|ui| {
            ui.declare_semantic(open_key, Role::ListItem, safe_title.as_ref());
            ui.container(open_key, open_desc, |open| {
                let icon = item.icon.unwrap_or(FluentIcon::Folder);
                let mut icon_box = RawNodeDesc::container()
                    .row()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .width(Dim::px(28.0))
                    .height(Dim::px(28.0))
                    .radius(CornerRole::Control.base_radius())
                    .fill_token(u32::from(Token::SURFACE.raw()));
                icon_box.flex_shrink = 0.0;
                open.container(mix_key(open_key, 0x01), icon_box, |slot| {
                    slot.shell_icon(mix_key(open_key, 0x02), ShellIconDesc::new(icon).size(16.0));
                });

                let mut text_col = RawNodeDesc::container().column().gap(2.0);
                text_col.flex_grow = 1.0;
                text_col.min_width = Dim::px(0.0);
                open.container(mix_key(open_key, 0x03), text_col, |tc| {
                    let mut top_row = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                    top_row.flex_shrink = 0.0;
                    tc.container(mix_key(open_key, 0x04), top_row, |tr| {
                        tr.text_primary(
                            mix_key(open_key, 0x05),
                            safe_title.as_ref(),
                            typography::font_size::BODY,
                            typography::weight::SEMIBOLD,
                        );
                        if !item.path_valid {
                            tr.badge(
                                mix_key(open_key, 0x06),
                                BadgeDesc::new(
                                    Rect::ZERO,
                                    strings.recent_invalid_path_badge.as_ref(),
                                )
                                .variant(BadgeVariant::Warning),
                            );
                        }
                        if let Some(meta) = &item.meta {
                            if !meta.is_empty() {
                                tr.text_muted(
                                    mix_key(open_key, 0x07),
                                    meta,
                                    typography::font_size::CAPTION,
                                );
                            }
                        }
                    });

                    tc.text_muted_wrap(
                        mix_key(open_key, 0x08),
                        safe_path.as_ref(),
                        TextStyle::sized(typography::font_size::CAPTION),
                    );

                    if !item.path_valid {
                        let hint = item.invalid_reason.as_deref().map_or(
                            Cow::Borrowed(strings.recent_invalid_path_hint.as_ref()),
                            sanitize_display_text,
                        );
                        tc.text_muted_wrap(
                            mix_key(open_key, 0x09),
                            hint.as_ref(),
                            TextStyle::sized(typography::font_size::CAPTION),
                        );
                    }
                });
            });
        });

        let pin_label = if item.pinned {
            strings.recent_unpin_label.as_ref()
        } else {
            strings.recent_pin_label.as_ref()
        };
        let mut actions_desc = RawNodeDesc::container().row().align(Align::Center).gap(6.0);
        actions_desc.flex_shrink = 0.0;
        row.container(mix_key(row_key, 0x20), actions_desc, |actions| {
            actions.unscoped(|ui| {
                ui.button(
                    pin_key,
                    ButtonDesc::new(Rect::ZERO, pin_label)
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm)
                        .with_accessible_name(format!("{pin_label}: {}", item.title)),
                );
                ui.button(
                    remove_key,
                    ButtonDesc::new(Rect::ZERO, strings.recent_remove_label.as_ref())
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm)
                        .with_accessible_name(format!(
                            "{}: {}",
                            strings.recent_remove_label, item.title
                        )),
                );
            });
        });
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "declarative renderer passes layout context explicitly without extra wrapper struct"
)]
fn render_sections_slice(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    sections: &[WelcomeSection],
    wizard_step_title: Option<&str>,
    view_state: &WelcomeViewState,
    strings: &WelcomeStrings,
    columns: usize,
    density: typography::geometry::SectionDensity,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    if sections.is_empty() {
        return;
    }

    let sections_key = mix_key(root_key, 0x5745_2000);
    col.landmark_scope(ScopeId::from_raw(mix_key(sections_key, 0x00f6)), |col| {
        col.declare_semantic(
            sections_key,
            Role::Region,
            strings.sections_landmark_label.as_ref(),
        );
        col.section_stack(sections_key, density, |stack| {
            for (section_idx, section) in sections.iter().enumerate() {
                render_section(
                    stack,
                    root_key,
                    section_idx,
                    section,
                    wizard_step_title,
                    view_state,
                    strings,
                    columns,
                    hooks,
                );
            }
        });
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "declarative section renderer passes index, state, and render hooks explicitly"
)]
fn render_section(
    stack: &mut SectionStack<'_, '_>,
    root_key: u64,
    section_idx: usize,
    section: &WelcomeSection,
    wizard_step_title: Option<&str>,
    view_state: &WelcomeViewState,
    strings: &WelcomeStrings,
    columns: usize,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let sec_key = mix_key(root_key, 0x5745_2100 + section_idx as u64);
    let expanded = !section.collapsible || view_state.is_section_expanded(&section.id);
    let skip_header = !section.collapsible
        && (section.title.trim().is_empty()
            || wizard_step_title
                .is_some_and(|step_title| section.title.trim() == step_title.trim()));

    let render_body = |sec: &mut ContentSection<'_, '_>, hooks: &mut dyn WelcomeRenderHooks| {
        if !skip_header {
            if let Some(desc) = &section.description {
                if !desc.is_empty() {
                    sec.text_muted_wrap(
                        mix_key(sec_key, 0x02),
                        desc,
                        TextStyle::sized(typography::font_size::CAPTION),
                    );
                }
            }
        }

        if expanded {
            let chunk_size = columns.max(1);
            for (row_idx, chunk) in section.cards.chunks(chunk_size).enumerate() {
                let row_key = mix_key(sec_key, 0x100 + row_idx as u64);
                sec.row(row_key, 12.0, |row| {
                    for (offset, card) in chunk.iter().enumerate() {
                        let card_idx = row_idx * chunk_size + offset;
                        render_card(row, root_key, section_idx, card_idx, card, strings, hooks);
                    }
                    if chunk.len() < chunk_size {
                        let mut spacer = RawNodeDesc::container().column();
                        spacer.flex_grow = 1.0;
                        spacer.flex_basis = Dim::px(0.0);
                        spacer.min_width = Dim::px(0.0);
                        row.container(mix_key(row_key, 0x00ff), spacer, |_| {});
                    }
                });
            }

            if let Some(slot_id) = &section.custom_slot {
                sec.item(mix_key(sec_key, 0x200), |extra| {
                    hooks.render_section_extra(extra, &section.id, slot_id);
                });
            }
        }
    };

    if skip_header {
        stack.section_untitled(sec_key, |sec| {
            render_body(sec, hooks);
        });
    } else if section.collapsible {
        let toggle_key = WelcomeActionDecoder::section_toggle_key(section_idx);
        let indicator = if expanded { "▾" } else { "▸" };
        let label = format!("{indicator} {}", section.title);
        let hint = if expanded {
            strings.collapse_section_label.as_ref()
        } else {
            strings.expand_section_label.as_ref()
        };
        stack.section_with_header(
            sec_key,
            "",
            |hdr| {
                hdr.unscoped(|ui| {
                    ui.button(
                        toggle_key,
                        ButtonDesc::new(Rect::ZERO, label)
                            .with_variant(ButtonVariant::Subtle)
                            .left_align()
                            .with_accessible_name(format!("{}: {hint}", section.title)),
                    );
                });
            },
            |sec| {
                render_body(sec, hooks);
            },
        );
    } else {
        stack.section(sec_key, &section.title, |sec| {
            render_body(sec, hooks);
        });
    }
}

fn render_card(
    row: &mut ViewBuilder<'_>,
    root_key: u64,
    section_idx: usize,
    card_idx: usize,
    card: &WelcomeCardItem,
    strings: &WelcomeStrings,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let card_key = mix_key(
        root_key,
        0x5745_3000 + ((section_idx as u64) << 12) + card_idx as u64,
    );
    let mut card_desc = RawNodeDesc::container()
        .row()
        .align(Align::Center)
        .padding(Edges::xy(16.0, 14.0))
        .gap(12.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    card_desc.flex_grow = 1.0;
    card_desc.flex_basis = Dim::px(0.0);
    card_desc.min_width = Dim::px(0.0);
    card_desc.min_height = Dim::px(70.0);

    row.container(card_key, card_desc, |c| {
        if let Some(icon) = card.icon {
            let mut icon_box = RawNodeDesc::container()
                .row()
                .align(Align::Center)
                .justify(Justify::Center)
                .width(Dim::px(32.0))
                .height(Dim::px(32.0))
                .radius(CornerRole::Control.base_radius())
                .fill_token(u32::from(Token::SURFACE.raw()));
            icon_box.flex_shrink = 0.0;
            c.container(mix_key(card_key, 0x01), icon_box, |slot| {
                slot.shell_icon(mix_key(card_key, 0x02), ShellIconDesc::new(icon).size(18.0));
            });
        }

        let mut text_col = RawNodeDesc::container().column().gap(4.0);
        text_col.flex_grow = 1.0;
        text_col.min_width = Dim::px(0.0);
        c.container(mix_key(card_key, 0x03), text_col, |tc| {
            let mut header_row = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
            header_row.flex_shrink = 0.0;
            tc.container(mix_key(card_key, 0x04), header_row, |hr| {
                hr.text_primary(
                    mix_key(card_key, 0x05),
                    &card.title,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
                if let Some(badge) = &card.status_badge {
                    hr.badge(
                        mix_key(card_key, 0x06),
                        BadgeDesc::new(Rect::ZERO, badge.clone())
                            .variant(badge_variant(card.status_tone)),
                    );
                }
            });
            if !card.description.is_empty() {
                tc.text_muted_wrap(
                    mix_key(card_key, 0x07),
                    &card.description,
                    TextStyle::sized(typography::font_size::CAPTION),
                );
            }
        });

        let mut trailing_desc = RawNodeDesc::container().row().align(Align::Center).gap(6.0);
        trailing_desc.flex_shrink = 0.0;
        c.container(
            mix_key(card_key, 0x08),
            trailing_desc,
            |trailing| match &card.interaction {
                WelcomeCardInteraction::Action => {
                    let action_key = WelcomeActionDecoder::card_action_key(section_idx, card_idx);
                    let desc = ButtonDesc::new(Rect::ZERO, "›")
                        .with_variant(ButtonVariant::Secondary)
                        .with_size(ButtonSize::Sm)
                        .with_accessible_name(card.title.clone());
                    trailing.unscoped(|ui| {
                        ui.add(action_key, DisableableWidget::new(desc, card.disabled));
                    });
                }
                WelcomeCardInteraction::Toggle { enabled } => {
                    let toggle_key = WelcomeActionDecoder::card_toggle_key(section_idx, card_idx);
                    let desc = SwitchDesc::new(Rect::ZERO, "")
                        .with_accessible_name(card.title.clone())
                        .with_hidden_label()
                        .with_on(*enabled)
                        .with_state_labels(strings.toggle_on.as_ref(), strings.toggle_off.as_ref());
                    trailing.unscoped(|ui| {
                        ui.add(toggle_key, DisableableWidget::new(desc, card.disabled));
                    });
                }
                WelcomeCardInteraction::CustomSlot(slot_id) => {
                    hooks.render_card_trailing(trailing, &card.id, slot_id);
                }
                WelcomeCardInteraction::Informational => {}
            },
        );
    });
}

fn render_quick_actions_slice(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    title_override: Option<&str>,
    actions: &[WelcomeQuickAction],
    strings: &WelcomeStrings,
    columns: usize,
    density: typography::geometry::SectionDensity,
) {
    if actions.is_empty() {
        return;
    }

    let qa_key = mix_key(root_key, 0x5745_4000);
    let heading = title_override.unwrap_or(strings.quick_actions_title.as_ref());
    col.section_stack(qa_key, density, |stack| {
        stack.section(mix_key(qa_key, 0x0010), heading, |sec| {
            let chunk_size = columns.max(1);
            for (row_idx, chunk) in actions.chunks(chunk_size).enumerate() {
                let row_key = mix_key(qa_key, 0x100 + row_idx as u64);
                sec.item(mix_key(qa_key, 0x200 + row_idx as u64), |wrap| {
                    let mut row_desc = RawNodeDesc::container()
                        .row()
                        .align(Align::Stretch)
                        .width(Dim::percent(100.0))
                        .gap(10.0);
                    row_desc.flex_shrink = 0.0;
                    row_desc.min_width = Dim::px(0.0);

                    wrap.container(row_key, row_desc, |row| {
                        for (offset, action) in chunk.iter().enumerate() {
                            let action_idx = row_idx * chunk_size + offset;
                            render_quick_action_tile(row, action_idx, action);
                        }
                        if chunk.len() < chunk_size {
                            let mut spacer = RawNodeDesc::container().column();
                            spacer.flex_grow = 1.0;
                            spacer.flex_basis = Dim::px(0.0);
                            spacer.min_width = Dim::px(0.0);
                            row.container(mix_key(row_key, 0x00ff), spacer, |_| {});
                        }
                    });
                });
            }
        });
    });
}

fn render_quick_action_tile(
    row: &mut ViewBuilder<'_>,
    action_idx: usize,
    action: &WelcomeQuickAction,
) {
    let action_key = WelcomeActionDecoder::quick_action_key(action_idx);
    let mut tile_desc = RawNodeDesc::container()
        .row()
        .align(Align::Center)
        .padding(Edges::ltrb(17.0, 12.0, 14.0, 12.0))
        .gap(12.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    tile_desc.flex_grow = 1.0;
    tile_desc.flex_basis = Dim::px(0.0);
    tile_desc.min_width = Dim::px(0.0);
    tile_desc.min_height = Dim::px(64.0);
    if !action.disabled {
        tile_desc = tile_desc.flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE);
    }

    row.unscoped(|ui| {
        ui.declare_semantic(action_key, Role::Button, &action.title);
        ui.container(action_key, tile_desc, |tile| {
            if let Some(icon) = action.icon {
                let mut icon_box = RawNodeDesc::container()
                    .row()
                    .align(Align::Center)
                    .justify(Justify::Center)
                    .width(Dim::px(28.0))
                    .height(Dim::px(28.0))
                    .radius(CornerRole::Control.base_radius())
                    .fill_token(u32::from(Token::SURFACE.raw()));
                icon_box.flex_shrink = 0.0;
                tile.container(mix_key(action_key, 0x01), icon_box, |slot| {
                    slot.shell_icon(
                        mix_key(action_key, 0x02),
                        ShellIconDesc::new(icon).size(16.0),
                    );
                });
            }

            let mut text_col = RawNodeDesc::container().column().gap(2.0);
            text_col.flex_grow = 1.0;
            text_col.min_width = Dim::px(0.0);
            tile.container(mix_key(action_key, 0x03), text_col, |tc| {
                tc.text_primary(
                    mix_key(action_key, 0x04),
                    &action.title,
                    typography::font_size::BODY,
                    typography::weight::SEMIBOLD,
                );
                if let Some(sub) = &action.subtitle {
                    if !sub.is_empty() {
                        tc.text_muted_wrap(
                            mix_key(action_key, 0x05),
                            sub,
                            TextStyle::sized(typography::font_size::CAPTION),
                        );
                    }
                }
            });
        });
    });
}

fn render_wizard_step_rail(
    split: &mut ViewBuilder<'_>,
    root_key: u64,
    steps: &[WelcomeStep],
    active_step: usize,
) {
    let rail_key = mix_key(root_key, 0x5745_6001);
    let mut rail_desc = RawNodeDesc::container()
        .column()
        .width(Dim::px(188.0))
        .padding(Edges::all(10.0))
        .gap(4.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    rail_desc.flex_shrink = 0.0;
    rail_desc.min_width = Dim::px(188.0);

    split.container(rail_key, rail_desc, |rail| {
        for (idx, step) in steps.iter().enumerate() {
            let is_active = idx == active_step;
            let label = format!("{}. {}", idx + 1, step.title);
            let variant = if is_active {
                ButtonVariant::Secondary
            } else {
                ButtonVariant::Subtle
            };
            let btn = ButtonDesc::new(Rect::ZERO, label)
                .with_variant(variant)
                .with_size(ButtonSize::Sm)
                .left_align()
                .with_accessible_name(step.title.clone());
            rail.unscoped(|ui| {
                ui.button(WelcomeActionDecoder::step_key(idx), btn);
            });
        }
    });
}

fn render_wizard_step_header(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    step_idx: usize,
    step: &WelcomeStep,
    is_narrow: bool,
) {
    let hdr_key = mix_key(root_key, 0x5745_6100 + step_idx as u64);
    let mut hdr_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(4.0);
    hdr_desc.flex_shrink = 0.0;
    hdr_desc.min_width = Dim::px(0.0);

    col.container(hdr_key, hdr_desc, |hdr| {
        hdr.text_primary(
            mix_key(hdr_key, 0x01),
            &step.title,
            if is_narrow {
                typography::font_size::TITLE
            } else {
                typography::font_size::TITLE_LARGE
            },
            typography::weight::SEMIBOLD,
        );
        if let Some(sub) = &step.subtitle {
            if !sub.is_empty() {
                hdr.text_muted_wrap(
                    mix_key(hdr_key, 0x02),
                    sub,
                    TextStyle::sized(typography::font_size::BODY),
                );
            }
        }
    });
}

fn render_wizard_highlights(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    step_idx: usize,
    highlights: &[String],
) {
    if highlights.is_empty() {
        return;
    }
    let hl_key = mix_key(root_key, 0x5745_6200 + step_idx as u64);
    let mut hl_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(4.0);
    hl_desc.flex_shrink = 0.0;
    hl_desc.min_width = Dim::px(0.0);

    col.container(hl_key, hl_desc, |list| {
        for (idx, item) in highlights.iter().enumerate() {
            let item_key = mix_key(hl_key, 0x10 + idx as u64);
            let mut card_desc = RawNodeDesc::container()
                .row()
                .align(Align::Center)
                .width(Dim::percent(100.0))
                .padding(Edges::xy(16.0, 12.0))
                .radius(CornerRole::Card.base_radius())
                .fill_token(u32::from(Token::CARD_BG.raw()))
                .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
            card_desc.flex_shrink = 0.0;
            card_desc.min_width = Dim::px(0.0);
            list.container(item_key, card_desc, |c| {
                c.text_primary(
                    mix_key(item_key, 0x01),
                    item,
                    typography::font_size::BODY,
                    typography::weight::REGULAR,
                );
            });
        }
    });
}

fn render_wizard_step_note(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    step_idx: usize,
    step: &WelcomeStep,
) {
    if step.footer_note.is_none() && step.extra_link.is_none() {
        return;
    }
    let note_key = mix_key(root_key, 0x5745_6300 + step_idx as u64);
    let mut note_desc = RawNodeDesc::container()
        .row()
        .align(Align::Center)
        .justify(Justify::SpaceBetween)
        .width(Dim::percent(100.0))
        .gap(10.0);
    note_desc.flex_shrink = 0.0;
    note_desc.min_width = Dim::px(0.0);

    col.container(note_key, note_desc, |row| {
        if let Some(note) = &step.footer_note {
            if !note.is_empty() {
                row.text_muted_wrap(
                    mix_key(note_key, 0x01),
                    note,
                    TextStyle::sized(typography::font_size::CAPTION),
                );
            }
        }
        if let Some(link) = &step.extra_link {
            let link_key = WelcomeActionDecoder::step_extra_link_key(step_idx);
            row.unscoped(|ui| {
                ui.button(
                    link_key,
                    ButtonDesc::new(Rect::ZERO, link.label.clone())
                        .with_variant(ButtonVariant::Subtle)
                        .with_size(ButtonSize::Sm),
                );
            });
        }
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "sticky wizard footer wrapper passes layout bounds, step indices, and hooks explicitly"
)]
fn render_wizard_sticky_footer(
    root: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    step_idx: usize,
    total_steps: usize,
    strings: &WelcomeStrings,
    max_width: f32,
    pad_x: f32,
    viewport_width: f32,
    is_narrow: bool,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let footer_key = mix_key(root_key, 0x5745_5000);
    let sticky_key = mix_key(root_key, 0x5745_5100);
    let mut sticky_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(0.0);
    sticky_desc.flex_shrink = 0.0;
    sticky_desc.min_width = Dim::px(0.0);

    root.container(sticky_key, sticky_desc, |sticky| {
        let mut divider_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .height(Dim::px(1.0))
            .fill_token(u32::from(Token::DIVIDER.raw()));
        divider_desc.flex_shrink = 0.0;
        sticky.container(mix_key(footer_key, 0x01), divider_desc, |_| {});

        let mut bar_pad_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::ltrb(
                pad_x,
                if is_narrow { 12.0 } else { 14.0 },
                pad_x,
                if is_narrow { 12.0 } else { 16.0 },
            ));
        bar_pad_desc.flex_shrink = 0.0;
        bar_pad_desc.min_width = Dim::px(0.0);

        sticky.container(mix_key(footer_key, 0x02), bar_pad_desc, |bar| {
            let mut inner_desc = RawNodeDesc::container().column().width(Dim::percent(100.0));
            inner_desc.max_width = Dim::px(max_width);
            inner_desc.min_width = Dim::px(0.0);
            inner_desc.flex_shrink = 0.0;

            let stack_footer = viewport_width.is_finite() && viewport_width < 560.0;
            bar.container(mix_key(footer_key, 0x03), inner_desc, |inner| {
                render_wizard_footer(
                    inner,
                    root_key,
                    model,
                    step_idx,
                    total_steps,
                    strings,
                    stack_footer,
                    hooks,
                );
            });
        });
    });
}

#[expect(
    clippy::too_many_arguments,
    reason = "wizard footer renderer takes step indices, model, strings, and hooks explicitly"
)]
fn render_wizard_footer(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    step_idx: usize,
    total_steps: usize,
    strings: &WelcomeStrings,
    stack_footer: bool,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let footer_key = mix_key(root_key, 0x5745_5000);
    let is_first = step_idx == 0;
    let is_last = step_idx.saturating_add(1) >= total_steps;

    let mut footer_desc = if stack_footer {
        RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(10.0)
    } else {
        RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .justify(Justify::SpaceBetween)
            .gap(12.0)
    };
    footer_desc.flex_shrink = 0.0;
    footer_desc.min_width = Dim::px(0.0);

    col.container(footer_key, footer_desc, |footer| {
        let mut left_desc = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
        left_desc.flex_shrink = 0.0;
        footer.container(mix_key(footer_key, 0x10), left_desc, |left| {
            if !is_last && model.footer.secondary_action_id.is_some() {
                let skip_label = model
                    .footer
                    .secondary_action_label
                    .as_deref()
                    .unwrap_or(strings.skip_label.as_ref());
                left.unscoped(|ui| {
                    ui.button(
                        WELCOME_SECONDARY_ACTION_KEY,
                        ButtonDesc::new(Rect::ZERO, skip_label).with_variant(ButtonVariant::Subtle),
                    );
                });
            } else if is_last && model.footer.show_on_startup_visible {
                let label = model
                    .footer
                    .show_on_startup_label
                    .as_deref()
                    .unwrap_or(strings.show_on_startup_label.as_ref());
                left.unscoped(|ui| {
                    ui.checkbox(
                        WELCOME_SHOW_ON_STARTUP_KEY,
                        CheckboxDesc::new(Rect::ZERO, label)
                            .with_checked(model.footer.show_on_startup),
                    );
                });
            }
            hooks.render_footer_extra(left);
        });

        let mut center_desc = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
        center_desc.flex_shrink = 0.0;
        footer.container(mix_key(footer_key, 0x30), center_desc, |center| {
            let pager_key = mix_key(footer_key, 0x31);
            let display_step = step_idx.saturating_add(1);
            let pager_desc = PaginationDesc::new(Rect::ZERO, total_steps, display_step)
                .with_style(PaginationStyle::Dots);
            center.unscoped(|ui| {
                ui.add(pager_key, pager_desc);
            });
            center.text_muted(
                mix_key(footer_key, 0x32),
                format!("{display_step} / {total_steps}"),
                typography::font_size::CAPTION,
            );
        });

        let mut right_desc = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
        right_desc.flex_shrink = 0.0;
        footer.container(mix_key(footer_key, 0x20), right_desc, |right| {
            if model.footer.show_close_button {
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_CLOSE_BUTTON_KEY,
                        ButtonDesc::new(Rect::ZERO, strings.close_label.as_ref())
                            .with_variant(ButtonVariant::Subtle),
                    );
                });
            }
            if !is_first {
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_WIZARD_PREV_KEY,
                        ButtonDesc::new(Rect::ZERO, strings.back_label.as_ref())
                            .with_variant(ButtonVariant::Secondary),
                    );
                });
            }
            if is_last {
                let finish_label = model
                    .footer
                    .primary_action_label
                    .as_deref()
                    .unwrap_or(strings.finish_label.as_ref());
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_WIZARD_FINISH_KEY,
                        ButtonDesc::new(Rect::ZERO, finish_label)
                            .with_variant(ButtonVariant::Primary),
                    );
                });
            } else {
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_WIZARD_NEXT_KEY,
                        ButtonDesc::new(Rect::ZERO, strings.next_label.as_ref())
                            .with_variant(ButtonVariant::Primary),
                    );
                });
            }
        });
    });
}

fn render_footer(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    strings: &WelcomeStrings,
    is_narrow: bool,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let footer_key = mix_key(root_key, 0x5745_5000);
    let mut divider_desc = RawNodeDesc::container()
        .width(Dim::percent(100.0))
        .height(Dim::px(1.0))
        .fill_token(u32::from(Token::DIVIDER.raw()));
    divider_desc.flex_shrink = 0.0;
    col.container(mix_key(footer_key, 0x01), divider_desc, |_| {});

    let mut footer_desc = if is_narrow {
        RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(12.0)
    } else {
        RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .justify(Justify::SpaceBetween)
            .gap(12.0)
    };
    footer_desc.flex_shrink = 0.0;
    footer_desc.min_width = Dim::px(0.0);

    col.container(footer_key, footer_desc, |footer| {
        let mut left_desc = RawNodeDesc::container()
            .row()
            .align(Align::Center)
            .gap(10.0);
        left_desc.flex_shrink = 0.0;
        footer.container(mix_key(footer_key, 0x10), left_desc, |left| {
            if model.footer.show_on_startup_visible {
                let label = model
                    .footer
                    .show_on_startup_label
                    .as_deref()
                    .unwrap_or(strings.show_on_startup_label.as_ref());
                left.unscoped(|ui| {
                    ui.checkbox(
                        WELCOME_SHOW_ON_STARTUP_KEY,
                        CheckboxDesc::new(Rect::ZERO, label)
                            .with_checked(model.footer.show_on_startup),
                    );
                });
            }
            hooks.render_footer_extra(left);
        });

        let mut right_desc = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
        right_desc.flex_shrink = 0.0;
        footer.container(mix_key(footer_key, 0x20), right_desc, |right| {
            if model.footer.show_close_button {
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_CLOSE_BUTTON_KEY,
                        ButtonDesc::new(Rect::ZERO, strings.close_label.as_ref())
                            .with_variant(ButtonVariant::Subtle),
                    );
                });
            }
            if model.footer.secondary_action_id.is_some() {
                let label = model
                    .footer
                    .secondary_action_label
                    .as_deref()
                    .unwrap_or(strings.secondary_action_label.as_ref());
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_SECONDARY_ACTION_KEY,
                        ButtonDesc::new(Rect::ZERO, label).with_variant(ButtonVariant::Secondary),
                    );
                });
            }
            if model.footer.primary_action_id.is_some() {
                let label = model
                    .footer
                    .primary_action_label
                    .as_deref()
                    .unwrap_or(strings.primary_action_label.as_ref());
                right.unscoped(|ui| {
                    ui.button(
                        WELCOME_PRIMARY_ACTION_KEY,
                        ButtonDesc::new(Rect::ZERO, label).with_variant(ButtonVariant::Primary),
                    );
                });
            }
        });
    });
}

#[allow(dead_code)]
const fn _assert_fluent_icon_available(_: FluentIcon) {}
