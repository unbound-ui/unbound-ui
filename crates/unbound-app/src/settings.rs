use crate::ScrollViewConfig;
pub use crate::settings_archetypes::{
    SettingsExpandableListItem, SettingsHeroHeader, SettingsListItemCard, SettingsListToolbar,
    SettingsUpdateHero, format_settings_metadata,
};
use accesskit::{Live, Role};
use unbound_a11y::SemanticIntent;
use unbound_abi::{Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_icons::FluentIcon;
use unbound_input::commands::builtin_contexts;
use unbound_input::{FocusCause, FocusScope, KeyDisplayDialect, PointerButton, ScopeId};
use unbound_math::{Rect, Vec2};
use unbound_theme::OverlayElevationTier;
pub use unbound_theme::SectionDensity;
use unbound_widgets::divider::DividerDesc;
use unbound_widgets::kbd::{KbdSize, KbdVariant};
use unbound_widgets::menu::{
    MENU_ITEM_HEIGHT, MENU_RADIUS, MenuItem, arbitrate_row_shortcut_aligned,
    measure_shortcut_column_width,
};
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::overlay::{PlacedPopup, Placement, place_adaptive_popup};
use unbound_widgets::shortcut_hint::{ShortcutHintDesc, emit_shortcut_hint};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonTokens, ButtonVariant, ControlState, REORDER_HANDLE_INSET_X,
    REORDER_HANDLE_SLOT_HEIGHT, REORDER_HANDLE_SLOT_WIDTH, ReorderDirection, ReorderGhostBarWidget,
    ReorderHandleSlotWidget, ReorderInsertionLineWidget, ReorderOutcome, ReorderableListController,
    SegmentedDesc, SelectDesc, ShellIconDesc, SurfaceChrome, SwitchDesc, TextCtx, UiWidget,
    WidgetOutput, reorder_command_intent_key, reorder_ghost_overlay_key, reorder_grab_cancel_key,
    reorder_grab_toggle_key, reorder_handle_key, reorder_insertion_line_key,
    reorder_item_scope_key, reorder_item_wrapper_key, reorder_live_region_key,
};
pub use unbound_widgets::{SettingsCardIconPolicy, SettingsIconSlot, SettingsIconSlotWidget};

use crate::{AppContext, AppEvent, AppKey, KeyDiscriminator, ViewBuilder, mix_key};
use unbound_world::NodeId;

const OVERFLOW_TRIGGER_SIZE: f32 = 28.0;
const OVERFLOW_POPUP_MIN_WIDTH: f32 = 160.0;
const OVERFLOW_POPUP_MAX_WIDTH: f32 = 320.0;
const OVERFLOW_POPUP_PAD_Y: f32 = 4.0;
const OVERFLOW_POPUP_VIEWPORT_MARGIN: f32 = 8.0;
const OVERFLOW_SEPARATOR_HEIGHT: f32 = 9.0;
const OVERFLOW_ITEM_INSET_X: f32 = 4.0;
const OVERFLOW_ITEM_INSET_Y: f32 = 2.0;

const SETTINGS_EXPANDER_ANIM_DURATION_S: f32 = 0.18;
pub(crate) const SETTINGS_CARD_COMPACT_THRESHOLD: f32 = 440.0;

fn text_col_grow_clipped(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    gap: f32,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let mut desc = RawNodeDesc::container()
        .column()
        .gap(gap)
        .flags(NodeFlags::CLIP);
    desc.min_width = Dim::px(0.0);
    desc.min_height = Dim::px(0.0);
    desc.flex_grow = 1.0;
    desc.flex_basis = Dim::px(0.0);
    parent.container(key, desc, build);
}

fn text_col_stacked_clipped(
    parent: &mut ViewBuilder<'_>,
    key: u64,
    gap: f32,
    build: impl FnOnce(&mut ViewBuilder<'_>),
) {
    let mut desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(gap)
        .flags(NodeFlags::CLIP);
    desc.min_width = Dim::px(0.0);
    desc.min_height = Dim::px(0.0);
    desc.flex_shrink = 0.0;
    parent.container(key, desc, build);
}

fn emit_wrapped_row_labels(
    left: &mut ViewBuilder<'_>,
    title_key: u64,
    subtitle_key: u64,
    title: String,
    subtitle: String,
    title_weight: u16,
) {
    let mut title_style =
        unbound_text::TextStyle::sized(unbound_theme::typography::font_size::BODY);
    title_style.weight = title_weight;
    left.text_primary_wrap(title_key, title, title_style);
    if !subtitle.is_empty() {
        let subtitle_style =
            unbound_text::TextStyle::sized(unbound_theme::typography::font_size::CAPTION);
        left.text_muted_wrap(subtitle_key, subtitle, subtitle_style);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsExpanderAnimState {
    pub target_expanded: bool,
    pub linear_progress: f32,
    pub progress: f32,
    pub measured_body_height: f32,
    just_settled: bool,
}

impl SettingsExpanderAnimState {
    #[must_use]
    pub fn new(expanded: bool) -> Self {
        let initial = if expanded { 1.0 } else { 0.0 };
        Self {
            target_expanded: expanded,
            linear_progress: initial,
            progress: initial,
            measured_body_height: 0.0,
            just_settled: false,
        }
    }

    #[must_use]
    pub fn is_transitioning(&self) -> bool {
        let target = if self.target_expanded {
            1.0_f32
        } else {
            0.0_f32
        };
        (self.progress - target).abs() > 1e-4
    }

    pub fn step(&mut self, dt: f32, policy: unbound_anim::MotionPolicy) -> bool {
        let target = if self.target_expanded {
            1.0_f32
        } else {
            0.0_f32
        };
        let prev = self.progress;
        let was_transitioning = (prev - target).abs() > 1e-4;
        if policy.should_snap_for(unbound_anim::MotionCategory::Movement, false) {
            self.linear_progress = target;
            self.progress = target;
            if was_transitioning {
                self.just_settled = true;
            }
            return (self.progress - prev).abs() > 1e-4;
        }
        let delta = policy.effective_dt_for(unbound_anim::MotionCategory::Movement, dt)
            / SETTINGS_EXPANDER_ANIM_DURATION_S;
        if self.linear_progress < target {
            self.linear_progress = (self.linear_progress + delta).min(target);
        } else if self.linear_progress > target {
            self.linear_progress = (self.linear_progress - delta).max(target);
        }
        let t = self.linear_progress.clamp(0.0, 1.0);
        self.progress = t * t * (3.0 - 2.0 * t);
        if was_transitioning && !self.is_transitioning() {
            self.just_settled = true;
        }
        (self.progress - prev).abs() > 1e-4
    }
}

#[must_use]
pub fn select_option_key(select_key: u64, index: usize) -> u64 {
    mix_key(select_key, 0x5e1000 | (index as u64))
}

#[must_use]
pub fn select_popup_key(select_key: u64) -> u64 {
    mix_key(select_key, 0x005e_1000_f100)
}

#[must_use]
pub fn overflow_menu_item_key(trigger_key: u64, index: usize) -> u64 {
    mix_key(trigger_key, 0x0f10_0000_0000u64 ^ (index as u64))
}

#[must_use]
pub fn overflow_menu_popup_key(trigger_key: u64) -> u64 {
    mix_key(trigger_key, 0x0f10_ffff_f100u64)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCardDensity {
    #[default]
    Standard,
    Compact,
}

type SettingsSlotCallback<'a> = &'a mut dyn FnMut(&mut ViewBuilder<'_>, u64);

pub struct SettingsCard<'a, 'b> {
    pub view: &'b mut ViewBuilder<'a>,
    pub card_key: u64,
    pub row_count: usize,
    pub density: SettingsCardDensity,
    pub in_expander: bool,
}

impl<'a, 'b> SettingsCard<'a, 'b> {
    #[must_use]
    pub fn new(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Standard,
            in_expander: false,
        }
    }

    #[must_use]
    pub fn new_compact(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Compact,
            in_expander: false,
        }
    }

    #[must_use]
    pub fn new_in_expander(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Standard,
            in_expander: true,
        }
    }

    #[must_use]
    pub fn new_compact_in_expander(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            view,
            card_key,
            row_count: 0,
            density: SettingsCardDensity::Compact,
            in_expander: true,
        }
    }

    fn resolved_standard_trailing_inset(&self) -> f32 {
        if self.in_expander {
            unbound_theme::typography::geometry::SETTINGS_TRAILING_EXPANDER_INSET
        } else {
            unbound_theme::typography::geometry::SETTINGS_TRAILING_INSET
        }
    }

    fn emit_row_divider(&mut self, div_key: u64) -> NodeId {
        self.view
            .divider(div_key, DividerDesc::settings_card_rule())
    }

    pub fn auto_divider(&mut self, next_key: u64) {
        if self.row_count > 0 {
            let div_key = mix_key(next_key, 0xd171de);
            let _ = self.emit_row_divider(div_key);
        }
        self.row_count += 1;
    }

    pub fn divider(&mut self) -> NodeId {
        let div_key = mix_key(self.card_key, 0xd17100 | (self.row_count as u64));
        self.row_count += 1;
        self.emit_row_divider(div_key)
    }

    fn is_narrow(&self) -> bool {
        let available_width = self
            .view
            .widget_rect(self.card_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.view.viewport_rect().size.x);
        available_width < SETTINGS_CARD_COMPACT_THRESHOLD
    }

    fn build_settings_row_dyn(
        &mut self,
        raw_key: u64,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();

        let (base_left_inset, pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => {
                let trailing_inset = self.resolved_standard_trailing_inset();
                if self.in_expander {
                    (geo::SETTINGS_ROW_TEXT_INSET, 10.0, trailing_inset)
                } else {
                    (geo::SETTINGS_ICONLESS_TEXT_INSET, 12.0, trailing_inset)
                }
            }
            SettingsCardDensity::Compact => (16.0, 10.0, 16.0),
        };
        let left_inset = if narrow { 16.0 } else { base_left_inset };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let title_weight = unbound_theme::typography::weight::REGULAR;
        let min_h = min_height_override.unwrap_or(match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander {
                    geo::SETTINGS_EXPANDER_ITEM_HEIGHT
                } else {
                    geo::SETTINGS_CARD_MIN_HEIGHT
                }
            }
            SettingsCardDensity::Compact => 44.0,
        });
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(
                left_inset,
                pad_y,
                right_inset,
                pad_y,
            ))
            .gap(if narrow { 8.0 } else { 2.0 })
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                text_col_stacked_clipped(row, mix_key(raw_key, 0x5E77_0002), 2.0, |left| {
                    emit_wrapped_row_labels(
                        left,
                        mix_key(raw_key, 0x5E77_0003),
                        mix_key(raw_key, 0x5E77_0004),
                        title,
                        subtitle,
                        title_weight,
                    );
                });
                row.row_start(mix_key(raw_key, 0x5E77_0005), 8.0, |right| {
                    right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                });
            } else {
                row.row_space_between_safe(mix_key(raw_key, 0x5E77_0001), 12.0, |r| {
                    text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0002), 2.0, |left| {
                        emit_wrapped_row_labels(
                            left,
                            mix_key(raw_key, 0x5E77_0003),
                            mix_key(raw_key, 0x5E77_0004),
                            title,
                            subtitle,
                            title_weight,
                        );
                    });
                    r.row_center(mix_key(raw_key, 0x5E77_0005), 8.0, |right| {
                        right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                    });
                });
            }
        })
    }

    #[inline]
    fn build_settings_row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_dyn(
            key.into_u64(),
            title.into(),
            subtitle.into(),
            highlighted,
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn build_settings_row_with_icon_slot_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon_or_handle_dyn(
            raw_key,
            icon_slot,
            None,
            title,
            subtitle,
            highlighted,
            min_height_override,
            control,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn build_settings_row_with_icon_or_handle_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        handle_slot: Option<(u64, ReorderHandleSlotWidget)>,
        title: String,
        subtitle: String,
        highlighted: bool,
        min_height_override: Option<f32>,
        control: &mut dyn FnMut(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        if handle_slot.is_none() && !icon_slot.has_icon() {
            return self.build_settings_row_dyn(
                raw_key,
                title,
                subtitle,
                highlighted,
                min_height_override,
                control,
            );
        }

        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let (pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => (
                if self.in_expander { 10.0 } else { 12.0 },
                self.resolved_standard_trailing_inset(),
            ),
            SettingsCardDensity::Compact => (10.0, 16.0),
        };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let title_weight = unbound_theme::typography::weight::REGULAR;

        let min_h = min_height_override.unwrap_or(match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander {
                    geo::SETTINGS_EXPANDER_ITEM_HEIGHT
                } else {
                    geo::SETTINGS_CARD_MIN_HEIGHT
                }
            }
            SettingsCardDensity::Compact => 44.0,
        });
        let left_pad = if self.in_expander && !narrow {
            geo::SETTINGS_ROW_TEXT_INSET
        } else {
            geo::SETTINGS_ROW_ICON_INSET
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(
                left_pad,
                pad_y,
                right_inset,
                pad_y,
            ))
            .gap(if narrow { 8.0 } else { 2.0 })
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.min_height = Dim::px(min_h);
        row_desc.flex_shrink = 0.0;

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            if narrow {
                row.row_start(
                    mix_key(raw_key, 0x5E77_0001),
                    geo::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0004),
                                mix_key(raw_key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                    },
                );
                row.row_start(mix_key(raw_key, 0x5E77_0006), 8.0, |right| {
                    right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                });
            } else {
                row.row_start(
                    mix_key(raw_key, 0x5E77_0001),
                    geo::SETTINGS_ROW_ICON_GAP,
                    |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0004),
                                mix_key(raw_key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(raw_key, 0x5E77_0006), 8.0, |right| {
                            right.with_settings_trailing_slot(true, |slot| control(slot, raw_key))
                        });
                    },
                );
            }
        })
    }

    #[inline]
    fn build_settings_row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_with_icon_slot_dyn(
            key.into_u64(),
            SettingsIconSlot::fluent(icon),
            title.into(),
            subtitle.into(),
            highlighted,
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    pub fn row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut control = Some(control);
        self.build_settings_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            false,
            None,
            &mut |ui, k| {
                if let Some(c) = control.take() {
                    c(ui, k);
                }
            },
        )
    }

    pub fn row_with_icon_policy(
        &mut self,
        key: impl KeyDiscriminator,
        policy: SettingsCardIconPolicy,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.row_with_icon_slot(key, policy, title, subtitle, control)
    }

    pub fn settings_row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row(key, title, subtitle, false, control)
    }

    pub fn settings_row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon(key, icon, title, subtitle, false, control)
    }

    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.settings_row(key, title, subtitle, control)
    }

    pub fn row_with_icon(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.settings_row_with_icon(key, icon, title, subtitle, control)
    }

    pub fn row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row(key, title, subtitle, highlighted, control)
    }

    pub fn row_with_icon_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon: FluentIcon,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.build_settings_row_with_icon(key, icon, title, subtitle, highlighted, control)
    }

    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.custom_row_highlighted(key, false, build)
    }

    pub fn custom_row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        highlighted: bool,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let raw_key = key.into_u64();
        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let (pad_left, pad_y, pad_right, gap) = match self.density {
            SettingsCardDensity::Standard => {
                let left = if self.in_expander && !narrow {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                };
                let right = if narrow {
                    16.0
                } else {
                    self.resolved_standard_trailing_inset()
                };
                (left, 12.0, right, 0.0)
            }
            SettingsCardDensity::Compact => (16.0, 10.0, 16.0, 6.0),
        };
        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(pad_left, pad_y, pad_right, pad_y))
            .gap(gap);
        if highlighted {
            row_desc = row_desc
                .radius(unbound_theme::CornerRole::Card.base_radius())
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_shrink = 0.0;
        self.view.container(raw_key, row_desc, |row| {
            row.with_settings_trailing_slot(false, build);
        })
    }

    #[expect(clippy::too_many_arguments)]
    fn build_full_width_row_with_icon_slot_dyn(
        &mut self,
        raw_key: u64,
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        highlighted: bool,
        header_action: Option<SettingsSlotCallback<'_>>,
        content: SettingsSlotCallback<'_>,
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        self.auto_divider(raw_key);
        let narrow = self.is_narrow();
        let has_icon = icon_slot.has_icon();
        let (pad_y, pad_right) = match self.density {
            SettingsCardDensity::Standard => (
                if self.in_expander { 10.0 } else { 12.0 },
                self.resolved_standard_trailing_inset(),
            ),
            SettingsCardDensity::Compact => (10.0, 16.0),
        };
        let right_inset = if narrow { 16.0 } else { pad_right };
        let header_left_inset = match self.density {
            SettingsCardDensity::Standard => {
                if self.in_expander && !narrow {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else if narrow {
                    16.0
                } else if has_icon {
                    geo::SETTINGS_ROW_ICON_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                }
            }
            SettingsCardDensity::Compact => 16.0,
        };
        let content_left_inset = match self.density {
            SettingsCardDensity::Standard => {
                if narrow {
                    16.0
                } else if self.in_expander || has_icon {
                    geo::SETTINGS_ROW_TEXT_INSET
                } else {
                    geo::SETTINGS_ICONLESS_TEXT_INSET
                }
            }
            SettingsCardDensity::Compact => 16.0,
        };
        let title_weight = unbound_theme::typography::weight::REGULAR;

        let mut row_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(0.0, pad_y, 0.0, pad_y))
            .gap(10.0)
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if highlighted {
            row_desc = row_desc
                .outline(unbound_theme::Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        row_desc.min_width = Dim::px(0.0);
        row_desc.flex_shrink = 0.0;

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        let mut header_wrap_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                header_left_inset,
                0.0,
                right_inset,
                0.0,
            ))
            .gap(8.0);
        header_wrap_desc.min_width = Dim::px(0.0);
        header_wrap_desc.flex_shrink = 0.0;

        let mut content_slot_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(
                content_left_inset,
                0.0,
                right_inset,
                0.0,
            ))
            .gap(6.0);
        content_slot_desc.min_width = Dim::px(0.0);
        content_slot_desc.flex_shrink = 0.0;

        self.view.container(raw_key, row_desc, |row| {
            row.container(mix_key(raw_key, 0x5E77_0001), header_wrap_desc, |hdr| {
                let (inline_action, deferred_action) = if narrow {
                    (None, header_action)
                } else {
                    (header_action, None)
                };
                if has_icon {
                    hdr.row_start(
                        mix_key(raw_key, 0x5E77_0002),
                        geo::SETTINGS_ROW_ICON_GAP,
                        |r| {
                            r.add_with_layout(
                                mix_key(raw_key, 0x5E77_0003),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                            text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0004), 2.0, |left| {
                                emit_wrapped_row_labels(
                                    left,
                                    mix_key(raw_key, 0x5E77_0005),
                                    mix_key(raw_key, 0x5E77_0006),
                                    title,
                                    subtitle,
                                    title_weight,
                                );
                            });
                            if let Some(action) = inline_action {
                                r.row_center(mix_key(raw_key, 0x5E77_0007), 8.0, |right| {
                                    right.with_settings_trailing_slot(true, |slot| {
                                        action(slot, raw_key);
                                    });
                                });
                            }
                        },
                    );
                } else {
                    hdr.row_space_between_safe(mix_key(raw_key, 0x5E77_0002), 12.0, |r| {
                        text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0004), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(raw_key, 0x5E77_0005),
                                mix_key(raw_key, 0x5E77_0006),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        if let Some(action) = inline_action {
                            r.row_center(mix_key(raw_key, 0x5E77_0007), 8.0, |right| {
                                right.with_settings_trailing_slot(true, |slot| {
                                    action(slot, raw_key);
                                });
                            });
                        }
                    });
                }
                if let Some(action) = deferred_action {
                    hdr.row_start(mix_key(raw_key, 0x5E77_0008), 8.0, |right| {
                        right.with_settings_trailing_slot(true, |slot| {
                            action(slot, raw_key);
                        });
                    });
                }
            });
            row.container(mix_key(raw_key, 0x5E77_000A), content_slot_desc, |slot| {
                slot.with_settings_trailing_slot(false, |full_slot| {
                    content(full_slot, raw_key);
                });
            });
        })
    }

    pub fn full_width_row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_row_with_icon_slot_highlighted(
            key, icon_slot, title, subtitle, false, content,
        )
    }

    pub fn full_width_row_with_icon_slot_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut content = Some(content);
        self.build_full_width_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            highlighted,
            None,
            &mut |ui, k| {
                if let Some(c) = content.take() {
                    c(ui, k);
                }
            },
        )
    }

    pub fn full_width_row_with_icon_slot_and_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_row_with_icon_slot_and_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            false,
            header_action,
            content,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn full_width_row_with_icon_slot_and_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let mut header_action = Some(header_action);
        let mut action_adapter = |ui: &mut ViewBuilder<'_>, k: u64| {
            if let Some(a) = header_action.take() {
                a(ui, k);
            }
        };
        let mut content = Some(content);
        self.build_full_width_row_with_icon_slot_dyn(
            key.into_u64(),
            icon_slot,
            title.into(),
            subtitle.into(),
            highlighted,
            Some(&mut action_adapter),
            &mut |ui, k| {
                if let Some(c) = content.take() {
                    c(ui, k);
                }
            },
        )
    }
}

