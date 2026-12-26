use unbound_abi::{Align, Dim, Edges, Justify, NodeFlags, RawNodeDesc};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;
use unbound_theme::typography::{self, geometry as geo};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, ControlState, ProgressDesc, SettingsIconSlot,
    SettingsIconSlotWidget, ShellIconDesc, TextCtx, TextInputDesc, UiWidget, WidgetInputEvent,
    WidgetOutput, WidgetReduceCtx, WidgetReduceOutcome,
};

use crate::settings::{SettingsCardGroup, SettingsExpanderBody, SettingsPage, SettingsSection};
use crate::{KeyDiscriminator, ViewBuilder, mix_key};
use unbound_world::NodeId;

#[must_use]
pub fn format_settings_metadata(parts: &[String]) -> String {
    parts
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsUpdateHero {
    pub icon: SettingsIconSlot,
    pub icon_ink: Token,
    pub title: String,
    pub subtitle: String,
    pub primary_button_key: u64,
    pub primary_button_label: String,
    pub primary_button_disabled: bool,
    pub checking: bool,
    pub progress: Option<f32>,
    pub bottom_gap: f32,
    pub highlighted: bool,
}

impl SettingsUpdateHero {
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        primary_button_key: impl KeyDiscriminator,
        primary_button_label: impl Into<String>,
    ) -> Self {
        Self {
            icon,
            icon_ink: Token::PRIMARY,
            title: title.into(),
            subtitle: subtitle.into(),
            primary_button_key: primary_button_key.into_u64(),
            primary_button_label: primary_button_label.into(),
            primary_button_disabled: false,
            checking: false,
            progress: None,
            bottom_gap: geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP,
            highlighted: false,
        }
    }

    #[must_use]
    pub const fn with_icon_ink(mut self, ink: Token) -> Self {
        self.icon_ink = ink;
        self
    }

    #[must_use]
    pub const fn with_checking(mut self, checking: bool) -> Self {
        self.checking = checking;
        self
    }

    #[must_use]
    pub const fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    #[must_use]
    pub const fn with_primary_disabled(mut self, disabled: bool) -> Self {
        self.primary_button_disabled = disabled;
        self
    }

    #[must_use]
    pub fn with_bottom_gap(mut self, gap: f32) -> Self {
        self.bottom_gap = if gap.is_finite() && gap >= 0.0 {
            gap
        } else {
            geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP
        };
        self
    }

    #[must_use]
    pub const fn with_highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsHeroHeader {
    pub icon: Option<FluentIcon>,
    pub title: String,
    pub subtitle: String,
    pub caption: String,
    pub media_width: f32,
    pub media_height: f32,
    pub bottom_gap: f32,
}

impl SettingsHeroHeader {
    #[must_use]
    pub fn new(title: impl Into<String>, subtitle: impl Into<String>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            subtitle: subtitle.into(),
            caption: String::new(),
            media_width: geo::SETTINGS_HERO_MEDIA_WIDTH,
            media_height: geo::SETTINGS_HERO_MEDIA_HEIGHT,
            bottom_gap: geo::SETTINGS_UPDATE_HERO_BOTTOM_GAP,
        }
    }

    #[must_use]
    pub const fn with_icon(mut self, icon: FluentIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    #[must_use]
    pub fn with_caption(mut self, caption: impl Into<String>) -> Self {
        self.caption = caption.into();
        self
    }

    #[must_use]
    pub fn with_media_size(mut self, width: f32, height: f32) -> Self {
        if width.is_finite() && width > 0.0 {
            self.media_width = width;
        }
        if height.is_finite() && height > 0.0 {
            self.media_height = height;
        }
        self
    }

    #[must_use]
    pub fn with_bottom_gap(mut self, gap: f32) -> Self {
        if gap.is_finite() && gap >= 0.0 {
            self.bottom_gap = gap;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsListToolbar {
    pub search_input_key: u64,
    pub search_placeholder: String,
    pub count_label: String,
    pub search_width: f32,
    pub row_gap: f32,
    pub bottom_gap: f32,
}

impl SettingsListToolbar {
    #[must_use]
    pub fn new(
        search_input_key: impl KeyDiscriminator,
        search_placeholder: impl Into<String>,
        count_label: impl Into<String>,
    ) -> Self {
        Self {
            search_input_key: search_input_key.into_u64(),
            search_placeholder: search_placeholder.into(),
            count_label: count_label.into(),
            search_width: geo::SETTINGS_LIST_SEARCH_WIDTH,
            row_gap: geo::SETTINGS_LIST_TOOLBAR_ROW_GAP,
            bottom_gap: geo::SETTINGS_LIST_TOOLBAR_BOTTOM_GAP,
        }
    }

    #[must_use]
    pub fn with_search_width(mut self, width: f32) -> Self {
        if width.is_finite() && width > 0.0 {
            self.search_width = width;
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsListItemCard {
    pub icon: SettingsIconSlot,
    pub title: String,
    pub metadata: Vec<String>,
    pub trailing_summary: String,
    pub more_button_key: Option<u64>,
    pub highlighted: bool,
}

impl SettingsListItemCard {
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        metadata: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            metadata: metadata.into_iter().map(Into::into).collect(),
            trailing_summary: String::new(),
            more_button_key: None,
            highlighted: false,
        }
    }

    #[must_use]
    pub fn with_trailing_summary(mut self, summary: impl Into<String>) -> Self {
        self.trailing_summary = summary.into();
        self
    }

    #[must_use]
    pub fn with_more_button(mut self, key: impl KeyDiscriminator) -> Self {
        self.more_button_key = Some(key.into_u64());
        self
    }

    #[must_use]
    pub const fn with_highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SettingsExpandableListItem {
    pub icon: SettingsIconSlot,
    pub title: String,
    pub metadata: Vec<String>,
    pub expanded: bool,
}

impl SettingsExpandableListItem {
    #[must_use]
    pub fn new(
        icon: SettingsIconSlot,
        title: impl Into<String>,
        metadata: impl IntoIterator<Item = impl Into<String>>,
        expanded: bool,
    ) -> Self {
        Self {
            icon,
            title: title.into(),
            metadata: metadata.into_iter().map(Into::into).collect(),
            expanded,
        }
    }
}

#[derive(Clone, Debug)]
struct HeroPrimaryButtonWidget {
    inner: ButtonDesc,
    disabled: bool,
}

impl HeroPrimaryButtonWidget {
    const HORIZONTAL_PADDING: f32 = 12.0;

    fn new(inner: ButtonDesc) -> Self {
        Self {
            inner,
            disabled: false,
        }
    }

    const fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl UiWidget for HeroPrimaryButtonWidget {
    type State = <ButtonDesc as UiWidget>::State;

    const FOCUS_CONTRACT: unbound_widgets::ergonomics::FocusContract =
        unbound_widgets::ergonomics::FocusContract::LeafAction {
            activation: unbound_input::ActivationPolicy::Button,
        };

    fn initial_state(&self) -> Self::State {
        self.inner.initial_state()
    }

    fn sync_state(&self, state: &mut Self::State) {
        self.inner.sync_state(state);
    }

    fn intrinsic_size(&self, text_ctx: &mut TextCtx<'_>) -> Vec2 {
        let measured = text_ctx.measure_line(&self.inner.label, self.inner.font_size, 400);
        let width = (measured.x + Self::HORIZONTAL_PADDING * 2.0)
            .ceil()
            .max(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
        Vec2::new(width, geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT)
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

impl<'a> ViewBuilder<'a> {
    pub fn settings_update_hero(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
    ) -> NodeId {
        self.settings_update_hero_with_extras(key, desc, |_| {}, |_| {})
    }

    pub fn settings_update_hero_with_extras(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
        build_secondary_actions: impl FnOnce(&mut Self),
        build_extras: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut outer_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(10.0)
            .radius(unbound_theme::CornerRole::Card.base_radius());
        if desc.highlighted {
            outer_desc = outer_desc
                .outline(Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        outer_desc.flex_shrink = 0.0;

        let effective_icon = if desc.checking {
            let mut src = unbound_icons::AnimatedIconSource::new(
                unbound_icons::AnimatedIconPreset::SyncSpin,
                0.0,
            );
            if self
                .ctx
                .motion_policy
                .should_snap_for(unbound_anim::MotionCategory::Decorative, false)
            {
                src.reduced_motion = true;
            }
            SettingsIconSlot::animated(src)
        } else {
            desc.icon
        };

        let node = self.container(raw_key, outer_desc, |outer| {
            let mut row_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .height(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE))
                .align(Align::Center)
                .gap(geo::SETTINGS_UPDATE_HERO_ICON_GAP);
            row_desc.min_height = Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE);
            row_desc.flex_shrink = 0.0;

            outer.container(mix_key(raw_key, 0x4e20_0001), row_desc, |row| {
                let mut icon_box = RawNodeDesc::container()
                    .width(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE))
                    .height(Dim::px(geo::SETTINGS_UPDATE_HERO_ICON_SIZE));
                icon_box.flex_shrink = 0.0;
                row.add_with_layout(
                    mix_key(raw_key, 0x4e20_0002),
                    icon_box,
                    SettingsIconSlotWidget::new(effective_icon)
                        .with_ink(desc.icon_ink)
                        .with_slot_size(Vec2::splat(geo::SETTINGS_UPDATE_HERO_ICON_SIZE)),
                );

                let mut text_col = RawNodeDesc::container()
                    .column()
                    .justify(Justify::Center)
                    .gap(0.0);
                text_col.flex_grow = 1.0;
                text_col.min_width = Dim::px(0.0);
                row.container(mix_key(raw_key, 0x4e20_0003), text_col, |meta| {
                    meta.text_primary(
                        mix_key(raw_key, 0x4e20_0004),
                        desc.title,
                        geo::SETTINGS_UPDATE_HERO_TITLE_SIZE,
                        typography::weight::SEMIBOLD,
                    );
                    if !desc.checking && !desc.subtitle.is_empty() {
                        meta.text_muted(
                            mix_key(raw_key, 0x4e20_0005),
                            desc.subtitle,
                            geo::SETTINGS_UPDATE_HERO_SUBTITLE_SIZE,
                        );
                    }
                });

                let mut right_desc = RawNodeDesc::container()
                    .row()
                    .align(Align::Center)
                    .gap(12.0);
                right_desc.flex_shrink = 0.0;
                row.container(mix_key(raw_key, 0x4e20_0006), right_desc, |actions| {
                    if desc.checking {
                        let mut prog_wrap = RawNodeDesc::container()
                            .width(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_WIDTH))
                            .height(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT));
                        prog_wrap.flex_shrink = 0.0;
                        let prog_desc = match desc.progress {
                            Some(val) => ProgressDesc::new(Rect::ZERO).value(val.clamp(0.0, 1.0)),
                            None => ProgressDesc::new(Rect::ZERO).indeterminate(),
                        };
                        actions.container(mix_key(raw_key, 0x4e20_0007), prog_wrap, |pw| {
                            let mut prog_layout = RawNodeDesc::container()
                                .width(Dim::percent(100.0))
                                .height(Dim::px(geo::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT));
                            prog_layout.flex_shrink = 0.0;
                            pw.add_with_layout(
                                mix_key(raw_key, 0x4e20_0008),
                                prog_layout,
                                prog_desc,
                            );
                        });
                    }

                    build_secondary_actions(actions);

                    let mut btn_box = RawNodeDesc::container()
                        .height(Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT));
                    btn_box.min_width = Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
                    btn_box.flex_shrink = 0.0;
                    actions.container(mix_key(raw_key, 0x4e20_0009), btn_box, |bw| {
                        let btn = HeroPrimaryButtonWidget::new(
                            ButtonDesc::label(desc.primary_button_label)
                                .variant(ButtonVariant::Primary)
                                .size(ButtonSize::Md),
                        )
                        .disabled(desc.checking || desc.primary_button_disabled);
                        let mut btn_layout = RawNodeDesc::container()
                            .height(Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT));
                        btn_layout.min_width = Dim::px(geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH);
                        btn_layout.flex_shrink = 0.0;
                        bw.unscoped(|ui| {
                            ui.add_with_layout(desc.primary_button_key, btn_layout, btn);
                        });
                    });
                });
            });

            build_extras(outer);
        });
        self.world.set_debug_meta_if_absent(
            node,
            crate::NodeDebugMeta::new("SettingsUpdateHero").with_role_name("SettingsUpdateHero"),
        );
        node
    }

    pub fn settings_hero_header(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let fallback_icon = desc.icon;
        let media_w = desc.media_width;
        let media_h = desc.media_height;
        self.settings_hero_header_with_media(
            key,
            desc,
            move |media| {
                if let Some(icon) = fallback_icon {
                    let icon_sz = (media_w.min(media_h) * 0.5).clamp(24.0, 48.0);
                    media.shell_icon(
                        mix_key(0x4e20_1001, icon as u64),
                        ShellIconDesc::new(icon).size(icon_sz),
                    );
                }
            },
            build_trailing,
        )
    }

    pub fn settings_hero_header_with_media(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_media: impl FnOnce(&mut Self),
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut root_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(20.0);
        root_desc.min_height = Dim::px(desc.media_height);
        root_desc.flex_shrink = 0.0;

        self.container(raw_key, root_desc, |row| {
            let mut media_desc = RawNodeDesc::container()
                .column()
                .width(Dim::px(desc.media_width))
                .height(Dim::px(desc.media_height))
                .align(Align::Center)
                .justify(Justify::Center)
                .radius(unbound_theme::CornerRole::Card.base_radius())
                .fill_token(u32::from(Token::CARD_BG.raw()))
                .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
            media_desc.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x4e20_2001), media_desc, build_media);

            let mut text_col = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .gap(2.0);
            text_col.flex_grow = 1.0;
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(raw_key, 0x4e20_2002), text_col, |meta| {
                meta.text_primary(
                    mix_key(raw_key, 0x4e20_2003),
                    desc.title,
                    24.0,
                    typography::weight::SEMIBOLD,
                );
                if !desc.subtitle.is_empty() {
                    meta.text_muted(
                        mix_key(raw_key, 0x4e20_2004),
                        desc.subtitle,
                        typography::font_size::BODY,
                    );
                }
                if !desc.caption.is_empty() {
                    meta.text_muted(
                        mix_key(raw_key, 0x4e20_2005),
                        desc.caption,
                        typography::font_size::CAPTION,
                    );
                }
            });

            let mut trailing_desc = RawNodeDesc::container()
                .row()
                .align(Align::Center)
                .gap(12.0);
            trailing_desc.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x4e20_2006), trailing_desc, build_trailing);
        })
    }

    pub fn settings_list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut Self),
        build_filters: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let mut col_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .padding(Edges::ltrb(0.0, 0.0, 0.0, desc.bottom_gap))
            .gap(desc.row_gap);
        col_desc.flex_shrink = 0.0;

        self.container(raw_key, col_desc, |col| {
            let mut row1 = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .justify(Justify::SpaceBetween)
                .align(Align::Center)
                .gap(12.0);
            row1.min_height = Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT);
            row1.flex_shrink = 0.0;
            col.container(mix_key(raw_key, 0x1157_0001), row1, |r1| {
                let mut search_box = RawNodeDesc::container()
                    .width(Dim::px(desc.search_width))
                    .height(Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT));
                search_box.max_width = Dim::percent(100.0);
                search_box.flex_shrink = 1.0;
                r1.container(mix_key(raw_key, 0x1157_0002), search_box, |sb| {
                    let mut input_layout = RawNodeDesc::container()
                        .width(Dim::percent(100.0))
                        .height(Dim::px(geo::SETTINGS_LIST_SEARCH_HEIGHT));
                    input_layout.flex_shrink = 0.0;
                    sb.unscoped(|ui| {
                        ui.add_with_layout(
                            desc.search_input_key,
                            input_layout,
                            TextInputDesc::new(Rect::ZERO)
                                .placeholder(desc.search_placeholder)
                                .clearable(true),
                        );
                    });
                });

                let mut top_right = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                top_right.flex_shrink = 0.0;
                r1.container(mix_key(raw_key, 0x1157_0003), top_right, build_top_trailing);
            });

            let mut row2 = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .justify(Justify::SpaceBetween)
                .align(Align::Center)
                .gap(12.0);
            row2.flex_shrink = 0.0;
            col.container(mix_key(raw_key, 0x1157_0004), row2, |r2| {
                r2.text_muted(
                    mix_key(raw_key, 0x1157_0005),
                    desc.count_label,
                    typography::font_size::BODY,
                );
                let mut filters_box = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
                filters_box.flex_shrink = 0.0;
                r2.container(mix_key(raw_key, 0x1157_0006), filters_box, build_filters);
            });
        })
    }

    pub fn settings_list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut Self),
    ) -> NodeId {
        let raw_key = key.into_u64();
        let has_icon = desc.icon.has_icon();
        let subtitle = format_settings_metadata(&desc.metadata);

        let available_width = self
            .widget_rect(raw_key)
            .map(|r| r.size.x)
            .filter(|&w| w > 1.0 && w.is_finite())
            .unwrap_or_else(|| self.viewport_rect().size.x);
        let right_inset = if available_width < crate::settings::SETTINGS_CARD_COMPACT_THRESHOLD {
            16.0
        } else {
            geo::SETTINGS_TRAILING_INSET
        };
        let mut card_desc = RawNodeDesc::container()
            .row()
            .width(Dim::percent(100.0))
            .align(Align::Center)
            .padding(Edges::ltrb(
                geo::SETTINGS_ROW_ICON_INSET,
                12.0,
                right_inset,
                12.0,
            ))
            .gap(if has_icon {
                geo::SETTINGS_LIST_ITEM_ICON_GAP
            } else {
                12.0
            })
            .radius(unbound_theme::CornerRole::Card.base_radius())
            .fill_token(u32::from(Token::CARD_BG.raw()))
            .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
        if desc.highlighted {
            card_desc = card_desc
                .outline(Token::PRIMARY.raw(), 1.5)
                .outline_elevated(true);
        }
        card_desc.min_width = Dim::px(0.0);
        card_desc.min_height = Dim::px(geo::SETTINGS_CARD_MIN_HEIGHT);
        card_desc.flex_shrink = 0.0;

        self.container(raw_key, card_desc, |row| {
            if has_icon {
                let mut icon_box = RawNodeDesc::container()
                    .width(Dim::px(geo::SETTINGS_LIST_ITEM_ICON_SIZE))
                    .height(Dim::px(geo::SETTINGS_LIST_ITEM_ICON_SIZE));
                icon_box.flex_shrink = 0.0;
                row.add_with_layout(
                    mix_key(raw_key, 0x1157_1001),
                    icon_box,
                    SettingsIconSlotWidget::new(desc.icon)
                        .with_slot_size(Vec2::splat(geo::SETTINGS_LIST_ITEM_ICON_SIZE)),
                );
            }

            let mut text_col = RawNodeDesc::container()
                .column()
                .justify(Justify::Center)
                .gap(2.0)
                .flags(NodeFlags::CLIP);
            text_col.flex_grow = 1.0;
            text_col.flex_shrink = 1.0;
            text_col.flex_basis = Dim::px(0.0);
            text_col.min_width = Dim::px(0.0);
            row.container(mix_key(raw_key, 0x1157_1002), text_col, |meta| {
                let mut title_style = unbound_text::TextStyle::sized(typography::font_size::BODY);
                title_style.weight = typography::weight::REGULAR;
                meta.text_elided(
                    mix_key(raw_key, 0x1157_1003),
                    desc.title,
                    title_style,
                    Token::TEXT_PRIMARY,
                );
                if !subtitle.is_empty() {
                    let subtitle_style =
                        unbound_text::TextStyle::sized(typography::font_size::CAPTION);
                    meta.text_elided(
                        mix_key(raw_key, 0x1157_1004),
                        subtitle,
                        subtitle_style,
                        Token::TEXT_SECONDARY,
                    );
                }
            });

            let mut trailing_box = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
            trailing_box.flex_shrink = 0.0;
            row.container(mix_key(raw_key, 0x1157_1005), trailing_box, |right| {
                if !desc.trailing_summary.is_empty() {
                    right.text_muted(
                        mix_key(raw_key, 0x1157_1006),
                        desc.trailing_summary,
                        typography::font_size::CAPTION,
                    );
                }
                right.with_settings_trailing_slot(true, build_trailing);
                if let Some(more_key) = desc.more_button_key {
                    let mut more_layout = RawNodeDesc::container()
                        .width(Dim::px(geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE))
                        .height(Dim::px(geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE));
                    more_layout.flex_shrink = 0.0;
                    right.unscoped(|ui| {
                        ui.add_with_layout(
                            more_key,
                            more_layout,
                            ButtonDesc::icon_btn("")
                                .shell_icon(FluentIcon::MoreHorizontal)
                                .with_icon_size(16.0)
                                .variant(ButtonVariant::Subtle)
                                .size(ButtonSize::Md),
                        );
                    });
                }
            });
        })
    }

    pub fn settings_expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut Self),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        let subtitle = format_settings_metadata(&desc.metadata);
        self.settings_expander_with_header_control_and_icon_slot(
            key.into_u64(),
            desc.icon,
            desc.title,
            subtitle,
            desc.expanded,
            build_header_control,
            build_body,
        )
    }
}

