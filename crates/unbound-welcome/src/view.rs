//! 开始页双布局响应式声明式视图渲染器与扩展钩子（零磁盘 I/O）。
//!
//! 严格遵循框架核心架构不变量：
//! - **双布局契约**：支持工作区标签页（[`WelcomeLayoutMode::WorkspaceTab`]）与居中独立页
//!   （[`WelcomeLayoutMode::StandaloneCentered`]），随视口宽度在宽/窄窗断点间自适应单双列；
//! - **ADR-0062 滚动持久化**：主滚动容器显式消费 `view_state.content_scroll.persistence`；
//! - **ADR-0087 焦点与地标**：顶部 Hero、引导分组与页面根容器均声明 `landmark_scope` 与
//!   AccessKit 无障碍角色标签，所有交互控件支持键盘焦点流转；
//! - **ADR-0094 超椭圆圆角**：卡片与容器统一消费 `CornerRole` 令牌。

use accesskit::Role;
use unbound_abi::{Align, Dim, Edges, Justify, RawNodeDesc};
use unbound_app::i18n::Locale;
use unbound_app::{ViewBuilder, mix_key};
use unbound_icons::FluentIcon;
use unbound_input::ScopeId;
use unbound_math::Rect;
use unbound_text::TextStyle;
use unbound_theme::{CornerRole, Token, typography};
use unbound_widgets::{
    BadgeDesc, BadgeVariant, ButtonDesc, ButtonSize, ButtonVariant, CheckboxDesc, ShellIconDesc,
    SwitchDesc,
};
use unbound_world::NodeId;

use super::event::{
    WELCOME_CLOSE_BUTTON_KEY, WELCOME_PRIMARY_ACTION_KEY, WELCOME_SECONDARY_ACTION_KEY,
    WELCOME_SHOW_ON_STARTUP_KEY, WelcomeActionDecoder,
};
use super::i18n::WelcomeStrings;
use super::model::{
    WelcomeBadgeTone, WelcomeCardInteraction, WelcomeCardItem, WelcomeLayoutMode, WelcomePageModel,
    WelcomeQuickAction, WelcomeSection,
};
use super::state::WelcomeViewState;

/// 工作区标签页模式默认最大内容宽度（px）。
pub const DEFAULT_WELCOME_MAX_WIDTH_TAB: f32 = 960.0;
/// 居中独立页模式默认最大卡片画布宽度（px）。
pub const DEFAULT_WELCOME_MAX_WIDTH_STANDALONE: f32 = 760.0;
/// 宽/窄窗双列自适应断点阈值（px；视口宽度 `>=` 该值时启用 2 列网格，否则折为 1 列）。
pub const DEFAULT_WELCOME_TWO_COLUMN_BREAKPOINT: f32 = 840.0;

/// 根据当前视口宽度与断点阈值解析卡片网格列数（`1` 或 `2`）。
#[must_use]
pub fn resolve_welcome_columns(viewport_width: f32, breakpoint: f32) -> usize {
    if viewport_width.is_finite() && viewport_width >= breakpoint {
        2
    } else {
        1
    }
}

/// 开始页声明式视图渲染配置。
#[derive(Clone, Debug, PartialEq)]
pub struct WelcomeViewConfig {
    /// 当前界面显示语言。
    pub locale: Locale,
    /// 可选自定义双语词条表覆盖（`None` 时按 `locale` 取内置默认文案）。
    pub strings_override: Option<WelcomeStrings>,
    /// 可选覆盖内容区最大宽度（`None` 时按布局模式采用默认限宽）。
    pub max_content_width: Option<f32>,
    /// 宽/窄窗单双列切换断点（默认 `840.0`）。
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
    /// 使用指定界面语言创建默认开始页渲染配置。
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            ..Self::default()
        }
    }

    /// 注入宿主覆写的 [`WelcomeStrings`] 词条表。
    #[must_use]
    pub fn with_strings(mut self, strings: WelcomeStrings) -> Self {
        self.strings_override = Some(strings);
        self
    }

    /// 显式覆盖最大内容列宽度（非有限或非正值将被忽略）。
    #[must_use]
    pub fn with_max_content_width(mut self, max_width: f32) -> Self {
        if max_width.is_finite() && max_width > 0.0 {
            self.max_content_width = Some(max_width);
        }
        self
    }

    /// 显式覆写宽/窄窗双列断点宽度。
    #[must_use]
    pub fn with_two_column_breakpoint(mut self, breakpoint: f32) -> Self {
        if breakpoint.is_finite() && breakpoint > 0.0 {
            self.two_column_breakpoint = breakpoint;
        }
        self
    }

    /// 解析当前生效的文案集。
    #[must_use]
    pub fn resolved_strings(&self) -> WelcomeStrings {
        self.strings_override
            .clone()
            .unwrap_or_else(|| WelcomeStrings::for_locale(self.locale))
    }

    /// 按布局模式解析当前生效的最大内容列宽度。
    #[must_use]
    pub fn effective_max_width(&self, layout_mode: WelcomeLayoutMode) -> f32 {
        self.max_content_width.unwrap_or(match layout_mode {
            WelcomeLayoutMode::WorkspaceTab => DEFAULT_WELCOME_MAX_WIDTH_TAB,
            WelcomeLayoutMode::StandaloneCentered => DEFAULT_WELCOME_MAX_WIDTH_STANDALONE,
        })
    }
}