impl<'a, 'b> core::ops::Deref for SettingsCard<'a, 'b> {
    type Target = ViewBuilder<'a>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.view
    }
}

impl<'a, 'b> core::ops::DerefMut for SettingsCard<'a, 'b> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.view
    }
}

pub struct SettingsExpanderBody<'a, 'b> {
    card: SettingsCard<'a, 'b>,
}

impl<'a, 'b> SettingsExpanderBody<'a, 'b> {
    #[must_use]
    pub fn new(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            card: SettingsCard::new_in_expander(view, card_key),
        }
    }

    #[must_use]
    pub fn new_compact(view: &'b mut ViewBuilder<'a>, card_key: u64) -> Self {
        Self {
            card: SettingsCard::new_compact_in_expander(view, card_key),
        }
    }

    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card.settings_row(key, title, subtitle, control)
    }

    pub fn row_with_icon_slot(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card
            .row_with_icon_slot(key, icon_slot, title, subtitle, control)
    }

    pub fn property_row(
        &mut self,
        key: impl KeyDiscriminator,
        label: impl Into<String>,
        value: impl Into<String>,
    ) -> NodeId {
        let val = value.into();
        self.card.settings_row(key, label, "", move |right, rkey| {
            right.text_muted(
                mix_key(rkey, 0x9090_0001),
                val,
                unbound_theme::typography::font_size::BODY,
            );
        })
    }

    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.card.custom_row(key, build)
    }

    pub fn custom_row_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        highlighted: bool,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.card.custom_row_highlighted(key, highlighted, build)
    }
}

impl<'a, 'b> core::ops::Deref for SettingsExpanderBody<'a, 'b> {
    type Target = SettingsCard<'a, 'b>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.card
    }
}

impl<'a, 'b> core::ops::DerefMut for SettingsExpanderBody<'a, 'b> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.card
    }
}

pub struct SettingsCardGroup<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
}

impl<'a, 'b> SettingsCardGroup<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self { view }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.view
    }

    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }

    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.card_highlighted(key, icon_slot, title, subtitle, false, control)
    }

    pub fn card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut control = Some(control);
        self.view.settings_card(raw_key, |card| {
            card.build_settings_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                None,
                &mut |ui, k| {
                    if let Some(c) = control.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    pub fn toggle_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.toggle_card_highlighted(key, icon_slot, title, subtitle, false, control)
    }

    pub fn toggle_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut control = Some(control);
        self.view.settings_card(raw_key, |card| {
            card.build_settings_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                Some(unbound_theme::typography::geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT),
                &mut |ui, k| {
                    if let Some(c) = control.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    pub fn toggle_switch_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        checked: bool,
    ) -> NodeId {
        self.toggle_switch_card_highlighted(key, icon_slot, title, subtitle, checked, false)
    }

    pub fn toggle_switch_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        checked: bool,
        highlighted: bool,
    ) -> NodeId {
        self.toggle_card_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            move |ui, control_key| {
                let (on_label, off_label) = match ui.ctx.locale {
                    unbound_i18n::Locale::ZhCn | unbound_i18n::Locale::ZhTw => ("开", "关"),
                    unbound_i18n::Locale::JaJp => ("オン", "オフ"),
                    unbound_i18n::Locale::KoKr => ("켬", "끔"),
                    unbound_i18n::Locale::DeDe => ("Ein", "Aus"),
                    unbound_i18n::Locale::FrFr => ("Activé", "Désactivé"),
                    unbound_i18n::Locale::EnUs => ("On", "Off"),
                };
                let desc = SwitchDesc::new(Rect::ZERO, "")
                    .with_on(checked)
                    .with_state_labels(on_label, off_label);
                ui.switch(control_key, desc);
            },
        )
    }

    pub fn select_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        self.select_card_highlighted(key, icon_slot, title, subtitle, options, selected, false)
    }

    #[expect(clippy::too_many_arguments)]
    pub fn select_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
        highlighted: bool,
    ) -> NodeId {
        self.card_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            move |ui, control_key| {
                let mut desc = SelectDesc::new(Rect::ZERO, options);
                desc.initial_selection = Some(selected);
                ui.select(control_key, desc);
            },
        )
    }

    pub fn segmented_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        self.segmented_card_highlighted(key, icon_slot, title, subtitle, options, selected, false)
    }

    #[expect(clippy::too_many_arguments)]
    pub fn segmented_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
        highlighted: bool,
    ) -> NodeId {
        self.card_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            move |ui, control_key| {
                let label_refs: Vec<&str> = options.iter().map(String::as_str).collect();
                let desc = SegmentedDesc::new(Rect::ZERO, &label_refs).with_selected(selected);
                ui.segmented(control_key, desc);
            },
        )
    }

    pub fn drill_in_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        inline_control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let raw_key = key.into_u64();
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let effective_key = if !self.view.key_scope.is_root() && raw_key != 0 {
            self.view.key_scope.key(raw_key)
        } else {
            raw_key
        };
        let is_pressed = self.view.ctx.is_pressed(effective_key);
        let is_hovered = self.view.ctx.is_hovered(effective_key);

        let bg_token = if is_pressed {
            unbound_theme::Token::CARD_BG_PRESSED
        } else if is_hovered {
            unbound_theme::Token::CARD_BG_HOVER
        } else {
            unbound_theme::Token::CARD_BG
        };
        let border_token = if is_hovered || is_pressed {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };

        let left_pad = if icon_slot.has_icon() {
            geo::SETTINGS_ROW_ICON_INSET
        } else {
            geo::SETTINGS_ICONLESS_TEXT_INSET
        };
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .justify(Justify::Center)
            .padding(unbound_abi::Edges::ltrb(left_pad, 12.0, 9.0, 12.0))
            .gap(2.0)
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(bg_token.raw()))
            .border(u32::from(border_token.raw()), 1.0)
            .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE)
            .receive_ancestor_hover();
        card_desc.min_width = Dim::px(0.0);
        card_desc.min_height = Dim::px(geo::SETTINGS_CARD_MIN_HEIGHT);
        card_desc.flex_shrink = 0.0;

        let mut drill_actions = unbound_a11y::A11yActions::single(unbound_a11y::A11yAction::Click);
        drill_actions.insert(unbound_a11y::A11yAction::Focus);
        let mut intent = SemanticIntent::new(Role::Button, title_str.clone())
            .with_focusable(true)
            .with_actions(drill_actions);
        if !subtitle_str.is_empty() {
            intent = intent.with_description(subtitle_str.clone());
        }
        self.view.declare_semantics(raw_key, intent);

        let mut icon_layout = RawNodeDesc::container();
        icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
        icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
        icon_layout.flex_shrink = 0.0;

        let mut chevron_box = RawNodeDesc::container()
            .row()
            .justify(Justify::Center)
            .align(unbound_abi::Align::Center);
        chevron_box.width = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
        chevron_box.height = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
        chevron_box.flex_shrink = 0.0;

        let node = self.view.container(raw_key, card_desc, |card| {
            let has_icon = icon_slot.has_icon();
            card.row_start(
                mix_key(raw_key, 0x5E77_0001),
                if has_icon {
                    geo::SETTINGS_ROW_ICON_GAP
                } else {
                    12.0
                },
                |r| {
                    if has_icon {
                        r.add_with_layout(
                            mix_key(raw_key, 0x2),
                            icon_layout,
                            SettingsIconSlotWidget::new(icon_slot),
                        );
                    }
                    text_col_grow_clipped(r, mix_key(raw_key, 0x5E77_0003), 2.0, |left| {
                        emit_wrapped_row_labels(
                            left,
                            mix_key(raw_key, 0x5E77_0004),
                            mix_key(raw_key, 0x5E77_0005),
                            title_str,
                            subtitle_str,
                            unbound_theme::typography::weight::REGULAR,
                        );
                    });
                    r.row_center(
                        mix_key(raw_key, 0x5E77_0006),
                        geo::SETTINGS_TRAILING_CHEVRON_GAP,
                        |right| {
                            let ctrl_desc = RawNodeDesc::container()
                                .row()
                                .align(unbound_abi::Align::Center)
                                .stop_pointer_bubble();
                            right.container(mix_key(raw_key, 0x5E77_0009), ctrl_desc, |ctrl| {
                                ctrl.with_settings_trailing_slot(true, |slot| {
                                    inline_control(slot, raw_key);
                                });
                            });
                            right.container(mix_key(raw_key, 0x5E77_0007), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(raw_key, 0x5E77_0008),
                                    ShellIconDesc::new(FluentIcon::ChevronRight).size(14.0),
                                );
                            });
                        },
                    );
                },
            );
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsCard").with_role_name("SettingsCard"),
        );
        node
    }

    pub fn full_width_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_card_highlighted(key, icon_slot, title, subtitle, false, content)
    }

    pub fn full_width_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut content = Some(content);
        self.view.settings_card(raw_key, |card| {
            card.build_full_width_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                None,
                &mut |ui, k| {
                    if let Some(c) = content.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    pub fn full_width_card_with_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.full_width_card_with_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            false,
            header_action,
            content,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn full_width_card_with_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut header_action = Some(header_action);
        let mut action_adapter = |ui: &mut ViewBuilder<'_>, k: u64| {
            if let Some(a) = header_action.take() {
                a(ui, k);
            }
        };
        let mut content = Some(content);
        self.view.settings_card(raw_key, |card| {
            card.build_full_width_row_with_icon_slot_dyn(
                mix_key(raw_key, 0xca2d_0001),
                icon_slot,
                title.into(),
                subtitle.into(),
                highlighted,
                Some(&mut action_adapter),
                &mut |ui, k| {
                    if let Some(c) = content.take() {
                        c(ui, k);
                    }
                },
            );
        })
    }

    pub fn expander(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view.settings_expander_with_icon_slot(
            key.into_u64(),
            icon_slot,
            title,
            subtitle,
            expanded,
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_expander_with_header_control_and_icon_slot(
                key.into_u64(),
                icon_slot,
                title,
                subtitle,
                expanded,
                build_header_control,
                build_body,
            )
    }

    pub fn card_surface(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.view.settings_card(key, build)
    }

    pub fn reorderable(
        &mut self,
        list_key: impl KeyDiscriminator,
        controller: &ReorderableListController,
        item_count: usize,
        build: impl FnOnce(&mut ReorderableSettingsCardGroup<'_, '_>),
    ) -> NodeId {
        let raw_list_key = list_key.into_u64();
        let mut emitted_ids = Vec::with_capacity(item_count);
        let node = self.view.col_stretch(
            raw_list_key,
            unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
            |ui| {
                let mut reorder_group = ReorderableSettingsCardGroup {
                    view: ui,
                    list_key: raw_list_key,
                    controller,
                    item_count,
                    next_index: 0,
                    emitted_ids: &mut emitted_ids,
                };
                build(&mut reorder_group);

                let live_key = reorder_live_region_key(raw_list_key);
                let live_text = controller.last_announcement.clone().unwrap_or_default();
                let mut live_desc = RawNodeDesc::container()
                    .width(Dim::px(0.0))
                    .height(Dim::px(0.0));
                live_desc.flex_shrink = 0.0;
                ui.container_semantic(
                    live_key,
                    live_desc,
                    SemanticIntent::new(Role::Status, live_text).with_live(Live::Polite),
                    |_| {},
                );
            },
        );

        if let Some(session) = controller.drag.as_ref().filter(|s| s.active) {
            let list_rect = self
                .view
                .widget_rect(raw_list_key)
                .unwrap_or_else(|| self.view.viewport_rect());
            let item_rects: Vec<(u64, Rect)> = emitted_ids
                .iter()
                .filter_map(|&id| {
                    self.view
                        .widget_rect(reorder_item_wrapper_key(raw_list_key, id))
                        .map(|r| (id, r))
                })
                .collect();
            if let Some(line_rect) = controller.insertion_line_rect(list_rect, &item_rects) {
                let line_key = reorder_insertion_line_key(raw_list_key);
                let line_entry = OverlayEntry::tooltip(line_key, raw_list_key, line_rect);
                self.view.overlay_layer(line_key, line_entry, |ov| {
                    let mut desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0));
                    desc.flex_shrink = 0.0;
                    ov.add_with_layout(
                        mix_key(line_key, 0x1),
                        desc,
                        ReorderInsertionLineWidget::default(),
                    );
                });
            }
            if let Some(ghost_rect) = controller.ghost_bar_rect(list_rect.size.x) {
                let ghost_key = reorder_ghost_overlay_key(raw_list_key);
                let ghost_entry = OverlayEntry::tooltip(ghost_key, raw_list_key, ghost_rect);
                let ghost_title = session.ghost_title.clone();
                self.view.overlay_layer(ghost_key, ghost_entry, |ov| {
                    let mut desc = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0));
                    desc.flex_shrink = 0.0;
                    ov.add_with_layout(
                        mix_key(ghost_key, 0x1),
                        desc,
                        ReorderGhostBarWidget::new(ghost_title),
                    );
                });
            }
        }

        node
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderableItemMeta<'a> {
    pub id: u64,
    pub label: &'a str,
    pub expanded: bool,
}