impl<'a, 'b> SettingsPage<'a, 'b> {
    pub fn update_hero(&mut self, key: impl KeyDiscriminator, desc: SettingsUpdateHero) -> NodeId {
        self.view_mut().settings_update_hero(key, desc)
    }

    pub fn update_hero_with_extras(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsUpdateHero,
        build_secondary_actions: impl FnOnce(&mut ViewBuilder<'_>),
        build_extras: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut().settings_update_hero_with_extras(
            key,
            desc,
            build_secondary_actions,
            build_extras,
        )
    }

    pub fn hero_header(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsHeroHeader,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_hero_header(key, desc, build_trailing)
    }

    pub fn list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build_filters: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_toolbar(key, desc, build_top_trailing, build_filters)
    }
}

impl<'a, 'b> SettingsCardGroup<'a, 'b> {
    pub fn list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_item_card(key, desc, build_trailing)
    }

    pub fn expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view_mut()
            .settings_expandable_list_item(key, desc, build_header_control, build_body)
    }
}

impl<'a, 'b> SettingsSection<'a, 'b> {
    pub fn list_toolbar(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListToolbar,
        build_top_trailing: impl FnOnce(&mut ViewBuilder<'_>),
        build_filters: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_toolbar(key, desc, build_top_trailing, build_filters)
    }

    pub fn list_item_card(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsListItemCard,
        build_trailing: impl FnOnce(&mut ViewBuilder<'_>),
    ) -> NodeId {
        self.view_mut()
            .settings_list_item_card(key, desc, build_trailing)
    }

    pub fn expandable_list_item(
        &mut self,
        key: impl KeyDiscriminator,
        desc: SettingsExpandableListItem,
        build_header_control: impl FnOnce(&mut ViewBuilder<'_>),
        build_body: impl FnOnce(&mut SettingsExpanderBody<'_, '_>),
    ) -> NodeId {
        self.view_mut()
            .settings_expandable_list_item(key, desc, build_header_control, build_body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome};
    use unbound_widgets::WidgetIcon;

    #[test]
    fn format_settings_metadata_joins_non_empty_segments_with_pipe() {
        let parts = vec![
            "2.4.0".to_owned(),
            "   ".to_owned(),
            "Core Team".to_owned(),
            "2026-12-10".to_owned(),
        ];
        assert_eq!(
            format_settings_metadata(&parts),
            "2.4.0 | Core Team | 2026-12-10"
        );
    }

    #[test]
    fn update_hero_enforces_phase1_geometry_and_zero_layout_shift_between_idle_and_checking() {
        const HERO_KEY: u64 = 0x9100_0001;
        const BTN_KEY: u64 = 0x9100_0002;

        struct UpdateHeroApp {
            checking: bool,
        }
        impl Application for UpdateHeroApp {
            type State = bool;
            fn init(&mut self, _: &mut AppContext) -> Self::State {
                self.checking
            }
            fn reduce(
                &mut self,
                _: &mut Self::State,
                _: AppEvent,
                _: &mut AppContext,
            ) -> EventOutcome {
                EventOutcome::new(DirtyFlags::NONE)
            }
            fn view(&mut self, checking: &Self::State, ui: &mut ViewBuilder<'_>) {
                ui.settings_page(0x9100_0010, |page| {
                    page.update_hero(
                        HERO_KEY,
                        SettingsUpdateHero::new(
                            SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
                            if *checking {
                                "Checking for updates..."
                            } else {
                                "You're up to date"
                            },
                            "Last checked: Today, 09:30",
                            BTN_KEY,
                            "Check for updates",
                        )
                        .with_checking(*checking),
                    );
                });
            }
        }

        let mut rt = AppRuntime::new(UpdateHeroApp { checking: false }, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        let hero_outer = rt.world.get(rt.world.find_key(HERO_KEY).unwrap()).unwrap();
        assert_eq!(hero_outer.desc.padding.bottom, 14.0);

        let hero_row = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0001)).unwrap())
            .unwrap();
        assert_eq!(hero_row.desc.height, Dim::px(96.0));
        assert_eq!(hero_row.desc.gap_column, 18.0);

        let icon_node = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0002)).unwrap())
            .unwrap();
        assert_eq!(icon_node.desc.width, Dim::px(96.0));
        assert_eq!(icon_node.desc.height, Dim::px(96.0));

        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0005)).is_some());
        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0007)).is_none());

        let btn_node = rt.world.get(rt.world.find_key(BTN_KEY).unwrap()).unwrap();
        assert_eq!(btn_node.desc.min_width, Dim::px(136.0));
        assert_eq!(btn_node.desc.height, Dim::px(32.0));
        let idle_hero_rect = rt.widget_rect(HERO_KEY).unwrap();
        let idle_btn_rect = rt.widget_rect(BTN_KEY).unwrap();

        *rt.state_mut() = true;
        rt.request_full_rebuild();
        let _ = rt.frame(0.016);

        assert!(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0005)).is_none());
        let prog_wrap = rt
            .world
            .get(rt.world.find_key(mix_key(HERO_KEY, 0x4e20_0007)).unwrap())
            .unwrap();
        assert_eq!(prog_wrap.desc.width, Dim::px(293.0));
        assert_eq!(prog_wrap.desc.height, Dim::px(3.0));

        let checking_hero_rect = rt.widget_rect(HERO_KEY).unwrap();
        let checking_btn_rect = rt.widget_rect(BTN_KEY).unwrap();
        assert_eq!(
            idle_hero_rect.size, checking_hero_rect.size,
            "Update Hero outer size must not shift between idle and checking states"
        );
        assert_eq!(
            idle_btn_rect, checking_btn_rect,
            "Primary action button must stay at exact same rect in checking state (zero layout shift)"
        );

        let prog_rect = rt.widget_rect(mix_key(HERO_KEY, 0x4e20_0007)).unwrap();
        assert!(
            (prog_rect.center().y - checking_btn_rect.center().y).abs() < 0.5,
            "Checking progress bar must be vertically centered with disabled primary button: prog={prog_rect:?}, btn={checking_btn_rect:?}"
        );

        rt.pointer_move(checking_btn_rect.center());
        let _ = rt.frame(0.032);
        assert!(
            !rt.context().is_hovered(BTN_KEY),
            "Primary action button must be truly disabled (non-hoverable) in Checking state"
        );
    }

    #[test]
    fn list_toolbar_item_card_and_expandable_item_enforce_phase1_geometry() {
        const TOOLBAR_KEY: u64 = 0x9101_0001;
        const SEARCH_KEY: u64 = 0x9101_0002;
        const ITEM_KEY: u64 = 0x9101_0010;
        const MORE_KEY: u64 = 0x9101_0011;
        const EXP_ITEM_KEY: u64 = 0x9101_0020;
        const EXP_CHILD_KEY: u64 = 0x9101_0021;
        const HERO_HDR_KEY: u64 = 0x9101_0030;

        struct ListArchetypeApp;
        impl Application for ListArchetypeApp {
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
                ui.settings_page(0x9101_0000, |page| {
                    page.hero_header(
                        HERO_HDR_KEY,
                        SettingsHeroHeader::new("WORKSTATION-01", "Desktop · 64 GB RAM")
                            .with_icon(FluentIcon::Desktop)
                            .with_caption("Local profile"),
                        |trailing| {
                            trailing.text_muted(0x9101_0031, "Connected", 14.0);
                        },
                    );
                    page.list_toolbar(
                        TOOLBAR_KEY,
                        SettingsListToolbar::new(SEARCH_KEY, "Search extensions", "2 items found"),
                        |_| {},
                        |_| {},
                    );
                    page.card_group(0x9101_0009u64, |group| {
                        group.list_item_card(
                            ITEM_KEY,
                            SettingsListItemCard::new(
                                SettingsIconSlot::fluent(FluentIcon::Package),
                                "Syntax Highlighter",
                                ["1.4.2", "Core Team", "2026-12-01"],
                            )
                            .with_trailing_summary("4.2 MB")
                            .with_more_button(MORE_KEY),
                            |_| {},
                        );
                        group.expandable_list_item(
                            EXP_ITEM_KEY,
                            SettingsExpandableListItem::new(
                                SettingsIconSlot::fluent(FluentIcon::Layers),
                                "Background Sync Worker",
                                ["3.0.0", "Enabled"],
                                true,
                            ),
                            |hdr| {
                                hdr.text_muted(0x9101_0025, "Active", 14.0);
                            },
                            |body| {
                                body.row(
                                    EXP_CHILD_KEY,
                                    "Auto-start",
                                    "Launch on sign-in",
                                    |r, _| {
                                        r.text_muted(0x9101_0026, "On", 14.0);
                                    },
                                );
                            },
                        );
                    });
                });
            }
        }

        let mut rt = AppRuntime::new(ListArchetypeApp, Vec2::new(1280.0, 900.0));
        let _ = rt.frame(0.0);

        let hero_hdr = rt
            .world
            .get(rt.world.find_key(HERO_HDR_KEY).unwrap())
            .unwrap();
        assert_eq!(hero_hdr.desc.padding.bottom, 14.0);
        let hero_media = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(HERO_HDR_KEY, 0x4e20_2001))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(hero_media.desc.width, Dim::px(112.0));
        assert_eq!(hero_media.desc.height, Dim::px(82.0));

        let toolbar = rt
            .world
            .get(rt.world.find_key(TOOLBAR_KEY).unwrap())
            .unwrap();
        assert_eq!(toolbar.desc.gap_row, 26.0);
        assert_eq!(toolbar.desc.padding.bottom, 10.0);
        let search_box = rt
            .world
            .get(
                rt.world
                    .find_key(mix_key(TOOLBAR_KEY, 0x1157_0002))
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(search_box.desc.width, Dim::px(367.0));
        assert_eq!(search_box.desc.height, Dim::px(32.0));

        let item_card = rt.world.get(rt.world.find_key(ITEM_KEY).unwrap()).unwrap();
        assert_eq!(item_card.desc.min_height, Dim::px(69.0));
        assert_eq!(item_card.desc.padding.left, 17.0);
        assert_eq!(item_card.desc.gap_column, 16.0);
        let item_icon = rt
            .world
            .get(rt.world.find_key(mix_key(ITEM_KEY, 0x1157_1001)).unwrap())
            .unwrap();
        assert_eq!(item_icon.desc.width, Dim::px(24.0));
        assert_eq!(item_icon.desc.height, Dim::px(24.0));
        let more_btn = rt.world.get(rt.world.find_key(MORE_KEY).unwrap()).unwrap();
        assert_eq!(more_btn.desc.width, Dim::px(40.0));
        assert_eq!(more_btn.desc.height, Dim::px(40.0));

        let exp_hdr = rt
            .world
            .get(rt.world.find_key(EXP_ITEM_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_hdr.desc.min_height, Dim::px(68.0));
        let exp_child = rt
            .world
            .get(rt.world.find_key(EXP_CHILD_KEY).unwrap())
            .unwrap();
        assert_eq!(exp_child.desc.padding.left, 59.0);
        assert_eq!(exp_child.desc.padding.right, 45.0);
        assert_eq!(exp_child.desc.min_height, Dim::px(50.0));
    }

    #[test]
    fn list_item_card_elides_long_title_and_subtitle_without_invading_trailing_box() {
        const ITEM_KEY: u64 = 0x9102_0010;
        const MORE_KEY: u64 = 0x9102_0011;
        const ACTION_KEY: u64 = 0x9102_0012;

        struct OverflowListItemApp;
        impl Application for OverflowListItemApp {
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
                ui.settings_page(0x9102_0000, |page| {
                    page.card_group(0x9102_0001u64, |group| {
                        group.list_item_card(
                            ITEM_KEY,
                            SettingsListItemCard::new(
                                SettingsIconSlot::fluent(FluentIcon::Link),
                                "Extremely Long Mirror Rewrite Rule Name That Must Truncate With Ellipsis In Narrow Layouts Without Overflowing",
                                [
                                    "#10",
                                    "github.com, raw.githubusercontent.com, objects.githubusercontent.com, release-assets.githubusercontent.com",
                                    "https://mirror.example.invalid/very/long/prefix/path/for/overflow/regression/testing/",
                                ],
                            )
                            .with_trailing_summary("128 ms")
                            .with_more_button(MORE_KEY),
                            |right| {
                                right.button(
                                    ACTION_KEY,
                                    ButtonDesc::label("Probe")
                                        .variant(ButtonVariant::Subtle)
                                        .size(ButtonSize::Sm),
                                );
                            },
                        );
                    });
                });
            }
        }

        for viewport in [Vec2::new(560.0, 480.0), Vec2::new(900.0, 600.0)] {
            let mut rt = AppRuntime::new(OverflowListItemApp, viewport);
            let _ = rt.frame(0.0);

            let title_key = mix_key(ITEM_KEY, 0x1157_1003);
            let subtitle_key = mix_key(ITEM_KEY, 0x1157_1004);
            let text_col_key = mix_key(ITEM_KEY, 0x1157_1002);
            let trailing_key = mix_key(ITEM_KEY, 0x1157_1005);

            let title_node = rt.world.get(rt.world.find_key(title_key).unwrap()).unwrap();
            assert_eq!(title_node.desc.flex_shrink, 1.0);
            assert_eq!(title_node.desc.min_width, Dim::px(0.0));

            let subtitle_node = rt
                .world
                .get(rt.world.find_key(subtitle_key).unwrap())
                .unwrap();
            assert_eq!(subtitle_node.desc.flex_shrink, 1.0);
            assert_eq!(subtitle_node.desc.min_width, Dim::px(0.0));

            let card_rect = rt.widget_rect(ITEM_KEY).unwrap();
            let text_col_rect = rt.widget_rect(text_col_key).unwrap();
            let title_rect = rt.widget_rect(title_key).unwrap();
            let subtitle_rect = rt.widget_rect(subtitle_key).unwrap();
            let trailing_rect = rt.widget_rect(trailing_key).unwrap();

            assert!(
                text_col_rect.origin.x + text_col_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: text_col right ({}) must not invade trailing_box left ({})",
                viewport,
                text_col_rect.origin.x + text_col_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                title_rect.origin.x + title_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: title right ({}) must not invade trailing_box left ({})",
                viewport,
                title_rect.origin.x + title_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                subtitle_rect.origin.x + subtitle_rect.size.x <= trailing_rect.origin.x + 0.5,
                "viewport {:?}: subtitle right ({}) must not invade trailing_box left ({})",
                viewport,
                subtitle_rect.origin.x + subtitle_rect.size.x,
                trailing_rect.origin.x
            );
            assert!(
                trailing_rect.origin.x + trailing_rect.size.x
                    <= card_rect.origin.x + card_rect.size.x + 0.5,
                "viewport {:?}: trailing_box right ({}) must remain inside card right ({})",
                viewport,
                trailing_rect.origin.x + trailing_rect.size.x,
                card_rect.origin.x + card_rect.size.x
            );
        }
    }
}