/// 宿主自定义控件渲染扩展钩子契约。
///
/// 允许宿主在不修改框架源码的前提下，向开始页 Hero、引导卡片尾部自定义槽、
/// 分组扩展槽或底栏注入专属交互控件。
pub trait WelcomeRenderHooks {
    /// 向顶部 Hero 区块末尾注入宿主自定义内容。
    fn render_hero_extra(&mut self, _view: &mut ViewBuilder<'_>) {}

    /// 渲染标记为 [`WelcomeCardInteraction::CustomSlot`] 的引导卡片尾部交互控件。
    fn render_card_trailing(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _card_id: &str,
        _slot_id: &str,
    ) {
    }

    /// 渲染分组自定义扩展槽内容（对应 [`WelcomeSection::custom_slot`]）。
    fn render_section_extra(
        &mut self,
        _view: &mut ViewBuilder<'_>,
        _section_id: &str,
        _slot_id: &str,
    ) {
    }

    /// 向底部操作栏注入宿主自定义内容。
    fn render_footer_extra(&mut self, _view: &mut ViewBuilder<'_>) {}
}

/// 零样板默认扩展钩子（不追加任何自定义内容）。
#[derive(Copy, Clone, Debug, Default)]
pub struct NoopWelcomeHooks;

impl WelcomeRenderHooks for NoopWelcomeHooks {}

/// 将开始页语义徽标色系映射至 `unbound-widgets` 的 [`BadgeVariant`]。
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

/// 渲染完整的 Win11 Fluent 2 声明式开始页视图。
///
/// 布局自动根据 `view_state.layout_mode` 与 `view.viewport_rect()` 适配：
/// - [`WelcomeLayoutMode::WorkspaceTab`]：占满工作区标签页容器，按限宽居中排布；
/// - [`WelcomeLayoutMode::StandaloneCentered`]：在居中画布中以卡片容器与对称留白呈现；
/// - 视口宽度达到 `config.two_column_breakpoint` 时卡片与快捷操作以 2 列网格排布，
///   窄窗自动折叠为 1 列堆叠。
pub fn render_welcome_view(
    view: &mut ViewBuilder<'_>,
    key: u64,
    config: &WelcomeViewConfig,
    model: &WelcomePageModel,
    view_state: &WelcomeViewState,
    hooks: &mut dyn WelcomeRenderHooks,
) -> NodeId {
    let strings = config.resolved_strings();
    let viewport = view.viewport_rect();
    let columns = resolve_welcome_columns(viewport.size.x, config.two_column_breakpoint);
    let is_narrow = columns == 1;
    let max_width = config.effective_max_width(view_state.layout_mode);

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
            scroll_desc.min_width = Dim::px(0.0);
            scroll_desc.min_height = Dim::px(0.0);

            root.scroll_view_with_persistence(
                view_state.content_scroll.id,
                scroll_desc,
                true,
                view_state.content_scroll.persistence.clone(),
                |scroll| {
                    let mut center_desc = RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .align(Align::Center);
                    if view_state.layout_mode == WelcomeLayoutMode::StandaloneCentered {
                        center_desc = center_desc.justify(Justify::Center);
                        center_desc.min_height = Dim::px((viewport.size.y - pad_y * 2.0).max(0.0));
                    }
                    center_desc.flex_shrink = 0.0;

                    scroll.container(mix_key(key, 0x5745_c000), center_desc, |center| {
                        let content_key = mix_key(key, 0x5745_c001);
                        let mut surface_desc = RawNodeDesc::container()
                            .column()
                            .width(Dim::percent(100.0))
                            .gap(if is_narrow { 16.0 } else { 20.0 });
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
                            render_hero(col, key, model, &strings, is_narrow, hooks);
                            render_sections(
                                col, key, model, view_state, &strings, columns, is_narrow, hooks,
                            );
                            render_quick_actions(col, key, model, &strings, columns);
                            render_footer(col, key, model, &strings, is_narrow, hooks);
                        });
                    });
                },
            );
        });
    });
    root_node
}