impl<'a> ReorderableItemMeta<'a> {
    #[must_use]
    pub const fn new(id: u64, label: &'a str, expanded: bool) -> Self {
        Self {
            id,
            label,
            expanded,
        }
    }
}

pub struct ReorderableSettingsCardGroup<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    list_key: u64,
    controller: &'b ReorderableListController,
    item_count: usize,
    next_index: usize,
    emitted_ids: &'b mut Vec<u64>,
}

impl<'a, 'b> ReorderableSettingsCardGroup<'a, 'b> {
    fn prepare_item(
        &mut self,
        stable_item_id: u64,
        title: &str,
        icon_slot: SettingsIconSlot,
    ) -> (u64, u64, u64, ReorderHandleSlotWidget) {
        let position = self.next_index + 1;
        let total = self.item_count.max(position);
        self.next_index += 1;
        self.emitted_ids.push(stable_item_id);

        let scope_key = reorder_item_scope_key(self.list_key, stable_item_id);
        let wrapper_key = reorder_item_wrapper_key(self.list_key, stable_item_id);
        let handle_key = reorder_handle_key(self.list_key, stable_item_id);

        let active_highlight = self.view.ctx.is_hovered(wrapper_key)
            || self.view.ctx.is_hovered(handle_key)
            || self.view.ctx.focused == Some(handle_key)
            || self.view.ctx.focused == Some(wrapper_key);
        let grabbed = self.controller.is_item_grabbed(stable_item_id);
        let keyboard_grabbed = self.controller.keyboard_grabbed_item_id() == Some(stable_item_id);

        let handle_widget = ReorderHandleSlotWidget::new(
            self.list_key,
            stable_item_id,
            title,
            position,
            total,
            icon_slot,
            active_highlight,
            grabbed,
            keyboard_grabbed,
        );
        (scope_key, wrapper_key, handle_key, handle_widget)
    }

    fn wrap_item_scope(
        &mut self,
        scope_key: u64,
        wrapper_key: u64,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let scope = FocusScope::new(ScopeId::from_raw(scope_key))
            .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);
        let mut wrapper_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(0.0);
        wrapper_desc.min_width = Dim::px(0.0);
        wrapper_desc.flex_shrink = 0.0;
        let mut out_node = self.view.world.root();
        self.view.focus_scope(scope, |scoped| {
            out_node = scoped.container(wrapper_key, wrapper_desc, build);
        });
        out_node
    }

    pub fn card(
        &mut self,
        stable_item_id: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let card_key = mix_key(wrapper_key, 0xca2d_1001);
        let mut control = Some(control);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_card(card_key, |card| {
                card.build_settings_row_with_icon_or_handle_dyn(
                    mix_key(card_key, 0xca2d_0001),
                    icon_slot,
                    Some((handle_key, handle_widget)),
                    title_str,
                    subtitle_str,
                    false,
                    None,
                    &mut |v, k| {
                        if let Some(c) = control.take() {
                            c(v, k);
                        }
                    },
                );
            });
        })
    }

    pub fn toggle_card(
        &mut self,
        stable_item_id: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let card_key = mix_key(wrapper_key, 0xca2d_1002);
        let mut control = Some(control);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_card(card_key, |card| {
                card.build_settings_row_with_icon_or_handle_dyn(
                    mix_key(card_key, 0xca2d_0001),
                    icon_slot,
                    Some((handle_key, handle_widget)),
                    title_str,
                    subtitle_str,
                    false,
                    Some(unbound_theme::typography::geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT),
                    &mut |v, k| {
                        if let Some(c) = control.take() {
                            c(v, k);
                        }
                    },
                );
            });
        })
    }

    #[expect(clippy::too_many_arguments)]
    pub fn expander(
        &mut self,
        stable_item_id: u64,
        expander_key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let exp_key = expander_key.into_u64();
        let mut body_opt = Some(build_body);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_expander_with_density_and_handle_dyn(
                exp_key,
                icon_slot,
                Some((handle_key, handle_widget)),
                title_str,
                subtitle_str,
                expanded,
                SettingsCardDensity::Standard,
                None,
                &mut |card| {
                    if let Some(body) = body_opt.take() {
                        let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                        body(&mut expander_body);
                    }
                },
            );
        })
    }

    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        stable_item_id: u64,
        expander_key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let subtitle_str = subtitle.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot.clone());
        let exp_key = expander_key.into_u64();
        let mut header_opt = Some(build_header_control);
        let mut header_adapter = |v: &mut ViewBuilder<'_>| {
            if let Some(h) = header_opt.take() {
                h(v);
            }
        };
        let mut body_opt = Some(build_body);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            ui.settings_expander_with_density_and_handle_dyn(
                exp_key,
                icon_slot,
                Some((handle_key, handle_widget)),
                title_str,
                subtitle_str,
                expanded,
                SettingsCardDensity::Standard,
                Some(&mut header_adapter),
                &mut |card| {
                    if let Some(body) = body_opt.take() {
                        let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                        body(&mut expander_body);
                    }
                },
            );
        })
    }

    pub fn custom_item(
        &mut self,
        stable_item_id: u64,
        title: impl Into<String>,
        icon_slot: SettingsIconSlot,
        build_card: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let title_str = title.into();
        let (scope_key, wrapper_key, handle_key, handle_widget) =
            self.prepare_item(stable_item_id, &title_str, icon_slot);
        self.wrap_item_scope(scope_key, wrapper_key, |ui| {
            build_card(ui);
            let hlayout = RawNodeDesc::container()
                .absolute()
                .bounds(
                    REORDER_HANDLE_INSET_X,
                    24.0,
                    REORDER_HANDLE_SLOT_WIDTH,
                    REORDER_HANDLE_SLOT_HEIGHT,
                )
                .stop_pointer_bubble();
            ui.add_with_layout(handle_key, hlayout, handle_widget);
        })
    }
}

pub fn reduce_reorderable_list_event(
    list_key: u64,
    controller: &mut ReorderableListController,
    items: &[ReorderableItemMeta<'_>],
    event: &AppEvent,
    ctx: &mut AppContext,
) -> Option<ReorderOutcome> {
    let ordered_ids: Vec<u64> = items.iter().map(|i| i.id).collect();
    let item_rects: Vec<(u64, Rect)> = items
        .iter()
        .filter_map(|item| {
            ctx.widget_rect(reorder_item_wrapper_key(list_key, item.id))
                .map(|r| (item.id, r))
        })
        .collect();

    let now_ms = (ctx.time.max(0.0) * 1000.0).round() as u64;
    let mut outcome: Option<ReorderOutcome> = None;

    match event {
        AppEvent::PointerDown {
            pos,
            target: Some(target),
            button: PointerButton::Left,
            ..
        } => {
            for (idx, item) in items.iter().enumerate() {
                if *target == reorder_handle_key(list_key, item.id) {
                    controller.begin_pointer_press_at(
                        item.id,
                        idx,
                        *pos,
                        item.label,
                        item.expanded,
                        now_ms,
                    );
                    ctx.request_capture(*target);
                    outcome = Some(ReorderOutcome {
                        consumed: true,
                        focus_item_id: Some(item.id),
                        ..Default::default()
                    });
                    break;
                }
            }
        }
        AppEvent::PointerMove { pos, .. }
        | AppEvent::DragStart { pos, .. }
        | AppEvent::Drag { pos, .. } => {
            if controller.drag.is_some() {
                let res = controller.update_pointer_move_at(*pos, &item_rects, now_ms);
                if res.consumed || res.begin_drag_item.is_some() {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::PointerUp {
            button: PointerButton::Left,
            ..
        }
        | AppEvent::DragEnd {
            button: PointerButton::Left,
            ..
        } => {
            if controller.drag.is_some() {
                let res = controller.finish_pointer_release_at(&ordered_ids, now_ms);
                if res.consumed || res.finish_drag_item.is_some() {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::PointerDown {
            button: PointerButton::Right,
            ..
        }
        | AppEvent::PointerCancel { .. }
        | AppEvent::WindowFocused(false)
        | AppEvent::Key {
            key: AppKey::Escape,
            pressed: true,
            ..
        } => {
            if controller.drag.is_some() {
                let res = controller.cancel_pointer_drag();
                if res.consumed || res.cancel_drag {
                    outcome = Some(res);
                }
            }
        }
        AppEvent::Click { node, .. } => {
            for item in items {
                if *node == reorder_grab_toggle_key(list_key, item.id) {
                    outcome =
                        Some(controller.toggle_keyboard_grab(item.id, item.label, &ordered_ids));
                    break;
                }
                if *node == reorder_grab_cancel_key(list_key, item.id) {
                    outcome =
                        Some(controller.cancel_keyboard_grab(item.id, item.label, &ordered_ids));
                    break;
                }
                for dir in [
                    ReorderDirection::Up,
                    ReorderDirection::Down,
                    ReorderDirection::Top,
                    ReorderDirection::Bottom,
                ] {
                    if *node == reorder_command_intent_key(list_key, item.id, dir) {
                        outcome = Some(controller.move_in_direction(
                            item.id,
                            item.label,
                            &ordered_ids,
                            dir,
                        ));
                        break;
                    }
                }
                if outcome.is_some() {
                    break;
                }
            }
        }
        AppEvent::Command { id, target, .. } => {
            if let Some(dir) = ReorderDirection::from_command_id(id.as_str()) {
                for item in items {
                    let scope_key = reorder_item_scope_key(list_key, item.id);
                    let handle_key = reorder_handle_key(list_key, item.id);
                    let matched_target =
                        matches!(*target, Some(t) if t == scope_key || t == handle_key);
                    let matched_focus = ctx.is_focus_within(ScopeId::from_raw(scope_key))
                        || ctx.is_focused(handle_key);
                    if matched_target || matched_focus {
                        outcome = Some(controller.move_in_direction(
                            item.id,
                            item.label,
                            &ordered_ids,
                            dir,
                        ));
                        break;
                    }
                }
            }
        }
        _ => {}
    }

    if let Some(ref res) = outcome {
        if let Some(item_id) = res.begin_drag_item {
            let _ = ctx.begin_item_reorder(list_key, item_id);
        }
        if let Some(item_id) = res.finish_drag_item {
            let _ = ctx.finish_item_reorder(list_key, item_id);
        }
        if res.cancel_drag {
            let _ = ctx.cancel_item_reorder();
            ctx.cancel_drag();
        }
        if let Some(item_id) = res.focus_item_id {
            let handle_key = reorder_handle_key(list_key, item_id);
            let scope_key = reorder_item_scope_key(list_key, item_id);
            let target_focus = if ctx.is_focus_within(ScopeId::from_raw(scope_key)) {
                ctx.focused_raw().unwrap_or(handle_key)
            } else {
                handle_key
            };
            ctx.request_focus = Some((target_focus, FocusCause::Keyboard));
            if res.bring_into_view {
                ctx.request_bring_into_view(target_focus);
            }
        }
    }

    outcome
}

#[derive(Clone, Debug)]
pub struct SettingsCardBuilder {
    icon_slot: SettingsIconSlot,
    title: String,
    subtitle: String,
    highlighted: bool,
}

impl SettingsCardBuilder {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            icon_slot: SettingsIconSlot::ExplicitlyIconless,
            title: title.into(),
            subtitle: String::new(),
            highlighted: false,
        }
    }

    #[must_use]
    pub fn icon(mut self, icon: FluentIcon) -> Self {
        self.icon_slot = SettingsIconSlot::fluent(icon);
        self
    }

    #[must_use]
    pub fn icon_slot(mut self, icon_slot: SettingsIconSlot) -> Self {
        self.icon_slot = icon_slot;
        self
    }

    #[must_use]
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    #[must_use]
    pub const fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    pub fn toggle_switch(
        self,
        group: &mut SettingsCardGroup<'_, '_>,
        key: impl KeyDiscriminator,
        checked: bool,
    ) -> NodeId {
        group.toggle_switch_card_highlighted(
            key,
            self.icon_slot,
            self.title,
            self.subtitle,
            checked,
            self.highlighted,
        )
    }

    pub fn select(
        self,
        group: &mut SettingsCardGroup<'_, '_>,
        key: impl KeyDiscriminator,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        group.select_card_highlighted(
            key,
            self.icon_slot,
            self.title,
            self.subtitle,
            options,
            selected,
            self.highlighted,
        )
    }

    pub fn segmented(
        self,
        group: &mut SettingsCardGroup<'_, '_>,
        key: impl KeyDiscriminator,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        group.segmented_card_highlighted(
            key,
            self.icon_slot,
            self.title,
            self.subtitle,
            options,
            selected,
            self.highlighted,
        )
    }

    pub fn custom(
        self,
        group: &mut SettingsCardGroup<'_, '_>,
        key: impl KeyDiscriminator,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        group.card_highlighted(
            key,
            self.icon_slot,
            self.title,
            self.subtitle,
            self.highlighted,
            control,
        )
    }
}

pub struct SettingsSection<'a, 'b> {
    group: SettingsCardGroup<'a, 'b>,
}

impl<'a, 'b> SettingsSection<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self {
            group: SettingsCardGroup::new(view),
        }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.group.view
    }

    pub fn custom_row(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.group.custom_row(key, build)
    }

    pub fn reorderable(
        &mut self,
        list_key: impl KeyDiscriminator,
        controller: &ReorderableListController,
        item_count: usize,
        build: impl FnOnce(&mut ReorderableSettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.group
            .reorderable(list_key, controller, item_count, build)
    }

    pub fn card_group(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.group.view.settings_card_group(key.into_u64(), build)
    }

    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.card(key, icon_slot, title, subtitle, control)
    }

    pub fn toggle_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .toggle_card(key, icon_slot, title, subtitle, control)
    }

    pub fn toggle_switch_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        checked: bool,
    ) -> NodeId {
        self.group
            .toggle_switch_card(key, icon_slot, title, subtitle, checked)
    }

    pub fn select_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        self.group
            .select_card(key, icon_slot, title, subtitle, options, selected)
    }

    pub fn segmented_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        options: Vec<String>,
        selected: usize,
    ) -> NodeId {
        self.group
            .segmented_card(key, icon_slot, title, subtitle, options, selected)
    }

    pub fn card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .card_highlighted(key, icon_slot, title, subtitle, highlighted, control)
    }

    pub fn toggle_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .toggle_card_highlighted(key, icon_slot, title, subtitle, highlighted, control)
    }

    pub fn drill_in_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        inline_control: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .drill_in_card(key, icon_slot, title, subtitle, inline_control)
    }

    pub fn full_width_card(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group
            .full_width_card(key, icon_slot, title, subtitle, content)
    }

    pub fn full_width_card_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            content,
        )
    }

    pub fn full_width_card_with_action(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_with_action(
            key,
            icon_slot,
            title,
            subtitle,
            header_action,
            content,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn full_width_card_with_action_highlighted(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        highlighted: bool,
        header_action: impl FnOnce(&mut ViewBuilder<'_>, u64),
        content: impl FnOnce(&mut ViewBuilder<'_>, u64),
    ) -> NodeId {
        self.group.full_width_card_with_action_highlighted(
            key,
            icon_slot,
            title,
            subtitle,
            highlighted,
            header_action,
            content,
        )
    }

    pub fn expander(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.group
            .expander(key, icon_slot, title, subtitle, expanded, build_body)
    }

    #[expect(clippy::too_many_arguments)]
    pub fn expander_with_header_control(
        &mut self,
        key: impl KeyDiscriminator,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.group.expander_with_header_control(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            build_header_control,
            build_body,
        )
    }

    pub fn card_surface(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.group.card_surface(key, build)
    }
}

pub struct SettingsPage<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
}

impl<'a, 'b> SettingsPage<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>) -> Self {
        Self { view }
    }

    #[inline]
    pub(crate) fn view_mut(&mut self) -> &mut ViewBuilder<'a> {
        self.view
    }

    pub fn section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view.settings_section(key.into_u64(), title, build)
    }

    pub fn section_with_header(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_section_with_header(key.into_u64(), title, build_header_trailing, build)
    }

    pub fn section_untitled(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        self.view.settings_section(key.into_u64(), "", build)
    }

    pub fn composite_section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.view
            .settings_composite_section(key.into_u64(), title, build)
    }

    pub fn card_group(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.view.settings_card_group(key.into_u64(), build)
    }

    pub fn banner_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(16.0, 12.0, 16.0, 12.0))
            .gap(8.0)
            .radius(4.0)
            .fill_token(u32::from(unbound_theme::Token::CARD_BG.raw()))
            .border(u32::from(unbound_theme::Token::CARD_BORDER.raw()), 1.0);
        card_desc.min_width = Dim::px(0.0);
        card_desc.flex_shrink = 0.0;
        self.view.container(key.into_u64(), card_desc, build)
    }

    pub fn alert(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::AlertDesc,
    ) -> NodeId {
        self.view.alert(key.into_u64(), desc)
    }

    pub fn banner(
        &mut self,
        key: impl KeyDiscriminator,
        desc: unbound_widgets::BannerDesc,
    ) -> NodeId {
        self.view.banner(key.into_u64(), desc)
    }

    pub fn custom_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }
}