/// 渲染顶部品牌 Hero 区块。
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
                                    .variant(BadgeVariant::Primary),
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

/// 渲染全部功能引导分组与响应式卡片网格。
#[expect(
    clippy::too_many_arguments,
    reason = "declarative renderer passes layout context explicitly without extra wrapper struct"
)]
fn render_sections(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    view_state: &WelcomeViewState,
    strings: &WelcomeStrings,
    columns: usize,
    is_narrow: bool,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    if model.sections.is_empty() {
        return;
    }

    let sections_key = mix_key(root_key, 0x5745_2000);
    let mut sections_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(if is_narrow { 14.0 } else { 18.0 });
    sections_desc.flex_shrink = 0.0;
    sections_desc.min_width = Dim::px(0.0);

    col.landmark_scope(ScopeId::from_raw(mix_key(sections_key, 0x00f6)), |col| {
        col.declare_semantic(
            sections_key,
            Role::Region,
            strings.sections_landmark_label.as_ref(),
        );
        col.container(sections_key, sections_desc, |list| {
            for (section_idx, section) in model.sections.iter().enumerate() {
                render_section(
                    list,
                    root_key,
                    section_idx,
                    section,
                    view_state,
                    strings,
                    columns,
                    hooks,
                );
            }
        });
    });
}