pub struct ContentSection<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    density: SectionDensity,
}

impl<'a, 'b> ContentSection<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>, density: SectionDensity) -> Self {
        Self { view, density }
    }

    #[must_use]
    pub const fn density(&self) -> SectionDensity {
        self.density
    }

    pub fn item(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }

    pub fn row(
        &mut self,
        key: impl KeyDiscriminator,
        gap: f32,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        let mut desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .gap(gap);
        desc.flex_shrink = 0.0;
        desc.min_width = Dim::px(0.0);
        self.view.container(key.into_u64(), desc, build)
    }

    pub fn text_primary(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        size: f32,
        weight: u16,
    ) -> NodeId {
        self.view.text_primary(key.into_u64(), text, size, weight)
    }

    pub fn text_muted(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        size: f32,
    ) -> NodeId {
        self.view.text_muted(key.into_u64(), text, size)
    }

    pub fn text_muted_wrap(
        &mut self,
        key: impl KeyDiscriminator,
        text: impl Into<String>,
        style: unbound_text::TextStyle,
    ) -> NodeId {
        self.view.text_muted_wrap(key.into_u64(), text, style)
    }

    pub fn card(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.view.settings_card(key.into_u64(), build)
    }
}

pub struct SectionStack<'a, 'b> {
    view: &'b mut ViewBuilder<'a>,
    density: SectionDensity,
}

impl<'a, 'b> SectionStack<'a, 'b> {
    #[must_use]
    pub(crate) fn new(view: &'b mut ViewBuilder<'a>, density: SectionDensity) -> Self {
        Self { view, density }
    }

    #[must_use]
    pub const fn density(&self) -> SectionDensity {
        self.density
    }

    pub fn section(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let title_str = title.into();
        let density = self.density;
        let node = self.view.col_stretch(raw_key, density.header_gap(), |sec| {
            if !title_str.is_empty() {
                let hdr_node = sec.text_primary(
                    mix_key(raw_key, 0x5ec7_0001),
                    title_str,
                    unbound_theme::typography::font_size::BODY_STRONG,
                    unbound_theme::typography::weight::SEMIBOLD,
                );
                sec.world.set_debug_meta_if_absent(
                    hdr_node,
                    crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                );
            }
            sec.col_stretch(mix_key(raw_key, 0x5ec7_0002), density.item_gap(), |body| {
                let mut content = ContentSection::new(body, density);
                build(&mut content);
            });
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("ContentSection").with_role_name("ContentSection"),
        );
        node
    }

    pub fn section_untitled(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        self.section(key, "", build)
    }

    pub fn section_with_header(
        &mut self,
        key: impl KeyDiscriminator,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build: impl FnOnce(&mut ContentSection<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let title_str = title.into();
        let density = self.density;
        let node = self.view.col_stretch(raw_key, density.header_gap(), |sec| {
            let mut hdr_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .gap(8.0)
                .align(unbound_abi::Align::Center);
            hdr_desc.flex_shrink = 0.0;
            hdr_desc.min_width = Dim::px(0.0);
            let hdr_node = sec.container(mix_key(raw_key, 0x5ec7_0010), hdr_desc, |hdr| {
                if !title_str.is_empty() {
                    hdr.text_primary(
                        mix_key(raw_key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                }
                build_header_trailing(hdr);
            });
            sec.world.set_debug_meta_if_absent(
                hdr_node,
                crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
            );
            sec.col_stretch(mix_key(raw_key, 0x5ec7_0002), density.item_gap(), |body| {
                let mut content = ContentSection::new(body, density);
                build(&mut content);
            });
        });
        self.view.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("ContentSection").with_role_name("ContentSection"),
        );
        node
    }

    pub fn custom_block(
        &mut self,
        key: impl KeyDiscriminator,
        build: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view.col_stretch(key.into_u64(), 0.0, build)
    }
}

impl<'a> ViewBuilder<'a> {
    pub fn readable_column(&mut self, key: u64, gap: f32, build: impl FnOnce(&mut Self)) -> NodeId {
        self.readable_column_with_max_width(
            key,
            unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH,
            gap,
            build,
        )
    }

    pub fn readable_column_with_max_width(
        &mut self,
        key: u64,
        max_width: f32,
        gap: f32,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let clamped_max = if max_width.is_finite() {
            max_width.max(0.0)
        } else {
            unbound_theme::typography::geometry::READABLE_FORM_MAX_WIDTH
        };
        let mut desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .gap(gap);
        desc.max_width = Dim::px(clamped_max);
        desc.flex_shrink = 0.0;
        self.container(key, desc, build)
    }

    pub fn settings_page(
        &mut self,
        key: u64,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.readable_column(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    pub fn settings_page_with_width(
        &mut self,
        key: u64,
        max_width: f32,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        self.readable_column_with_max_width(
            key,
            max_width,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    pub fn settings_page_with_title(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        self.readable_column(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
            |col| {
                if !title_str.is_empty() {
                    col.text_primary(
                        mix_key(key, 0x9a9e_0001),
                        title_str,
                        unbound_theme::typography::font_size::PAGE_TITLE,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                }
                let mut page = SettingsPage::new(col);
                build(&mut page);
            },
        )
    }

    pub fn section_stack(
        &mut self,
        key: impl KeyDiscriminator,
        density: SectionDensity,
        build: impl FnOnce(&mut SectionStack<'_, '_>),
    ) -> NodeId {
        let raw_key = key.into_u64();
        self.col_stretch(raw_key, density.section_gap(), |col| {
            let mut stack = SectionStack::new(col, density);
            build(&mut stack);
        })
    }

    pub fn settings_card_group(
        &mut self,
        key: u64,
        build: impl FnOnce(&mut SettingsCardGroup<'_, '_>),
    ) -> NodeId {
        self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
            |ui| {
                let mut group = SettingsCardGroup::new(ui);
                build(&mut group);
            },
        )
    }

    pub(crate) fn settings_section(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                if !title_str.is_empty() {
                    let hdr_node = sec.text_primary(
                        mix_key(key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                    sec.world.set_debug_meta_if_absent(
                        hdr_node,
                        crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                    );
                }
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
                    |stack| {
                        let mut section = SettingsSection::new(stack);
                        build(&mut section);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
    }

    pub(crate) fn settings_section_with_header(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build_header_trailing: impl FnOnce(&mut Self),
        build: impl FnOnce(&mut SettingsSection<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                let mut hdr_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .gap(8.0)
                    .align(unbound_abi::Align::Center);
                hdr_desc.flex_shrink = 0.0;
                hdr_desc.min_width = Dim::px(0.0);
                let hdr_node = sec.container(mix_key(key, 0x5ec7_0010), hdr_desc, |hdr| {
                    if !title_str.is_empty() {
                        hdr.text_primary(
                            mix_key(key, 0x5ec7_0001),
                            title_str,
                            unbound_theme::typography::font_size::BODY_STRONG,
                            unbound_theme::typography::weight::SEMIBOLD,
                        );
                    }
                    build_header_trailing(hdr);
                });
                sec.world.set_debug_meta_if_absent(
                    hdr_node,
                    crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                );
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_CARD_STACK_GAP,
                    |stack| {
                        let mut section = SettingsSection::new(stack);
                        build(&mut section);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
    }

    pub(crate) fn settings_composite_section(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build: impl FnOnce(&mut SettingsPage<'_, '_>),
    ) -> NodeId {
        let title_str = title.into();
        let node = self.col_stretch(
            key,
            unbound_theme::typography::geometry::SETTINGS_SECTION_HEADER_GAP,
            |sec| {
                if !title_str.is_empty() {
                    let hdr_node = sec.text_primary(
                        mix_key(key, 0x5ec7_0001),
                        title_str,
                        unbound_theme::typography::font_size::BODY_STRONG,
                        unbound_theme::typography::weight::SEMIBOLD,
                    );
                    sec.world.set_debug_meta_if_absent(
                        hdr_node,
                        crate::NodeDebugMeta::new("SectionHeader").with_role_name("SectionHeader"),
                    );
                }
                sec.col_stretch(
                    mix_key(key, 0x5ec7_0002),
                    unbound_theme::typography::geometry::SETTINGS_SECTION_GAP,
                    |body| {
                        let mut sub_page = SettingsPage::new(body);
                        build(&mut sub_page);
                    },
                );
            },
        );
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsSection").with_role_name("SettingsSection"),
        );
        node
    }

    pub fn settings_sidebar_pane(
        &mut self,
        key: u64,
        title: impl Into<String>,
        build_header_extra: impl FnOnce(&mut Self),
        build_nav_items: impl FnOnce(&mut Self),
    ) -> NodeId {
        let title_str = title.into();
        let pad_x = unbound_theme::typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        let mut pane_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(unbound_abi::Edges::ltrb(pad_x, 16.0, pad_x, 16.0))
            .gap(10.0);
        pane_desc.min_width = Dim::px(0.0);
        pane_desc.min_height = Dim::px(0.0);
        pane_desc.flex_shrink = 0.0;
        self.container(key, pane_desc, |sb| {
            if !title_str.is_empty() {
                sb.text_primary(
                    mix_key(key, 0x51de_0001),
                    title_str,
                    unbound_theme::typography::font_size::TITLE_LARGE,
                    unbound_theme::typography::weight::SEMIBOLD,
                );
            }
            build_header_extra(sb);
            let mut list_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .gap(2.0);
            list_desc.flex_grow = 1.0;
            list_desc.min_width = Dim::px(0.0);
            list_desc.min_height = Dim::px(0.0);
            sb.container(mix_key(key, 0x51de_0002), list_desc, build_nav_items);
        })
    }

    #[expect(clippy::too_many_arguments)]
    pub fn settings_page_scaffold(
        &mut self,
        key: u64,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        build_sidebar: impl FnOnce(&mut Self),
        build_content: impl FnOnce(&mut Self),
    ) -> NodeId {
        self.navigation_scaffold(
            key,
            unbound_theme::typography::geometry::SETTINGS_NAV_COLLAPSE_BREAKPOINT,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            build_sidebar,
            build_content,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn settings_page_scaffold_with_header(
        &mut self,
        key: u64,
        sidebar_width: f32,
        drawer_open: bool,
        toggle_key: u64,
        scrim_key: u64,
        max_content_width: f32,
        build_sidebar: impl FnOnce(&mut Self),
        build_header: impl FnOnce(&mut Self),
        build_content: impl FnOnce(&mut Self),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let breakpoint = geo::SETTINGS_NAV_COLLAPSE_BREAKPOINT;
        let page_pad_x = if self.viewport_rect().size.x < breakpoint {
            geo::SETTINGS_PAGE_PADDING_NARROW
        } else {
            geo::SETTINGS_PAGE_PADDING_WIDE
        };

        self.navigation_scaffold(
            key,
            breakpoint,
            sidebar_width,
            drawer_open,
            toggle_key,
            scrim_key,
            build_sidebar,
            |pane| {
                let mut header_wrap = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .align(unbound_abi::Align::Center)
                    .padding(Edges::ltrb(page_pad_x, 24.0, page_pad_x, 12.0));
                header_wrap.flex_shrink = 0.0;
                header_wrap.min_width = Dim::px(0.0);
                pane.container(mix_key(key, 0x4ead_57a7), header_wrap, |center| {
                    center.readable_column_with_max_width(
                        mix_key(key, 0x4ead_c010),
                        max_content_width,
                        geo::SETTINGS_SECTION_GAP,
                        build_header,
                    );
                });

                let mut body_wrap = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .gap(0.0);
                body_wrap.flex_grow = 1.0;
                body_wrap.flex_basis = Dim::px(0.0);
                body_wrap.min_width = Dim::px(0.0);
                body_wrap.min_height = Dim::px(0.0);
                pane.container(mix_key(key, 0xc017_57a7), body_wrap, build_content);
            },
        )
    }

    pub fn settings_expander(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            None::<fn(&mut Self)>,
            build_body,
        )
    }

    pub fn settings_expander_with_icon_slot(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            None::<fn(&mut Self)>,
            |card| {
                if let Some(body) = body_opt.take() {
                    let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                    body(&mut expander_body);
                }
            },
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn settings_expander_with_header_control(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            Some(build_header_control),
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    pub fn settings_expander_with_header_control_and_icon_slot(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Standard,
            Some(build_header_control),
            |card| {
                if let Some(body) = body_opt.take() {
                    let mut expander_body = SettingsExpanderBody::new(card.view, card.card_key);
                    body(&mut expander_body);
                }
            },
        )
    }

    pub fn settings_expander_compact(
        &mut self,
        key: u64,
        icon: Option<FluentIcon>,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        let icon_slot = icon.map_or(
            SettingsIconSlot::ExplicitlyIconless,
            SettingsIconSlot::fluent,
        );
        self.settings_expander_with_density(
            key,
            icon_slot,
            title,
            subtitle,
            expanded,
            SettingsCardDensity::Compact,
            None::<fn(&mut Self)>,
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    #[inline]
    fn settings_expander_with_density<H>(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<H>,
        build_body: impl FnOnce(&mut SettingsCard<'_, '_>),
    ) -> NodeId
    where
        H: FnOnce(&mut Self),
    {
        let has_header = header_control.is_some();
        let mut header_opt = header_control;
        let mut header_adapter = |ui: &mut Self| {
            if let Some(ctrl) = header_opt.take() {
                ctrl(ui);
            }
        };
        let header_dyn: Option<&mut dyn FnMut(&mut Self)> = if has_header {
            Some(&mut header_adapter)
        } else {
            None
        };
        let mut body_opt = Some(build_body);
        self.settings_expander_with_density_dyn(
            key,
            icon_slot,
            title.into(),
            subtitle.into(),
            expanded,
            density,
            header_dyn,
            &mut |card| {
                if let Some(body) = body_opt.take() {
                    body(card);
                }
            },
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn settings_expander_with_density_dyn(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        title: String,
        subtitle: String,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<&mut dyn FnMut(&mut Self)>,
        build_body: &mut dyn FnMut(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        self.settings_expander_with_density_and_handle_dyn(
            key,
            icon_slot,
            None,
            title,
            subtitle,
            expanded,
            density,
            header_control,
            build_body,
        )
    }

    #[expect(clippy::too_many_arguments)]
    fn settings_expander_with_density_and_handle_dyn(
        &mut self,
        key: u64,
        icon_slot: SettingsIconSlot,
        handle_slot: Option<(u64, ReorderHandleSlotWidget)>,
        title: String,
        subtitle: String,
        expanded: bool,
        density: SettingsCardDensity,
        header_control: Option<&mut dyn FnMut(&mut Self)>,
        build_body: &mut dyn FnMut(&mut SettingsCard<'_, '_>),
    ) -> NodeId {
        use unbound_theme::typography::geometry as geo;

        let card_key = mix_key(key, 0xe49a_ca2d);
        let card_radius = unbound_theme::CornerRole::Card.base_radius();

        let available_width = self
            .widget_rect(card_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.viewport_rect().size.x);
        let narrow = available_width < SETTINGS_CARD_COMPACT_THRESHOLD;

        let effective_key = if !self.key_scope.is_root() && key != 0 {
            self.key_scope.key(key)
        } else {
            key
        };
        let is_pressed = self.ctx.is_pressed(effective_key);
        let is_hovered = self.ctx.is_hovered(effective_key);

        let body_inner_key = mix_key(key, 0xe49a_b0d7);
        let body_clip_key = mix_key(key, 0xe49a_c119);
        let measured_now = self
            .widget_rect(body_inner_key)
            .map(|r| r.size.y)
            .filter(|&h| h > 1.0);
        let (anim_progress, measured_height, is_transitioning, suppress_enclosing_flip) = {
            let mut store = self.widget_state.borrow_mut();
            let anim =
                store.use_state_or_init(effective_key, || SettingsExpanderAnimState::new(expanded));
            if let Some(h) = measured_now {
                anim.measured_body_height = h;
            }
            if anim.target_expanded != expanded {
                anim.target_expanded = expanded;
                if self
                    .ctx
                    .motion_policy
                    .should_snap_for(unbound_anim::MotionCategory::Movement, false)
                {
                    let snap = if expanded { 1.0 } else { 0.0 };
                    anim.linear_progress = snap;
                    anim.progress = snap;
                    anim.just_settled = false;
                }
            }
            let was_just_settled = core::mem::take(&mut anim.just_settled);
            let is_transitioning = anim.is_transitioning();
            (
                anim.progress,
                anim.measured_body_height,
                is_transitioning,
                is_transitioning || was_just_settled,
            )
        };
        self.active_settings_expanders
            .borrow_mut()
            .push(effective_key);
        if is_transitioning {
            self.request_animation_demand(crate::AnimationDemand::Continuous);
        }
        if suppress_enclosing_flip {
            self.pending.push(crate::PendingWidget {
                key: effective_key,
                node: unbound_world::no_node(),
                spec: crate::WidgetSpec::LayoutTransitionSuppress(
                    unbound_widgets::layout_transition::ReorderSuppressionSignal::new(true, 0),
                ),
                z_base: self.z_base,
                depth_z: crate::container_depth_z_offset(self.z_base, 0),
            });
        }

        let show_body = expanded || anim_progress > 0.001;
        let card_border_token = if !show_body && (is_hovered || is_pressed) {
            unbound_theme::Token::CARD_BORDER_HOVER
        } else {
            unbound_theme::Token::CARD_BORDER
        };
        let mut card_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(unbound_abi::Edges::all(0.0))
            .gap(0.0)
            .border(u32::from(card_border_token.raw()), 1.0)
            .flags(NodeFlags::CLIP);
        card_desc.min_width = Dim::px(0.0);
        card_desc.radius = [card_radius; 4];
        card_desc.flex_shrink = 0.0;
        let chevron = if anim_progress >= 0.5 {
            FluentIcon::ChevronUp
        } else {
            FluentIcon::ChevronDown
        };

        let mut expander_actions = crate::A11yActions::single(crate::A11yAction::Click);
        expander_actions.insert(crate::A11yAction::Focus);
        expander_actions.insert(if expanded {
            crate::A11yAction::Collapse
        } else {
            crate::A11yAction::Expand
        });
        let mut header_intent = SemanticIntent::new(Role::Button, title.clone())
            .with_expanded(expanded)
            .with_focusable(true)
            .with_actions(expander_actions);
        if !subtitle.is_empty() {
            header_intent = header_intent.with_description(subtitle.clone());
        }

        let node = self.container(card_key, card_desc, |ui| {
            let has_icon = handle_slot.is_some() || icon_slot.has_icon();
            let (left_inset, pad_y, pad_right, min_height, icon_gap, chevron_gap) = match density {
                SettingsCardDensity::Standard => (
                    if has_icon {
                        geo::SETTINGS_ROW_ICON_INSET
                    } else if narrow {
                        16.0
                    } else {
                        geo::SETTINGS_ICONLESS_TEXT_INSET
                    },
                    12.0,
                    9.0,
                    geo::SETTINGS_EXPANDER_HEADER_HEIGHT,
                    geo::SETTINGS_ROW_ICON_GAP,
                    geo::SETTINGS_TRAILING_CHEVRON_GAP,
                ),
                SettingsCardDensity::Compact => (14.0, 9.0, 14.0, 40.0, 10.0, 8.0),
            };
            let title_weight = unbound_theme::typography::weight::REGULAR;
            let has_header_ctrl = header_control.is_some();
            let mut header_desc = RawNodeDesc::container()
                .column()
                .width(Dim::percent(100.0))
                .justify(unbound_abi::Justify::Center)
                .padding(unbound_abi::Edges::ltrb(
                    left_inset, pad_y, pad_right, pad_y,
                ))
                .gap(if narrow && has_header_ctrl { 8.0 } else { 2.0 })
                .flags(NodeFlags::INTERACTIVE | NodeFlags::FOCUSABLE)
                .receive_ancestor_hover();
            header_desc.min_width = Dim::px(0.0);
            header_desc.min_height = Dim::px(min_height);
            header_desc.flex_shrink = 0.0;
            let inner_radius = (card_radius - 1.0).max(0.0);
            header_desc.radius = if show_body {
                [inner_radius, inner_radius, 0.0, 0.0]
            } else {
                [inner_radius; 4]
            };
            let header_bg_token = if is_pressed {
                unbound_theme::Token::CARD_BG_PRESSED
            } else if is_hovered {
                unbound_theme::Token::CARD_BG_HOVER
            } else {
                unbound_theme::Token::CARD_BG
            };
            header_desc = header_desc.fill_token(u32::from(header_bg_token.raw()));

            let mut icon_layout = RawNodeDesc::container();
            icon_layout.width = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_WIDTH);
            icon_layout.height = Dim::px(geo::SETTINGS_ROW_ICON_SLOT_HEIGHT);
            icon_layout.flex_shrink = 0.0;

            let mut chevron_box = RawNodeDesc::container()
                .row()
                .justify(Justify::Center)
                .align(unbound_abi::Align::Center);
            if density == SettingsCardDensity::Standard {
                chevron_box.width = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
                chevron_box.height = Dim::px(geo::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE);
            } else {
                chevron_box.width = Dim::px(16.0);
                chevron_box.height = Dim::px(16.0);
            }
            chevron_box.flex_shrink = 0.0;

            ui.container_semantic(key, header_desc, header_intent, |header| {
                let (inline_ctrl, deferred_ctrl) = if narrow {
                    (None, header_control)
                } else {
                    (header_control, None)
                };
                if has_icon {
                    header.row_start(mix_key(key, 0x5E77_0001), icon_gap, |r| {
                        if let Some((hkey, hwidget)) = handle_slot {
                            let hlayout = icon_layout.stop_pointer_bubble();
                            r.add_with_layout(hkey, hlayout, hwidget);
                        } else {
                            r.add_with_layout(
                                mix_key(key, 0x5E77_0002),
                                icon_layout,
                                SettingsIconSlotWidget::new(icon_slot),
                            );
                        }
                        text_col_grow_clipped(r, mix_key(key, 0x5E77_0003), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x5E77_0004),
                                mix_key(key, 0x5E77_0005),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x5E77_0006), chevron_gap, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x5E77_0009), ctrl_desc, |slot| {
                                    slot.with_settings_trailing_slot(true, ctrl);
                                });
                            }
                            right.container(mix_key(key, 0x5E77_0007), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(key, 0x5E77_0070),
                                    ShellIconDesc::new(chevron).size(14.0),
                                );
                            });
                        });
                    });
                } else {
                    header.row_space_between_safe(mix_key(key, 0x5E77_0001), 12.0, |r| {
                        text_col_grow_clipped(r, mix_key(key, 0x5E77_0002), 2.0, |left| {
                            emit_wrapped_row_labels(
                                left,
                                mix_key(key, 0x5E77_0003),
                                mix_key(key, 0x5E77_0004),
                                title,
                                subtitle,
                                title_weight,
                            );
                        });
                        r.row_center(mix_key(key, 0x5E77_0005), chevron_gap, |right| {
                            if let Some(ctrl) = inline_ctrl {
                                let ctrl_desc = RawNodeDesc::container()
                                    .row()
                                    .align(unbound_abi::Align::Center)
                                    .stop_pointer_bubble();
                                right.container(mix_key(key, 0x5E77_0009), ctrl_desc, |slot| {
                                    slot.with_settings_trailing_slot(true, ctrl);
                                });
                            }
                            right.container(mix_key(key, 0x5E77_0006), chevron_box, |chev| {
                                chev.shell_icon(
                                    mix_key(key, 0x5E77_0060),
                                    ShellIconDesc::new(chevron).size(14.0),
                                );
                            });
                        });
                    });
                }
                if let Some(ctrl) = deferred_ctrl {
                    let ctrl_desc = RawNodeDesc::container()
                        .row()
                        .align(unbound_abi::Align::Center)
                        .gap(8.0)
                        .stop_pointer_bubble();
                    header.container(mix_key(key, 0x5E77_0008), ctrl_desc, |slot| {
                        slot.with_settings_trailing_slot(true, ctrl);
                    });
                }
            });

            if show_body {
                let header_divider_key = mix_key(key, 0xe49a_d170);
                let header_divider_desc = if is_hovered && !is_pressed {
                    DividerDesc::settings_card_rule()
                        .with_rule_token(unbound_theme::Token::CARD_BORDER_HOVER_BOTTOM)
                } else {
                    DividerDesc::settings_card_rule()
                };
                ui.divider(header_divider_key, header_divider_desc);

                let mut clip_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(unbound_abi::Edges::all(0.0))
                    .gap(0.0)
                    .fill_token(u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw()))
                    .flags(NodeFlags::CLIP);
                clip_desc.radius = [0.0, 0.0, inner_radius, inner_radius];
                clip_desc.flex_shrink = 0.0;
                if anim_progress < 0.999 {
                    let clip_h = if measured_height > 1.0 {
                        (measured_height * anim_progress).max(1.0)
                    } else {
                        0.0
                    };
                    clip_desc.height = Dim::px(clip_h);
                }
                let mut inner_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .padding(unbound_abi::Edges::all(0.0))
                    .gap(0.0);
                inner_desc.flex_shrink = 0.0;
                ui.container(body_clip_key, clip_desc, |clip_ui| {
                    clip_ui.container(body_inner_key, inner_desc, |body_ui| {
                        let mut card = match density {
                            SettingsCardDensity::Standard => {
                                SettingsCard::new_in_expander(body_ui, card_key)
                            }
                            SettingsCardDensity::Compact => {
                                SettingsCard::new_compact_in_expander(body_ui, card_key)
                            }
                        };
                        build_body(&mut card);
                    });
                });
            }
        });
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsExpander").with_role_name("SettingsExpander"),
        );
        node
    }

    pub fn overflow_menu_trigger(&mut self, trigger_key: u64, tooltip_or_label: &str) -> NodeId {
        let btn = ButtonDesc::label("")
            .variant(ButtonVariant::Subtle)
            .size(ButtonSize::Sm)
            .shell_icon(FluentIcon::MoreHorizontal);

        let mut layout = RawNodeDesc::container();
        layout.width = Dim::px(OVERFLOW_TRIGGER_SIZE);
        layout.height = Dim::px(OVERFLOW_TRIGGER_SIZE);
        layout.flex_shrink = 0.0;

        if !tooltip_or_label.is_empty() {
            self.declare_semantics(
                trigger_key,
                SemanticIntent::new(Role::Button, tooltip_or_label),
            );
        }

        self.add_with_layout(trigger_key, layout, btn)
    }

    pub fn overflow_menu_popup(
        &mut self,
        trigger_key: u64,
        anchor_rect: Rect,
        viewport: Vec2,
        items: &[MenuItem],
    ) -> Option<NodeId> {
        if items.is_empty() {
            return None;
        }

        let dialect = KeyDisplayDialect::host_default();
        let shortcut_col_w = measure_shortcut_column_width(
            items
                .iter()
                .filter(|item| !item.separator && !item.disabled)
                .filter_map(|item| item.effective_shortcut_spec()),
            dialect,
            KbdSize::Xs,
            KbdVariant::Plain,
            None,
        );
        let aligned_col_w = (shortcut_col_w > 0.0).then_some(shortcut_col_w);

        let mut est_width = OVERFLOW_POPUP_MIN_WIDTH;
        for item in items {
            if item.separator {
                continue;
            }
            let label_w: f32 = item
                .label
                .chars()
                .map(|c| if c.is_ascii() { 8.0 } else { 14.5 })
                .sum();
            let shortcut_w: f32 = if !item.disabled && item.effective_shortcut_spec().is_some() {
                16.0 + shortcut_col_w
            } else if !item.disabled && !item.shortcut.is_empty() {
                16.0 + item
                    .shortcut
                    .chars()
                    .map(|c| if c.is_ascii() { 7.5 } else { 13.0 })
                    .sum::<f32>()
            } else {
                0.0
            };
            let row_w = label_w + shortcut_w + 36.0;
            if row_w > est_width {
                est_width = row_w;
            }
        }
        let popup_width = est_width.clamp(OVERFLOW_POPUP_MIN_WIDTH, OVERFLOW_POPUP_MAX_WIDTH);

        let items_height: f32 = items
            .iter()
            .map(|item| {
                if item.separator {
                    OVERFLOW_SEPARATOR_HEIGHT
                } else {
                    MENU_ITEM_HEIGHT
                }
            })
            .sum();
        let popup_height = items_height + OVERFLOW_POPUP_PAD_Y * 2.0 + 2.0;

        let vp = if viewport.x > 0.0 && viewport.y > 0.0 {
            viewport
        } else {
            self.ctx.viewport
        };
        let full_viewport = Rect::new(0.0, 0.0, vp.x.max(0.0), vp.y.max(0.0));
        let min_height = (MENU_ITEM_HEIGHT * 3.0 + OVERFLOW_POPUP_PAD_Y * 2.0).min(popup_height);
        let placed: PlacedPopup = place_adaptive_popup(
            anchor_rect,
            Vec2::new(popup_width, popup_height),
            Vec2::new(popup_width, min_height),
            full_viewport,
            Placement::BottomEnd,
            OVERFLOW_POPUP_VIEWPORT_MARGIN,
        );
        let rect = placed.rect;

        let popup_key = overflow_menu_popup_key(trigger_key);
        let effective_popup_key = self.scoped_key(popup_key);
        if self.overlays.is_dismissed(effective_popup_key) {
            self.declared_overlays.insert(effective_popup_key);
            return None;
        }
        let effective_trigger_key = self.scoped_key(trigger_key);
        let mut entry = OverlayEntry::menu(effective_popup_key, effective_trigger_key, rect);
        entry.lifecycle_anchor = None;

        let scroll_desc = RawNodeDesc::container()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(
                0.0,
                OVERFLOW_POPUP_PAD_Y,
                0.0,
                OVERFLOW_POPUP_PAD_Y,
            ))
            .gap(0.0);

        let slide_edge =
            crate::overlay_motion::slide_edge_from_placement(Some(placed.chosen_placement));
        let popup_node = self.overlay_layer(popup_key, entry, |overlay| {
            let overlay_node = overlay.parent;
            let overlay_z = overlay.z_base;
            overlay.popup_slide_scope(popup_key, rect, slide_edge, |scope_ui| {
                let popup_chrome = SurfaceChrome::overlay(Rect::ZERO, overlay_z)
                    .with_node(effective_popup_key)
                    .with_radius(MENU_RADIUS)
                    .with_elevation(OverlayElevationTier::Menu);
                scope_ui.pending.push(crate::PendingWidget {
                    key: effective_popup_key,
                    node: overlay_node,
                    spec: crate::WidgetSpec::SurfaceChrome(popup_chrome),
                    z_base: overlay_z,
                    depth_z: crate::container_depth_z_offset(overlay_z, 0),
                });

                let clip_desc = RawNodeDesc::container()
                    .column()
                    .width(Dim::percent(100.0))
                    .height(Dim::percent(100.0))
                    .flags(NodeFlags::CLIP)
                    .radius(MENU_RADIUS);
                scope_ui.container(mix_key(popup_key, 0x434C_4950), clip_desc, |popup_root| {
                    popup_root.scroll_view(
                        mix_key(popup_key, 0x5343_524C),
                        ScrollViewConfig::vertical()
                            .layout(scroll_desc)
                            .adaptive(true)
                            .persistence(unbound_widgets::ScrollPersistence::Ephemeral),
                        |popup| {
                            for (idx, item) in items.iter().enumerate() {
                                if item.separator {
                                    let sep_row_key =
                                        mix_key(popup_key, 0x5e9a_0000u64 ^ (idx as u64));
                                    let mut sep_row = RawNodeDesc::container()
                                        .column()
                                        .justify(Justify::Center)
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(OVERFLOW_SEPARATOR_HEIGHT))
                                        .padding(Edges::ltrb(8.0, 4.0, 8.0, 4.0));
                                    sep_row.flex_shrink = 0.0;
                                    popup.container(sep_row_key, sep_row, |row| {
                                        row.divider(
                                            mix_key(sep_row_key, 0xd171de),
                                            DividerDesc::rule(),
                                        );
                                    });
                                    continue;
                                }

                                let item_key = overflow_menu_item_key(trigger_key, idx);

                                if item.disabled {
                                    popup.declare_semantics(
                                        item_key,
                                        SemanticIntent::new(Role::MenuItem, item.label.clone())
                                            .with_disabled(true),
                                    );
                                    let mut row_desc = RawNodeDesc::container()
                                        .column()
                                        .justify(Justify::Center)
                                        .width(Dim::percent(100.0))
                                        .height(Dim::px(MENU_ITEM_HEIGHT))
                                        .padding(Edges::ltrb(
                                            12.0 + OVERFLOW_ITEM_INSET_X,
                                            0.0,
                                            12.0 + OVERFLOW_ITEM_INSET_X,
                                            0.0,
                                        ));
                                    row_desc.flex_shrink = 0.0;
                                    popup.container(item_key, row_desc, |row| {
                                        row.text_muted(
                                            mix_key(item_key, 0x1),
                                            item.label.clone(),
                                            unbound_theme::typography::font_size::BODY,
                                        );
                                    });
                                    continue;
                                }

                                let is_selected = item.selected || item.checked == Some(true);
                                let tokens = if is_selected {
                                    ButtonTokens {
                                        fill: unbound_theme::Token::HOVER,
                                        fill_hover: unbound_theme::Token::HOVER,
                                        fill_pressed: unbound_theme::Token::PRESSED,
                                        fill_disabled: unbound_theme::Token::NONE,
                                        border: unbound_theme::Token::NONE,
                                        label: unbound_theme::Token::TEXT_PRIMARY,
                                        label_disabled: unbound_theme::Token::ON_DISABLED,
                                        focus_ring: unbound_theme::Token::NONE,
                                    }
                                } else {
                                    ButtonTokens {
                                        fill: unbound_theme::Token::NONE,
                                        fill_hover: unbound_theme::Token::HOVER,
                                        fill_pressed: unbound_theme::Token::PRESSED,
                                        fill_disabled: unbound_theme::Token::NONE,
                                        border: unbound_theme::Token::NONE,
                                        label: unbound_theme::Token::TEXT_PRIMARY,
                                        label_disabled: unbound_theme::Token::ON_DISABLED,
                                        focus_ring: unbound_theme::Token::NONE,
                                    }
                                };

                                let shortcut_spec = item.effective_shortcut_spec();
                                let content_left = OVERFLOW_ITEM_INSET_X + 12.0;
                                let content_right =
                                    (popup_width - OVERFLOW_ITEM_INSET_X - 12.0).max(content_left);
                                let full_label_w: f32 = item
                                    .label
                                    .chars()
                                    .map(|c| if c.is_ascii() { 8.0 } else { 14.5 })
                                    .sum();
                                let arb = arbitrate_row_shortcut_aligned(
                                    content_left,
                                    content_right,
                                    0.0,
                                    MENU_ITEM_HEIGHT,
                                    full_label_w,
                                    shortcut_spec.as_ref(),
                                    dialect,
                                    KbdSize::Xs,
                                    KbdVariant::Plain,
                                    0,
                                    aligned_col_w,
                                    None,
                                );
                                let display_label =
                                    ellipsize_overflow_menu_label(&item.label, arb.label_max_width);

                                let mut btn = ButtonDesc::label(display_label)
                                    .variant(ButtonVariant::Subtle)
                                    .left_align()
                                    .selected(is_selected)
                                    .with_font_size(unbound_theme::typography::font_size::BODY)
                                    .with_label_inset(12.0)
                                    .with_tokens(tokens);
                                btn.radius = 4.0;
                                btn.shadow = 0.0;

                                popup.declare_semantics(
                                    item_key,
                                    SemanticIntent::new(Role::MenuItem, item.label.clone())
                                        .with_selected(is_selected),
                                );

                                let mut row_desc = RawNodeDesc::container().column();
                                row_desc.width = Dim::percent(100.0);
                                row_desc.height = Dim::px(MENU_ITEM_HEIGHT);
                                row_desc.padding = Edges::ltrb(
                                    OVERFLOW_ITEM_INSET_X,
                                    OVERFLOW_ITEM_INSET_Y,
                                    OVERFLOW_ITEM_INSET_X,
                                    OVERFLOW_ITEM_INSET_Y,
                                );
                                row_desc.flex_shrink = 0.0;
                                let item_box_key = mix_key(popup_key, (idx as u64) + 1);
                                popup.container(item_box_key, row_desc, |row| {
                                    let mut item_layout = RawNodeDesc::container();
                                    item_layout.width = Dim::percent(100.0);
                                    item_layout.height =
                                        Dim::px(MENU_ITEM_HEIGHT - 2.0 * OVERFLOW_ITEM_INSET_Y);
                                    let shortcut_hint_z = btn.z.saturating_add(2);
                                    row.add_with_layout(item_key, item_layout, btn);
                                    if let Some(mut hint_desc) = arb.shortcut_hint {
                                        hint_desc.z = shortcut_hint_z;
                                        let slot_w = (content_right - hint_desc.rect.origin.x)
                                            .max(hint_desc.rect.size.x);
                                        let hint_node_layout =
                                            RawNodeDesc::container().absolute().bounds(
                                                hint_desc.rect.origin.x,
                                                hint_desc.rect.origin.y,
                                                slot_w,
                                                hint_desc.rect.size.y,
                                            );
                                        row.add_with_layout(
                                            mix_key(item_key, 0x5c07),
                                            hint_node_layout,
                                            OverflowShortcutHintWidget(hint_desc),
                                        );
                                    }
                                });
                            }
                        },
                    );
                });
            });
        });

        Some(popup_node)
    }
}

fn ellipsize_overflow_menu_label(text: &str, max_w: f32) -> String {
    if max_w <= 0.0 || text.is_empty() {
        return String::new();
    }
    let char_w = |c: char| if c.is_ascii() { 8.0 } else { 14.5 };
    let total_w: f32 = text.chars().map(char_w).sum();
    if total_w <= max_w {
        return text.to_owned();
    }
    let ellipsis_w = 10.0;
    if max_w <= ellipsis_w {
        return "…".to_owned();
    }
    let mut acc = 0.0;
    let mut out = String::new();
    for ch in text.chars() {
        let w = char_w(ch);
        if acc + w + ellipsis_w > max_w {
            break;
        }
        out.push(ch);
        acc += w;
    }
    out.push('…');
    out
}

#[derive(Clone, Debug)]
struct OverflowShortcutHintWidget(ShortcutHintDesc);

impl UiWidget for OverflowShortcutHintWidget {
    type State = ();

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::Decorative;

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        self.0.compute_layout(Some(text_ctx)).bounds.size
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut desc = self.0.clone();
        desc.rect = rect;
        desc.available_width = Some(rect.width().max(0.0));
        emit_shortcut_hint(node, &desc, control, Some(text_ctx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_widgets::SelectDesc;

    #[test]
    fn settings_expander_compact_applies_compact_padding_bg_and_regular_row_weight() {
        const EXPANDER_KEY: u64 = 0x9010_0001;
        const ROW_KEY: u64 = 0x9010_0002;
        const CUSTOM_KEY: u64 = 0x9010_0003;

        struct CompactExpanderApp;
        impl Application for CompactExpanderApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_compact(
                    EXPANDER_KEY,
                    Some(FluentIcon::Settings),
                    "紧凑分组",
                    "",
                    true,
                    |card| {
                        card.settings_row(ROW_KEY, "紧凑开关项", "", |r, _| {
                            r.text_muted(0x9010_0010, "开", 12.0);
                        });
                        card.custom_row(CUSTOM_KEY, |r| {
                            r.text_primary(0x9010_0011, "自定义行", 13.0, 400);
                        });
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(CompactExpanderApp, Vec2::new(380.0, 400.0));
        let _ = rt.frame(0.0);

        let header_id = rt
            .world
            .find_key(EXPANDER_KEY)
            .expect("紧凑分组头部节点应已挂载");
        let header = rt.world.get(header_id).expect("紧凑分组头部数据应存在");
        assert_eq!(header.desc.min_height, Dim::px(40.0));
        assert_eq!(header.desc.padding.left, 14.0);
        assert_eq!(header.desc.padding.right, 14.0);

        let body_clip_id = rt
            .world
            .find_key(mix_key(EXPANDER_KEY, 0xe49a_c119))
            .expect("展开体裁剪容器应已挂载");
        let body_clip = rt
            .world
            .get(body_clip_id)
            .expect("展开体裁剪容器数据应存在");
        assert_eq!(
            body_clip.desc.fill,
            u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw())
        );

        let row_id = rt.world.find_key(ROW_KEY).expect("紧凑设置行容器应已挂载");
        let row = rt.world.get(row_id).expect("紧凑设置行数据应存在");
        assert_eq!(row.desc.padding.left, 16.0);
        assert_eq!(row.desc.padding.right, 16.0);
        assert_eq!(row.desc.padding.top, 10.0);

        let custom_id = rt
            .world
            .find_key(CUSTOM_KEY)
            .expect("紧凑自定义行容器应已挂载");
        let custom = rt.world.get(custom_id).expect("紧凑自定义行数据应存在");
        assert_eq!(custom.desc.padding.left, 16.0);
        assert_eq!(custom.desc.padding.right, 16.0);
        assert_eq!(custom.desc.padding.top, 10.0);
        assert_eq!(custom.desc.gap_row, 6.0);
    }

    #[test]
    fn select_action_with_layout_respects_custom_min_width() {
        const SELECT_KEY: u64 = 0x9010_0020;

        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Pick(usize);

        struct SelectLayoutApp;
        impl Application for SelectLayoutApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                let mut layout = RawNodeDesc::container();
                layout.min_width = Dim::px(136.0);
                let mut desc = SelectDesc::new(Rect::ZERO, vec!["横向".into(), "纵向".into()]);
                desc.initial_selection = Some(0);
                ui.select_action_with_layout(SELECT_KEY, layout, desc, Pick);
            }
        }

        let mut rt = AppRuntime::new(SelectLayoutApp, Vec2::new(380.0, 200.0));
        let _ = rt.frame(0.0);

        let node_id = rt
            .world
            .find_key(SELECT_KEY)
            .expect("带自定义布局的下拉选择节点应已挂载");
        let node = rt.world.get(node_id).expect("下拉选择节点数据应存在");
        assert_eq!(node.desc.min_width, Dim::px(136.0));
    }

    #[test]
    fn settings_expander_header_select_click_does_not_toggle_expander() {
        const EXPANDER_KEY: u64 = 0x9010_0030;
        const SELECT_KEY: u64 = 0x9010_0031;

        struct ExpanderHeaderSelectApp;
        impl Application for ExpanderHeaderSelectApp {
            type State = bool;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                false
            }
            fn reduce(
                &mut self,
                state: &mut Self::State,
                event: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                if let AppEvent::Click { node, .. } = event
                    && node == EXPANDER_KEY
                {
                    *state = !*state;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, expanded: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Appearance",
                    "Accent mode",
                    *expanded,
                    |ctrl| {
                        let mut desc =
                            SelectDesc::new(Rect::ZERO, vec!["Auto".into(), "Manual".into()]);
                        desc.initial_selection = Some(0);
                        ctrl.select(SELECT_KEY, desc);
                    },
                    |_| {},
                );
            }
        }

        let mut rt = AppRuntime::new(ExpanderHeaderSelectApp, Vec2::new(640.0, 320.0));
        let _ = rt.frame(0.0);

        let select_rect = rt
            .widget_rect(SELECT_KEY)
            .expect("header Select should have layout rect");
        let center = select_rect.center();
        let _ = rt.pointer_down(center, crate::PointerButton::Left);
        let _ = rt.pointer_up(center, crate::PointerButton::Left);

        assert!(
            !*rt.state(),
            "clicking Select inside settings_expander_with_header_control must not bubble and toggle the expander"
        );
        assert!(
            rt.context().select_is_open(SELECT_KEY),
            "clicking Select trigger should still open its popup"
        );
    }

    #[test]
    fn settings_expander_header_bubbles_hover_from_child_and_blocks_when_popup_covers() {
        const EXPANDER_KEY: u64 = 0x9010_0040;
        const SELECT_KEY: u64 = 0x9010_0041;
        const MODAL_OVERLAY_KEY: u64 = 0x9010_0042;

        struct AncestorHoverExpanderApp;
        impl Application for AncestorHoverExpanderApp {
            type State = bool;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                false
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, show_modal: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander_with_header_control(
                    EXPANDER_KEY,
                    None,
                    "Appearance",
                    "Accent mode",
                    false,
                    |ctrl| {
                        let mut desc =
                            SelectDesc::new(Rect::ZERO, vec!["Auto".into(), "Manual".into()]);
                        desc.initial_selection = Some(0);
                        ctrl.select(SELECT_KEY, desc);
                    },
                    |_| {},
                );
                if *show_modal {
                    let modal_desc = RawNodeDesc::container()
                        .absolute()
                        .inset(unbound_abi::Edges::all(0.0))
                        .width(Dim::percent(100.0))
                        .height(Dim::percent(100.0))
                        .z_index(unbound_abi::LayerDepth::tier(
                            unbound_abi::LayerTier::ModalStack,
                            0,
                        ))
                        .fill_token(u32::from(unbound_theme::Token::SCRIM.raw()))
                        .flags(NodeFlags::PORTAL_ROOT | NodeFlags::INTERACTIVE);
                    ui.container(MODAL_OVERLAY_KEY, modal_desc, |_| {});
                }
            }
        }

        let mut rt = AppRuntime::new(AncestorHoverExpanderApp, Vec2::new(640.0, 320.0));
        let _ = rt.frame(0.0);

        let select_rect = rt
            .widget_rect(SELECT_KEY)
            .expect("header Select should have layout rect");
        let center = select_rect.center();

        let _ = rt.pointer_move(center);
        let _ = rt.frame(0.016);
        assert_eq!(rt.context().hovered, Some(SELECT_KEY));
        assert!(
            rt.context().is_hovered(EXPANDER_KEY),
            "expander header must remain hovered when pointer is over its inline child control"
        );

        *rt.state_mut() = true;
        rt.invalidate();
        let _ = rt.frame(0.032);
        let _ = rt.pointer_move(center);
        let _ = rt.frame(0.048);
        assert_eq!(rt.context().hovered, Some(MODAL_OVERLAY_KEY));
        assert!(
            !rt.context().is_hovered(EXPANDER_KEY),
            "modal overlay must block ancestor hover propagation to underlying expander header"
        );
    }

    #[test]
    fn semantic_settings_containers_enforce_phase1_geometry_icon_slots_and_expander_body() {
        const PAGE_KEY: u64 = 0x9020_0001;
        const SEC1_KEY: u64 = 0x9020_0010;
        const SEC2_KEY: u64 = 0x9020_0020;
        const CARD_ICONLESS_KEY: u64 = 0x9020_0011;
        const CARD_TOGGLE_KEY: u64 = 0x9020_0012;
        const CARD_DRILL_KEY: u64 = 0x9020_0013;
        const EXPANDER_KEY: u64 = 0x9020_0021;
        const EXP_ROW_1: u64 = 0x9020_0022;
        const EXP_ROW_2: u64 = 0x9020_0023;
        const EXP_CUSTOM: u64 = 0x9020_0024;

        struct SemanticSettingsApp;
        impl Application for SemanticSettingsApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC1_KEY, "Display & Security", |sec| {
                        sec.card(
                            CARD_ICONLESS_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Rename this PC",
                            "Explicitly iconless banner card",
                            |r, _| {
                                r.text_muted(0x9020_0101, "Rename", 14.0);
                            },
                        );
                        sec.toggle_card(
                            CARD_TOGGLE_KEY,
                            SettingsIconSlot::status_ok(unbound_widgets::WidgetIcon::fluent(
                                FluentIcon::Shield,
                            )),
                            "Protection status",
                            "No action needed",
                            |r, _| {
                                r.text_muted(0x9020_0102, "On", 14.0);
                            },
                        );
                        sec.drill_in_card(
                            CARD_DRILL_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "Advanced display",
                            "Refresh rate and color profile",
                            |_, _| {},
                        );
                    });

                    page.section(SEC2_KEY, "Color & Personalization", |sec| {
                        sec.expander(
                            EXPANDER_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "Accent color",
                            "Choose manual or automatic accent",
                            true,
                            |body| {
                                body.row(EXP_ROW_1, "Show accent on title bars", "", |r, _| {
                                    r.text_muted(0x9020_0201, "Off", 14.0);
                                });
                                body.property_row(EXP_ROW_2, "Current hex", "#0067C0");
                                body.custom_row(EXP_CUSTOM, |r| {
                                    r.text_primary(0x9020_0202, "Custom swatch strip", 14.0, 400);
                                });
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(SemanticSettingsApp, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        let page_node = rt.world.get(rt.world.find_key(PAGE_KEY).unwrap()).unwrap();
        assert_eq!(page_node.desc.max_width, Dim::px(1000.0));
        assert_eq!(page_node.desc.gap_row, 32.0);

        let sec1_node = rt.world.get(rt.world.find_key(SEC1_KEY).unwrap()).unwrap();
        assert_eq!(sec1_node.desc.gap_row, 8.0);
        let stack1_node = rt
            .world
            .get(rt.world.find_key(mix_key(SEC1_KEY, 0x5ec7_0002)).unwrap())
            .unwrap();
        assert_eq!(stack1_node.desc.gap_row, 3.0);

        let iconless_row = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(CARD_ICONLESS_KEY, 0xca2d_0001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(iconless_row.desc.padding.left, 17.0);
        assert_eq!(iconless_row.desc.padding.right, 17.0);
        assert_eq!(iconless_row.desc.min_height, Dim::px(69.0));

        let toggle_row = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(CARD_TOGGLE_KEY, 0xca2d_0001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(toggle_row.desc.padding.left, 17.0);
        assert_eq!(toggle_row.desc.min_height, Dim::px(70.0));

        let drill_node = rt
            .world
            .get(rt.world.find_key(CARD_DRILL_KEY).unwrap())
            .unwrap();
        assert_eq!(drill_node.desc.min_height, Dim::px(69.0));
        assert_ne!(
            drill_node.desc.flags & NodeFlags::RECEIVE_ANCESTOR_HOVER.bits(),
            0
        );

        let exp_outer = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(EXPANDER_KEY, 0xe49a_ca2d))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(exp_outer.desc.fill, 0);
        assert_eq!(exp_outer.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_eq!(exp_outer.desc.border_width, 1.0);
        assert_eq!(exp_outer.desc.gap_row, 0.0);
        assert_ne!(exp_outer.desc.flags & NodeFlags::CLIP.bits(), 0);

        let exp_header = rt
            .world
            .get(rt.world.find_key(EXPANDER_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_header.desc.min_height, Dim::px(68.0));
        assert_eq!(exp_header.desc.border_width, 0.0);
        assert_eq!(exp_header.desc.radius, [3.0, 3.0, 0.0, 0.0]);

        let exp_body_clip = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(EXPANDER_KEY, 0xe49a_c119))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(exp_body_clip.desc.border_width, 0.0);
        assert_eq!(exp_body_clip.desc.radius, [0.0, 0.0, 3.0, 3.0]);

        assert!(
            rt.world
                .find_key(mix_key(EXPANDER_KEY, 0xe49a_d170))
                .is_some(),
            "expander must insert a single 1px header-body divider"
        );

        let exp_row1 = rt.world.get(rt.world.find_key(EXP_ROW_1).unwrap()).unwrap();
        assert_eq!(exp_row1.desc.padding.left, 59.0);
        assert_eq!(exp_row1.desc.padding.right, 45.0);
        assert_eq!(exp_row1.desc.min_height, Dim::px(50.0));

        let exp_row2 = rt.world.get(rt.world.find_key(EXP_ROW_2).unwrap()).unwrap();
        assert_eq!(exp_row2.desc.padding.left, 59.0);
        assert_eq!(exp_row2.desc.padding.right, 45.0);
        assert!(
            rt.world.find_key(mix_key(EXP_ROW_2, 0xd171de)).is_some(),
            "expander body must auto-insert full-bleed 1px divider between child rows"
        );

        let exp_custom = rt
            .world
            .get(rt.world.find_key(EXP_CUSTOM).unwrap())
            .unwrap();
        assert_eq!(exp_custom.desc.padding.left, 59.0);
        assert_eq!(exp_custom.desc.padding.right, 45.0);
        assert!(
            rt.world.find_key(mix_key(EXP_CUSTOM, 0xd171de)).is_some(),
            "expander custom_row must also auto-insert 1px divider"
        );
    }

    #[test]
    fn settings_card_control_low_salts_do_not_collide_with_internal_nodes() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        enum TestAction {
            Source,
            Probe,
            Target,
        }

        struct TestApp {
            actions: Vec<TestAction>,
        }

        impl Application for TestApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                event: AppEvent,
                ctx: &mut AppContext,
            ) -> EventOutcome {
                if matches!(event, AppEvent::Click { .. }) {
                    if let Some(act) = event.action::<TestAction>(ctx) {
                        self.actions.push(act);
                    }
                }
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
                view.settings_section(100, "Paths", |sec| {
                    sec.card_group(101, |grp| {
                        grp.card(
                            210,
                            SettingsIconSlot::fluent(FluentIcon::Folder),
                            "Source",
                            "Pick source",
                            |ui, k| {
                                ui.row_center(mix_key(k, 1), 8.0, |row| {
                                    row.button_action(
                                        mix_key(k, 2),
                                        ButtonDesc::label("Pick Source"),
                                        TestAction::Source,
                                    );
                                    row.button_action(
                                        mix_key(k, 3),
                                        ButtonDesc::label("Probe"),
                                        TestAction::Probe,
                                    );
                                });
                            },
                        );
                        grp.card(
                            220,
                            SettingsIconSlot::fluent(FluentIcon::Drive),
                            "Target",
                            "Pick target",
                            |ui, k| {
                                ui.button_action(
                                    mix_key(k, 1),
                                    ButtonDesc::label("Pick Target"),
                                    TestAction::Target,
                                );
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(
            TestApp {
                actions: Vec::new(),
            },
            Vec2::new(1000.0, 700.0),
        );
        rt.frame(0.0);

        let src_key = mix_key(mix_key(210, 0xca2d_0001), 2);
        let probe_key = mix_key(mix_key(210, 0xca2d_0001), 3);
        let dst_key = mix_key(mix_key(220, 0xca2d_0001), 1);

        let src_rect = rt.widget_rect(src_key).expect("source button rect");
        let probe_rect = rt.widget_rect(probe_key).expect("probe button rect");
        let dst_rect = rt.widget_rect(dst_key).expect("target button rect");

        for pt in [src_rect.center(), probe_rect.center(), dst_rect.center()] {
            use crate::PointerButton;
            rt.pointer_move(pt);
            rt.pointer_down(pt, PointerButton::Left);
            rt.pointer_up(pt, PointerButton::Left);
        }

        assert_eq!(
            rt.app().actions,
            vec![TestAction::Source, TestAction::Probe, TestAction::Target]
        );
    }

    #[test]
    fn settings_card_divider_sidebar_padding_and_compact_expander_single_frame() {
        const SIDEBAR_KEY: u64 = 500;
        const MULTI_CARD_KEY: u64 = 510;
        const ROW_A_KEY: u64 = 511;
        const ROW_B_KEY: u64 = 512;
        const COMPACT_EXP_KEY: u64 = 520;
        const COMPACT_ROW_1: u64 = 521;
        const COMPACT_ROW_2: u64 = 522;

        struct TestApp;
        impl Application for TestApp {
            type State = ();
            fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _state: &mut Self::State,
                _event: AppEvent,
                _ctx: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.row_start(1, 0.0, |root| {
                    root.settings_sidebar_pane(SIDEBAR_KEY, "Settings", |_| {}, |_| {});
                    root.settings_page(2, |page| {
                        page.section(3, "General", |sec| {
                            sec.card_surface(MULTI_CARD_KEY, |card| {
                                card.row(ROW_A_KEY, "Row A", "", |_, _| {});
                                card.row(ROW_B_KEY, "Row B", "", |_, _| {});
                            });
                        });
                        page.view.settings_expander_compact(
                            COMPACT_EXP_KEY,
                            None,
                            "Compact Expander",
                            "Subtitle",
                            true,
                            |card| {
                                card.row(COMPACT_ROW_1, "Sub 1", "", |_, _| {});
                                card.row(COMPACT_ROW_2, "Sub 2", "", |_, _| {});
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(TestApp, Vec2::new(1000.0, 700.0));
        rt.frame(0.0);

        let sb = rt
            .world
            .get(rt.world.find_key(SIDEBAR_KEY).unwrap())
            .unwrap();
        let expected_pad = unbound_theme::typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        assert_eq!(sb.desc.padding.left, expected_pad);
        assert_eq!(sb.desc.padding.right, expected_pad);

        for (label, div_key) in [
            ("multi-row card", mix_key(ROW_B_KEY, 0xd171de)),
            (
                "compact expander header seam",
                mix_key(COMPACT_EXP_KEY, 0xe49a_d170),
            ),
            (
                "compact expander child seam",
                mix_key(COMPACT_ROW_2, 0xd171de),
            ),
        ] {
            assert!(
                rt.world.find_key(div_key).is_some(),
                "{label} divider node missing"
            );
        }
        let settings_lines: Vec<_> = rt
            .host_primitives()
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && p.fill_token_or_uv
                        == u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
            })
            .collect();
        assert_eq!(
            settings_lines.len(),
            3,
            "expected 3 SETTINGS_CARD_DIVIDER Line primitives (multi-row + header seam + child seam)"
        );
        for line in settings_lines {
            assert_ne!(
                ((line.prim_type_and_flags >> 16) as u16)
                    & unbound_gpu::data::PrimFlags::NO_AA.bits(),
                0,
                "SETTINGS_CARD_DIVIDER line must carry PrimFlags::NO_AA"
            );
        }

        let generic = DividerDesc::rule();
        assert_eq!(generic.rule_token, None);
        assert!(!generic.no_aa);

        let outer = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(COMPACT_EXP_KEY, 0xe49a_ca2d))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(outer.desc.fill, 0);
        assert_eq!(outer.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_eq!(outer.desc.border_width, 1.0);
        assert_eq!(outer.desc.gap_row, 0.0);
        assert_ne!(outer.desc.flags & NodeFlags::CLIP.bits(), 0);
        let header = rt
            .world
            .get(rt.world.find_key(COMPACT_EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(header.desc.border_width, 0.0);
        let body_clip = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(COMPACT_EXP_KEY, 0xe49a_c119))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(body_clip.desc.border_width, 0.0);
    }

    #[test]
    fn settings_expander_hover_zero_size_delta_border_only_outer_and_hover_border() {
        const EXP_KEY: u64 = 0x9020_0001;
        const SUB_ROW_1_KEY: u64 = 0x9020_0002;
        const SUB_ROW_2_KEY: u64 = 0x9020_0003;

        struct HoverExpanderApp {
            expanded: bool,
        }
        impl Application for HoverExpanderApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_expander(
                    EXP_KEY,
                    Some(FluentIcon::Settings),
                    "Display",
                    "Brightness and night light",
                    self.expanded,
                    |card| {
                        card.row(SUB_ROW_1_KEY, "Night light", "", |_, _| {});
                        card.row(SUB_ROW_2_KEY, "HDR", "", |_, _| {});
                    },
                );
            }
        }

        let mut rt = AppRuntime::new(HoverExpanderApp { expanded: true }, Vec2::new(640.0, 360.0));
        let _ = rt.frame(0.0);

        let outer_key = mix_key(EXP_KEY, 0xe49a_ca2d);
        let body_clip_key = mix_key(EXP_KEY, 0xe49a_c119);
        let header_divider_key = mix_key(EXP_KEY, 0xe49a_d170);

        let idle_outer_rect = rt.widget_rect(outer_key).expect("outer rect");
        let idle_header_rect = rt.widget_rect(EXP_KEY).expect("header rect");
        let idle_body_rect = rt.widget_rect(body_clip_key).expect("body rect");
        let idle_header_div_rect = rt
            .widget_rect(header_divider_key)
            .expect("header divider rect");

        let outer_idle = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(outer_idle.desc.fill, 0);
        assert_eq!(
            outer_idle.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        assert_eq!(outer_idle.desc.border_width, 1.0);
        assert_eq!(outer_idle.desc.radius, [4.0, 4.0, 4.0, 4.0]);
        assert_ne!(outer_idle.desc.flags & NodeFlags::CLIP.bits(), 0);

        let idle_outer_stroke = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - idle_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - idle_outer_rect.size.y).abs() < 0.5
            })
            .expect("outer expander frame must emit border-only PrimType::Stroke");
        assert_eq!(idle_outer_stroke.fill_token_or_uv, 0);
        assert_eq!(
            idle_outer_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );

        assert!((idle_header_rect.origin.x - (idle_outer_rect.origin.x + 1.0)).abs() < 0.5);
        assert!((idle_header_rect.origin.y - (idle_outer_rect.origin.y + 1.0)).abs() < 0.5);
        assert!((idle_header_rect.size.x - (idle_outer_rect.size.x - 2.0)).abs() < 0.5);
        assert!((idle_body_rect.origin.x - (idle_outer_rect.origin.x + 1.0)).abs() < 0.5);
        assert!((idle_body_rect.size.x - (idle_outer_rect.size.x - 2.0)).abs() < 0.5);

        let _ = rt.pointer_move(idle_header_rect.center());
        let _ = rt.frame(0.016);

        let hover_outer_rect = rt.widget_rect(outer_key).expect("hovered outer rect");
        let hover_header_rect = rt.widget_rect(EXP_KEY).expect("hovered header rect");
        assert_eq!(idle_outer_rect.size, hover_outer_rect.size);
        assert_eq!(idle_header_rect.size, hover_header_rect.size);

        let outer_hover = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(outer_hover.desc.fill, 0);
        assert_eq!(
            outer_hover.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        let header_hover = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_hover.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
        );
        let body_hover = rt
            .world
            .get(rt.world.find_key(body_clip_key).unwrap())
            .unwrap();
        assert_eq!(
            body_hover.desc.fill,
            u32::from(unbound_theme::Token::EXPANDER_CONTENT_BG.raw())
        );

        let hover_outer_stroke = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - hover_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - hover_outer_rect.size.y).abs() < 0.5
            })
            .expect("hovered outer expander frame must emit border-only PrimType::Stroke");
        assert_eq!(hover_outer_stroke.fill_token_or_uv, 0);
        assert_eq!(
            hover_outer_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );

        let header_div_hover_line = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && (p.local_pos[1] - idle_header_div_rect.origin.y).abs() < 1.5
            })
            .expect("expanded hover must emit header bottom divider line");
        assert_eq!(
            header_div_hover_line.fill_token_or_uv,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER_BOTTOM.raw())
        );
        assert_ne!(
            ((header_div_hover_line.prim_type_and_flags >> 16) as u16)
                & unbound_gpu::data::PrimFlags::NO_AA.bits(),
            0
        );
        let body_child_div_lines = rt
            .host_primitives()
            .iter()
            .filter(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && p.fill_token_or_uv
                        == u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
            })
            .count();
        assert_eq!(
            body_child_div_lines, 1,
            "expanded body inner row divider must remain resting SETTINGS_CARD_DIVIDER"
        );

        let _ = rt.pointer_down(idle_header_rect.center(), crate::PointerButton::Left);
        let _ = rt.frame(0.032);
        let pressed_outer_rect = rt.widget_rect(outer_key).expect("pressed outer rect");
        let pressed_header_rect = rt.widget_rect(EXP_KEY).expect("pressed header rect");
        assert_eq!(idle_outer_rect.size, pressed_outer_rect.size);
        assert_eq!(idle_header_rect.size, pressed_header_rect.size);
        let outer_pressed = rt.world.get(rt.world.find_key(outer_key).unwrap()).unwrap();
        assert_eq!(
            outer_pressed.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER.raw())
        );
        let header_pressed = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_pressed.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
        );
        assert!(
            rt.host_primitives().iter().any(|p| {
                p.fill_token_or_uv == u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
                    && (p.size[0] - pressed_header_rect.size.x).abs() < 0.5
                    && (p.size[1] - pressed_header_rect.size.y).abs() < 0.5
            }),
            "expanded pressed header must emit CARD_BG_PRESSED fill primitive"
        );

        let _ = rt.pointer_up(idle_header_rect.center(), crate::PointerButton::Left);
        let _ = rt.pointer_move(Vec2::new(620.0, 340.0));
        let _ = rt.frame(0.048);
        let header_left = rt.world.get(rt.world.find_key(EXP_KEY).unwrap()).unwrap();
        assert_eq!(
            header_left.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG.raw())
        );
        let header_div_rest_line = rt
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Line
                    && (p.local_pos[1] - idle_header_div_rect.origin.y).abs() < 1.5
            })
            .expect("header bottom divider must exist after pointer leave");
        assert_eq!(
            header_div_rest_line.fill_token_or_uv,
            u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
        );

        let mut rt_collapsed = AppRuntime::new(
            HoverExpanderApp { expanded: false },
            Vec2::new(640.0, 360.0),
        );
        let _ = rt_collapsed.frame(0.0);
        let collapsed_outer_rect = rt_collapsed
            .widget_rect(outer_key)
            .expect("collapsed outer rect");
        let collapsed_header_rect = rt_collapsed
            .widget_rect(EXP_KEY)
            .expect("collapsed header rect");

        let _ = rt_collapsed.pointer_move(collapsed_header_rect.center());
        let _ = rt_collapsed.frame(0.016);
        assert_eq!(
            collapsed_outer_rect.size,
            rt_collapsed
                .widget_rect(outer_key)
                .expect("collapsed hovered outer rect")
                .size
        );
        let collapsed_outer_hover = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(outer_key).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_outer_hover.desc.border_color,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
        );
        let collapsed_stroke = rt_collapsed
            .host_primitives()
            .iter()
            .find(|p| {
                p.prim_type() == unbound_gpu::data::PrimType::Stroke
                    && (p.size[0] - collapsed_outer_rect.size.x).abs() < 0.5
                    && (p.size[1] - collapsed_outer_rect.size.y).abs() < 0.5
            })
            .expect("collapsed hovered outer frame must emit Stroke");
        assert_eq!(
            collapsed_stroke.border_token_or_tex,
            u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
        );
        let collapsed_header_hover = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_header_hover.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
        );

        let _ =
            rt_collapsed.pointer_down(collapsed_header_rect.center(), crate::PointerButton::Left);
        let _ = rt_collapsed.frame(0.032);
        assert_eq!(
            collapsed_header_rect.size,
            rt_collapsed
                .widget_rect(EXP_KEY)
                .expect("collapsed pressed header rect")
                .size
        );
        let collapsed_header_pressed = rt_collapsed
            .world
            .get(rt_collapsed.world.find_key(EXP_KEY).unwrap())
            .unwrap();
        assert_eq!(
            collapsed_header_pressed.desc.fill,
            u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
        );
    }

    #[test]
    fn drill_in_cards_use_card_bg_hover_and_pressed_tokens() {
        const PAGE_KEY: u64 = 0x9021_0001;
        const SEC_KEY: u64 = 0x9021_0002;
        const DRILL_KEY: u64 = 0x9021_0010;
        const WIN11_DRILL_KEY: u64 = 0x9021_0020;

        struct DrillInCardsApp;
        impl Application for DrillInCardsApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC_KEY, "Navigation", |sec| {
                        sec.drill_in_card(
                            DRILL_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Settings),
                            "System",
                            "Display and power",
                            |_, _| {},
                        );
                    });
                    page.view.win11_drill_in_card(
                        WIN11_DRILL_KEY,
                        Some(FluentIcon::Settings),
                        "Personalization",
                        "Colors and themes",
                        Some("Light"),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(DrillInCardsApp, Vec2::new(640.0, 400.0));
        let _ = rt.frame(0.0);

        for card_key in [DRILL_KEY, WIN11_DRILL_KEY] {
            let rect = rt.widget_rect(card_key).expect("drill-in card rect");
            let rest = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                rest.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG.raw())
            );
            assert_eq!(
                rest.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER.raw())
            );

            let _ = rt.pointer_move(rect.center());
            let _ = rt.frame(0.016);
            let hovered = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                hovered.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG_HOVER.raw())
            );
            assert_eq!(
                hovered.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
            );

            let _ = rt.pointer_down(rect.center(), crate::PointerButton::Left);
            let _ = rt.frame(0.032);
            let pressed = rt.world.get(rt.world.find_key(card_key).unwrap()).unwrap();
            assert_eq!(
                pressed.desc.fill,
                u32::from(unbound_theme::Token::CARD_BG_PRESSED.raw())
            );
            assert_eq!(
                pressed.desc.border_color,
                u32::from(unbound_theme::Token::CARD_BORDER_HOVER.raw())
            );

            let _ = rt.pointer_up(rect.center(), crate::PointerButton::Left);
            let _ = rt.pointer_move(Vec2::new(630.0, 390.0));
            let _ = rt.frame(0.048);
        }
    }

    #[test]
    fn full_width_settings_card_enforces_59px_17px_indent_header_action_and_right_alignment() {
        const PAGE_KEY: u64 = 0x9030_0001;
        const SEC_KEY: u64 = 0x9030_0010;
        const ICON_CARD_KEY: u64 = 0x9030_0020;
        const ICONLESS_CARD_KEY: u64 = 0x9030_0030;
        const ACTION_BTN_KEY: u64 = 0x9030_0025;
        const ICON_CONTENT_KEY: u64 = 0x9030_0026;
        const ICONLESS_CONTENT_KEY: u64 = 0x9030_0036;

        struct FullWidthCardApp;
        impl Application for FullWidthCardApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(PAGE_KEY, |page| {
                    page.section(SEC_KEY, "Paths", |sec| {
                        sec.full_width_card_with_action(
                            ICON_CARD_KEY,
                            SettingsIconSlot::fluent(FluentIcon::Folder),
                            "Source library",
                            "Select source folder to migrate",
                            |right, _| {
                                right.button(ACTION_BTN_KEY, ButtonDesc::label("Re-probe"));
                            },
                            |slot, _| {
                                let mut full_bar = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(32.0));
                                full_bar.flex_shrink = 0.0;
                                slot.container(ICON_CONTENT_KEY, full_bar, |_| {});
                            },
                        );
                        sec.full_width_card(
                            ICONLESS_CARD_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Target library",
                            "Select destination folder",
                            |slot, _| {
                                let mut full_bar = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(32.0));
                                full_bar.flex_shrink = 0.0;
                                slot.container(ICONLESS_CONTENT_KEY, full_bar, |_| {});
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(FullWidthCardApp, Vec2::new(900.0, 600.0));
        let _ = rt.frame(0.0);

        let icon_card_rect = rt.widget_rect(ICON_CARD_KEY).expect("icon card rect");
        let iconless_card_rect = rt
            .widget_rect(ICONLESS_CARD_KEY)
            .expect("iconless card rect");
        let icon_content_rect = rt
            .widget_rect(ICON_CONTENT_KEY)
            .expect("icon full-width content rect");
        let iconless_content_rect = rt
            .widget_rect(ICONLESS_CONTENT_KEY)
            .expect("iconless full-width content rect");
        let action_btn_rect = rt.widget_rect(ACTION_BTN_KEY).expect("header action rect");

        let icon_indent = icon_content_rect.origin.x - (icon_card_rect.origin.x + 1.0);
        assert!(
            (icon_indent - 59.0).abs() < 0.5,
            "expected 59px left indent with icon, got {icon_indent}"
        );

        let iconless_indent = iconless_content_rect.origin.x - (iconless_card_rect.origin.x + 1.0);
        assert!(
            (iconless_indent - 17.0).abs() < 0.5,
            "expected 17px left indent without icon, got {iconless_indent}"
        );

        assert!(
            (icon_content_rect.max().x - iconless_content_rect.max().x).abs() < 0.5,
            "adjacent full-width cards must align right edges"
        );
        assert!(
            action_btn_rect.max().y <= icon_content_rect.origin.y + 0.5,
            "header_action must sit in upper header row above full-width content slot"
        );

        crate::testing::assert_headless_layout_invariants(&rt);
    }

    #[test]
    fn custom_row_and_row_between_enforce_min_width_zero_no_overflow() {
        const CARD_KEY: u64 = 0x9040_0001;
        const CUSTOM_ROW_KEY: u64 = 0x9040_0002;
        const ROW_BETWEEN_KEY: u64 = 0x9040_0003;
        const TRAILING_BTN_KEY: u64 = 0x9040_0004;

        struct OverflowGuardApp;
        impl Application for OverflowGuardApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_card(CARD_KEY, |card| {
                    card.custom_row(CUSTOM_ROW_KEY, |row| {
                        row.row_between(ROW_BETWEEN_KEY, |rb| {
                            rb.col_grow(0x9040_0010, 2.0, |left| {
                                left.text_primary_wrap(
                                    0x9040_0011,
                                    "Very long description text that must wrap cleanly inside narrow settings cards without pushing trailing controls outside the card bounds",
                                    unbound_text::TextStyle::sized(14.0),
                                );
                            });
                            rb.button(TRAILING_BTN_KEY, ButtonDesc::label("Action"));
                        });
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(OverflowGuardApp, Vec2::new(480.0, 320.0));
        let _ = rt.frame(0.0);

        let custom_node = rt
            .world
            .get(rt.world.find_key(CUSTOM_ROW_KEY).unwrap())
            .unwrap();
        assert_eq!(custom_node.desc.min_width, Dim::px(0.0));
        let rb_node = rt
            .world
            .get(rt.world.find_key(ROW_BETWEEN_KEY).unwrap())
            .unwrap();
        assert_eq!(rb_node.desc.min_width, Dim::px(0.0));

        let card_rect = rt.widget_rect(CARD_KEY).expect("card rect");
        let btn_rect = rt.widget_rect(TRAILING_BTN_KEY).expect("button rect");
        assert!(
            btn_rect.max().x <= card_rect.max().x - 1.0 + 0.5,
            "trailing button must remain inside card right edge"
        );
        crate::testing::assert_headless_layout_invariants(&rt);
    }

    #[test]
    fn overflow_menu_popup_aligns_plain_shortcuts_in_left_aligned_right_column() {
        const TRIGGER_KEY: u64 = 0x9050_0001;

        struct OverflowShortcutAlignApp;
        impl Application for OverflowShortcutAlignApp {
            type State = ();
            fn init(&mut self, _: &mut AppContext) -> Self::State {}
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
                let items = vec![
                    MenuItem::action("Preferences").with_shortcut("Ctrl+,"),
                    MenuItem::action("Command Palette").with_shortcut("Ctrl+Shift+P"),
                    MenuItem::action(
                        "Extremely long overflow menu item label that exceeds popup max width",
                    )
                    .with_shortcut("Ctrl+K"),
                ];
                ui.overflow_menu_popup(
                    TRIGGER_KEY,
                    Rect::new(260.0, 20.0, 28.0, 28.0),
                    Vec2::new(640.0, 480.0),
                    &items,
                );
            }
        }

        let mut rt = AppRuntime::new(OverflowShortcutAlignApp, Vec2::new(640.0, 480.0));
        let _ = rt.frame(0.0);

        let popup_rect = rt
            .widget_rect(overflow_menu_popup_key(TRIGGER_KEY))
            .expect("overflow menu popup rect");
        let hint0 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 0), 0x5c07))
            .expect("short shortcut hint rect");
        let hint1 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 1), 0x5c07))
            .expect("long shortcut hint rect");
        let hint2 = rt
            .widget_rect(mix_key(overflow_menu_item_key(TRIGGER_KEY, 2), 0x5c07))
            .expect("overflow label shortcut hint rect");

        assert!(
            (hint0.origin.x - hint1.origin.x).abs() < 0.05
                && (hint1.origin.x - hint2.origin.x).abs() < 0.05,
            "all overflow menu shortcuts must share identical left-aligned column origin.x: {hint0:?}, {hint1:?}, {hint2:?}"
        );
        for (idx, h) in [hint0, hint1, hint2].into_iter().enumerate() {
            assert!(
                h.max().x <= popup_rect.max().x + 0.5,
                "shortcut hint #{idx} must stay within popup right edge: {h:?} vs {popup_rect:?}"
            );
        }
        crate::testing::assert_headless_layout_invariants(&rt);
    }
}