/// 渲染单个引导分组及其卡片行。
#[expect(
    clippy::too_many_arguments,
    reason = "declarative section renderer passes index, state, and render hooks explicitly"
)]
fn render_section(
    list: &mut ViewBuilder<'_>,
    root_key: u64,
    section_idx: usize,
    section: &WelcomeSection,
    view_state: &WelcomeViewState,
    strings: &WelcomeStrings,
    columns: usize,
    hooks: &mut dyn WelcomeRenderHooks,
) {
    let sec_key = mix_key(root_key, 0x5745_2100 + section_idx as u64);
    let expanded = !section.collapsible || view_state.is_section_expanded(&section.id);

    let mut sec_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(10.0);
    sec_desc.flex_shrink = 0.0;
    sec_desc.min_width = Dim::px(0.0);

    list.container(sec_key, sec_desc, |sec| {
        // 分组标题行（可折叠分组渲染为可键盘激活按钮，普通分组渲染静态标题）。
        if section.collapsible {
            let toggle_key = WelcomeActionDecoder::section_toggle_key(section_idx);
            let indicator = if expanded { "▾" } else { "▸" };
            let label = format!("{indicator} {}", section.title);
            let hint = if expanded {
                strings.collapse_section_label.as_ref()
            } else {
                strings.expand_section_label.as_ref()
            };
            sec.unscoped(|ui| {
                ui.button(
                    toggle_key,
                    ButtonDesc::new(Rect::ZERO, label)
                        .with_variant(ButtonVariant::Subtle)
                        .left_align()
                        .with_accessible_name(format!("{}: {hint}", section.title)),
                );
            });
        } else {
            sec.text_primary(
                mix_key(sec_key, 0x01),
                &section.title,
                typography::font_size::TITLE,
                typography::weight::SEMIBOLD,
            );
        }

        if let Some(desc) = &section.description {
            if !desc.is_empty() {
                sec.text_muted_wrap(
                    mix_key(sec_key, 0x02),
                    desc,
                    TextStyle::sized(typography::font_size::CAPTION),
                );
            }
        }

        if expanded {
            let chunk_size = columns.max(1);
            for (row_idx, chunk) in section.cards.chunks(chunk_size).enumerate() {
                let row_key = mix_key(sec_key, 0x100 + row_idx as u64);
                let mut row_desc = RawNodeDesc::container()
                    .row()
                    .width(Dim::percent(100.0))
                    .gap(12.0);
                row_desc.flex_shrink = 0.0;
                row_desc.min_width = Dim::px(0.0);

                sec.container(row_key, row_desc, |row| {
                    for (offset, card) in chunk.iter().enumerate() {
                        let card_idx = row_idx * chunk_size + offset;
                        render_card(row, root_key, section_idx, card_idx, card, strings, hooks);
                    }
                    // 双列末行仅剩 1 张卡片时补充等宽占位列，维持整齐双列栅格几何。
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
                hooks.render_section_extra(sec, &section.id, slot_id);
            }
        }
    });
}

/// 渲染单张引导卡片及其尾部交互控件或自定义插槽。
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
        .padding(Edges::all(14.0))
        .gap(12.0)
        .radius(CornerRole::Card.base_radius())
        .fill_token(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0);
    card_desc.flex_grow = 1.0;
    card_desc.flex_basis = Dim::px(0.0);
    card_desc.min_width = Dim::px(0.0);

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
                        ui.button(action_key, desc);
                    });
                }
                WelcomeCardInteraction::Toggle { enabled } => {
                    let toggle_key = WelcomeActionDecoder::card_toggle_key(section_idx, card_idx);
                    let desc = SwitchDesc::new(Rect::ZERO, card.title.clone())
                        .with_on(*enabled)
                        .with_state_labels(strings.toggle_on.as_ref(), strings.toggle_off.as_ref());
                    trailing.unscoped(|ui| {
                        ui.switch(toggle_key, desc);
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

/// 渲染快捷操作瓷贴组。
fn render_quick_actions(
    col: &mut ViewBuilder<'_>,
    root_key: u64,
    model: &WelcomePageModel,
    strings: &WelcomeStrings,
    columns: usize,
) {
    if model.quick_actions.is_empty() {
        return;
    }

    let qa_key = mix_key(root_key, 0x5745_4000);
    let mut qa_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .gap(10.0);
    qa_desc.flex_shrink = 0.0;
    qa_desc.min_width = Dim::px(0.0);

    col.container(qa_key, qa_desc, |qa| {
        let heading = model
            .quick_actions_title
            .as_deref()
            .unwrap_or(strings.quick_actions_title.as_ref());
        qa.text_primary(
            mix_key(qa_key, 0x01),
            heading,
            typography::font_size::TITLE,
            typography::weight::SEMIBOLD,
        );

        let chunk_size = columns.max(1);
        for (row_idx, chunk) in model.quick_actions.chunks(chunk_size).enumerate() {
            let row_key = mix_key(qa_key, 0x100 + row_idx as u64);
            let mut row_desc = RawNodeDesc::container()
                .row()
                .width(Dim::percent(100.0))
                .gap(10.0);
            row_desc.flex_shrink = 0.0;
            row_desc.min_width = Dim::px(0.0);

            qa.container(row_key, row_desc, |row| {
                for (offset, action) in chunk.iter().enumerate() {
                    let action_idx = row_idx * chunk_size + offset;
                    render_quick_action_tile(row, qa_key, action_idx, action);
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
    });
}

/// 渲染单个快捷操作瓷贴。
fn render_quick_action_tile(
    row: &mut ViewBuilder<'_>,
    qa_key: u64,
    action_idx: usize,
    action: &WelcomeQuickAction,
) {
    let tile_wrap_key = mix_key(qa_key, 0x200 + action_idx as u64);
    let mut tile_wrap = RawNodeDesc::container().row().align(Align::Center).gap(8.0);
    tile_wrap.flex_grow = 1.0;
    tile_wrap.flex_basis = Dim::px(0.0);
    tile_wrap.min_width = Dim::px(0.0);

    row.container(tile_wrap_key, tile_wrap, |slot| {
        if let Some(icon) = action.icon {
            slot.shell_icon(
                mix_key(tile_wrap_key, 0x01),
                ShellIconDesc::new(icon).size(16.0),
            );
        }
        let label = match &action.subtitle {
            Some(sub) if !sub.is_empty() => format!("{} — {sub}", action.title),
            _ => action.title.clone(),
        };
        let desc = ButtonDesc::new(Rect::ZERO, label)
            .with_variant(ButtonVariant::Secondary)
            .left_align()
            .with_accessible_name(action.title.clone());
        let action_key = WelcomeActionDecoder::quick_action_key(action_idx);
        slot.unscoped(|ui| {
            ui.button(action_key, desc);
        });
    });
}

/// 渲染底部操作栏（「启动时显示」勾选框、扩展钩子及主/次/关闭操作按钮）。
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

/// 供宿主显式检查的默认图标辅助（便于保持 `FluentIcon` 与视图层零耦合）。
#[allow(dead_code)]
const fn _assert_fluent_icon_available(_: FluentIcon) {}
