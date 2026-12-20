//! 路径选择器与全局拖拽引导交互演示页（`PageId::PathPicker`，#2148 / ADR-0143）。
//! lang-allow: bilingual path picker showcase page labels; Chinese is the zh-CN half
//!
//! 基于真实 `AppRuntime` 与 `ViewBuilder` 声明式管线演示：
//! - 目录选择、指定扩展名文件选择、保存文件选择与允许相对路径对比；
//! - 零磁盘 I/O 静态路径校验（绝对路径结构、不完整盘符、不完整 UNC、文件末尾分隔符、扩展名白名单）
//!   与 `0×0px` 零布局抖动的聚焦错误浮层气泡；
//! - 应用内可拖拽虚拟文件夹/文件芯片触发 `begin_data_drag` → `PathPicker` / `FileDrop` 阶段 1 `Standby`
//!   语义过滤变样引导 / 扩展名不符静默 / 悬停 `HoverReject` / 松手经 `DragGuardSession` 投放回填闭环。

use unbound_abi::{Align, Dim, Edges, NodeFlags, Position, RawNodeDesc};
use unbound_app::{AppContext, Locale, ScrollViewConfig, ViewBuilder};
use unbound_icons::FluentIcon;
use unbound_math::{Rect, Vec2};
use unbound_text::TextStyle;
use unbound_theme::{CornerRole, Token, typography};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, FileDropDesc, PathPickerDesc, ScrollPersistence,
    SwitchDesc,
};
use unbound_workspace::{DragPathEntry, DragPayloadSummary};

use crate::pages::{ExampleDef, PageInfo};
use crate::state::GalleryState;

/// 路径选择器页面顶层绝对定位宿主键。
const PATH_PICKER_PAGE_HOST_KEY: u64 = 0x5348_5050_0001;
/// 页面纵向滚动视图键。
const PATH_PICKER_SCROLL_KEY: u64 = 0x5348_5050_0002;

/// 目录模式 `PathPicker` 根键（默认要求绝对路径）。
pub const KEY_PP_DIRECTORY: u64 = 0x5348_5050_1001;
/// 图片文件模式 `PathPicker` 根键（扩展名白名单 `.png` / `.jpg` / `.webp`）。
pub const KEY_PP_IMAGE_FILE: u64 = 0x5348_5050_1002;
/// 保存文件模式 `PathPicker` 根键（扩展名白名单 `.json`）。
pub const KEY_PP_SAVE_JSON: u64 = 0x5348_5050_1003;
/// 相对路径对比模式 `PathPicker` 根键（可切换 `.with_allow_relative(bool)`）。
pub const KEY_PP_RELATIVE_COMPARE: u64 = 0x5348_5050_1004;
/// 同台联动的 `FileDrop` 多文件投放区键。
pub const KEY_PP_FILE_DROP: u64 = 0x5348_5050_1005;

/// 虚拟拖拽源芯片：目录 `references/`。
pub const KEY_DRAG_CHIP_FOLDER: u64 = 0x5348_5050_2001;
/// 虚拟拖拽源芯片：图片文件 `hero.png`。
pub const KEY_DRAG_CHIP_PNG: u64 = 0x5348_5050_2002;
/// 虚拟拖拽源芯片：JSON 文件 `config.json`。
pub const KEY_DRAG_CHIP_JSON: u64 = 0x5348_5050_2003;
/// 虚拟拖拽源芯片：不匹配白名单的文本文件 `notes.txt`。
pub const KEY_DRAG_CHIP_TXT: u64 = 0x5348_5050_2004;
/// 虚拟拖拽源芯片：多选条目（2 项，测试 `PathPicker` 静默与悬停 `MultipleItems` 拒收）。
pub const KEY_DRAG_CHIP_MULTI: u64 = 0x5348_5050_2005;

/// 交互开关：切换对比框的 `.with_allow_relative(bool)`。
pub const KEY_BTN_TOGGLE_RELATIVE: u64 = 0x5348_5050_3001;
/// 交互开关：切换内联辅助文本槽位（关闭时展示聚焦/悬停零抖动错误浮层气泡）。
pub const KEY_BTN_TOGGLE_HELPER: u64 = 0x5348_5050_3002;
/// 校验样本按钮：填入裸乱码 `"asdfgh"`。
pub const KEY_BTN_SAMPLE_GARBAGE: u64 = 0x5348_5050_3003;
/// 校验样本按钮：填入不完整盘符 `"Z:broken"`。
pub const KEY_BTN_SAMPLE_DRIVE: u64 = 0x5348_5050_3004;
/// 校验样本按钮：填入不完整 UNC `"\\server"`。
pub const KEY_BTN_SAMPLE_UNC: u64 = 0x5348_5050_3005;
/// 校验样本按钮：向图片框填入不匹配扩展名 `"/workspace/assets/notes.txt"`。
pub const KEY_BTN_SAMPLE_BAD_EXT: u64 = 0x5348_5050_3006;
/// 校验样本按钮：恢复全部有效路径。
pub const KEY_BTN_RESET_VALID: u64 = 0x5348_5050_3007;

/// 静态页面元数据。
pub const PATH_PICKER_INFO: PageInfo = PageInfo {
    title: "Path picker & drag guidance",
    short: "Path picker",
    description: "Zero-I/O static path validation with zero-shift focused error bubbles, plus single-source GlobalDragState standby guidance and DragGuardSession-protected in-app drop delivery.",
    crates: &["unbound-workspace", "unbound-widgets", "unbound-app"],
    keywords: "path picker file folder drop drag global drag state validation relative absolute extension standby hover reject",
};

/// 路径选择器页面由 `ViewBuilder` 声明式渲染，不使用旧版静态画布卡片数组。
pub const PATH_PICKER_EXAMPLES: &[ExampleDef] = &[];

/// 路径选择器与全局拖拽演示页的持久化交互状态。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPickerDemoState {
    /// 目录选择器当前路径（默认绝对路径）。
    pub dir_path: String,
    /// 图片文件选择器当前路径（`.png` / `.jpg` / `.webp`）。
    pub image_file_path: String,
    /// 保存文件选择器当前路径（`.json`）。
    pub save_json_path: String,
    /// 相对路径对比选择器当前路径。
    pub relative_path: String,
    /// 对比选择器是否启用 `.with_allow_relative(true)`。
    pub allow_relative_compare: bool,
    /// 是否显示内联辅助文本槽位（关闭时走聚焦/悬停 `POINTER_THROUGH` 错误气泡）。
    pub show_helper_slot: bool,
    /// 当前正在应用内拖拽的虚拟芯片键。
    pub active_drag_chip: Option<u64>,
    /// 最近一次交互摘要（英文，展示于状态条）。
    pub last_event_summary: String,
}

impl Default for PathPickerDemoState {
    fn default() -> Self {
        Self {
            dir_path: "/workspace/assets/library".to_owned(),
            image_file_path: "/workspace/assets/hero.png".to_owned(),
            save_json_path: "/workspace/export/manifest.json".to_owned(),
            relative_path: "./assets/textures".to_owned(),
            allow_relative_compare: true,
            show_helper_slot: false,
            active_drag_chip: None,
            last_event_summary:
                "Ready: drag any virtual chip below or inject an invalid path sample.".to_owned(),
        }
    }
}

/// 判断节点键是否属于虚拟拖拽源芯片。
#[must_use]
pub const fn is_drag_chip_key(node: u64) -> bool {
    matches!(
        node,
        KEY_DRAG_CHIP_FOLDER
            | KEY_DRAG_CHIP_PNG
            | KEY_DRAG_CHIP_JSON
            | KEY_DRAG_CHIP_TXT
            | KEY_DRAG_CHIP_MULTI
    )
}

/// 根据虚拟拖拽源芯片键构造零磁盘 I/O 的 [`DragPayloadSummary`]。
#[must_use]
pub fn payload_for_drag_chip(node: u64) -> Option<DragPayloadSummary> {
    match node {
        KEY_DRAG_CHIP_FOLDER => Some(
            DragPayloadSummary::from_directory("/workspace/assets/references")
                .with_primary_label("references/"),
        ),
        KEY_DRAG_CHIP_PNG => Some(
            DragPayloadSummary::from_files([DragPathEntry::file("/workspace/assets/hero.png")])
                .with_primary_label("hero.png"),
        ),
        KEY_DRAG_CHIP_JSON => Some(
            DragPayloadSummary::from_files([DragPathEntry::file("/workspace/export/config.json")])
                .with_primary_label("config.json"),
        ),
        KEY_DRAG_CHIP_TXT => Some(
            DragPayloadSummary::from_files([DragPathEntry::file("/workspace/docs/notes.txt")])
                .with_primary_label("notes.txt"),
        ),
        KEY_DRAG_CHIP_MULTI => Some(
            DragPayloadSummary::from_files([
                DragPathEntry::file("/workspace/assets/a.png"),
                DragPathEntry::file("/workspace/assets/b.png"),
            ])
            .with_primary_label("2 items"),
        ),
        _ => None,
    }
}

/// 按当前语言返回双语文案。
const fn tr(locale: Locale, en: &'static str, zh: &'static str) -> &'static str {
    if locale.is_zh() { zh } else { en }
}

/// 构造统一的标准卡片容器布局描述（严守 `ADR-0126` 令牌与 `8px` 圆角）。
fn card_container() -> RawNodeDesc {
    RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .padding(Edges::all(16.0))
        .gap(12.0)
        .fill(u32::from(Token::CARD_BG.raw()))
        .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
        .radius(CornerRole::Card.base_radius())
}

/// 声明式渲染完整 `PathPicker` 校验与全局拖拽引导交互演示页。
pub fn render_path_picker_page(
    view: &mut ViewBuilder<'_>,
    content_rect: Rect,
    state: &GalleryState,
) {
    let locale = state.locale;
    let demo = &state.path_picker_demo;
    let drag_state = view.global_drag_state().clone();

    let mut host_desc = RawNodeDesc::container()
        .column()
        .width(Dim::px(content_rect.size.x.max(0.0)))
        .height(Dim::px(content_rect.size.y.max(0.0)));
    host_desc.position = Position::Absolute as u8;
    host_desc.inset = Edges {
        left: content_rect.origin.x,
        top: content_rect.origin.y,
        right: 0.0,
        bottom: 0.0,
    };

    let mut scroll_desc = RawNodeDesc::container()
        .column()
        .width(Dim::percent(100.0))
        .height(Dim::percent(100.0))
        .padding(Edges::xy(24.0, 20.0))
        .gap(16.0)
        .flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
    scroll_desc.flex_shrink = 0.0;

    view.container(PATH_PICKER_PAGE_HOST_KEY, host_desc, |host| {
        host.scroll_view(
            PATH_PICKER_SCROLL_KEY,
            ScrollViewConfig::vertical()
                .layout(scroll_desc)
                .persistence(ScrollPersistence::Ephemeral),
            |page| {
                // 顶部标题与当前全局拖拽状态摘要。
                page.container(
                    0x5348_5050_4001,
                    RawNodeDesc::container()
                        .column()
                        .width(Dim::percent(100.0))
                        .gap(6.0),
                    |header| {
                        header.text_primary(
                            0x5348_5050_4002,
                            tr(
                                locale,
                                "PathPicker Validation & Global Drag Guidance",
                                "PathPicker 路径校验与全局拖拽引导",
                            ),
                            typography::font_size::TITLE,
                            typography::weight::SEMIBOLD,
                        );
                        header.text_muted_wrap(
                            0x5348_5050_4003,
                            tr(
                                locale,
                                "Type invalid paths to inspect zero-shift focused error bubbles, or drag the virtual chips below to test Stage 1 Standby filtering, HoverReject, and DragGuardSession release commits.",
                                "在下方输入框键入非法路径可实时观察零抖动聚焦错误气泡，或拖起虚拟文件夹/文件芯片体验阶段 1 Standby 语义过滤、悬停拒收与 DragGuardSession 安全投放回填。",
                            ),
                            TextStyle::sized(typography::font_size::BODY),
                        );
                    },
                );

                // 状态遥测条：展示 GlobalDragState 代数、阶段与最近交互事件。
                let drag_banner = if drag_state.is_active() {
                    let label = drag_state
                        .payload
                        .as_ref()
                        .and_then(|p| p.primary_label.as_deref())
                        .unwrap_or("payload");
                    format!(
                        "GlobalDragState: active · gen={} · phase={:?} · payload={}",
                        drag_state.generation, drag_state.guard_phase, label
                    )
                } else {
                    format!(
                        "GlobalDragState: idle · gen={} · {}",
                        drag_state.generation, demo.last_event_summary
                    )
                };
                page.container(
                    0x5348_5050_4010,
                    RawNodeDesc::container()
                        .row()
                        .width(Dim::percent(100.0))
                        .padding(Edges::xy(12.0, 10.0))
                        .fill(u32::from(Token::SURFACE_SUNKEN.raw()))
                        .border(u32::from(Token::CARD_BORDER.raw()), 1.0)
                        .radius(4.0)
                        .align(Align::Center),
                    |bar| {
                        bar.text_accent(
                            0x5348_5050_4011,
                            drag_banner,
                            typography::font_size::CAPTION,
                            typography::weight::SEMIBOLD,
                        );
                    },
                );

                // 卡片 1：应用内拖拽源芯片区（驱动 begin_data_drag / update_data_drag / end_data_drag）。
                page.container(0x5348_5050_4100, card_container(), |card| {
                    card.text_primary(
                        0x5348_5050_4101,
                        tr(
                            locale,
                            "1. In-App Drag Source Chips (Press & Drag to Targets Below)",
                            "1. 应用内拖拽源芯片（按下并拖向下方目标）",
                        ),
                        typography::font_size::BODY_STRONG,
                        typography::weight::SEMIBOLD,
                    );
                    card.text_muted_wrap(
                        0x5348_5050_4102,
                        tr(
                            locale,
                            "Compatible targets light up Standby on the first drag frame; incompatible targets stay silent until hovered (HoverReject). Quick flicks (<220ms) or releasing near origin are safely cancelled by DragGuardSession.",
                            "起拖首帧兼容目标立即亮起 Standby 引导态，不兼容目标保持静默直至悬停才显示 HoverReject；小于 220ms 的快甩或回原点松手由 DragGuardSession 安全拦截。",
                        ),
                        TextStyle::sized(typography::font_size::CAPTION),
                    );
                    card.container(
                        0x5348_5050_4103,
                        RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .gap(8.0)
                            .flags(NodeFlags::WRAP)
                            .align(Align::Center),
                        |row| {
                            let chips: &[(u64, &str, FluentIcon)] = &[
                                (KEY_DRAG_CHIP_FOLDER, "references/ (Folder)", FluentIcon::Folder),
                                (KEY_DRAG_CHIP_PNG, "hero.png (Image)", FluentIcon::Image),
                                (KEY_DRAG_CHIP_JSON, "config.json (JSON)", FluentIcon::Code),
                                (KEY_DRAG_CHIP_TXT, "notes.txt (Unsupported)", FluentIcon::Edit),
                                (KEY_DRAG_CHIP_MULTI, "2 items (Multi-file)", FluentIcon::Layers),
                            ];
                            for &(chip_key, label, icon) in chips {
                                let variant = if demo.active_drag_chip == Some(chip_key) {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                };
                                row.button(
                                    chip_key,
                                    ButtonDesc::new(Rect::ZERO, label)
                                        .with_variant(variant)
                                        .with_size(ButtonSize::Sm)
                                        .with_shell_icon(icon),
                                );
                            }
                        },
                    );
                });

                // 卡片 2：静态校验样本注入与对比模式开关。
                page.container(0x5348_5050_4200, card_container(), |card| {
                    card.text_primary(
                        0x5348_5050_4201,
                        tr(
                            locale,
                            "2. Static Validation Controls & Error Bubble Samples",
                            "2. 静态路径校验控制与非法样本注入",
                        ),
                        typography::font_size::BODY_STRONG,
                        typography::weight::SEMIBOLD,
                    );
                    card.container(
                        0x5348_5050_4202,
                        RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .gap(16.0)
                            .flags(NodeFlags::WRAP)
                            .align(Align::Center),
                        |toggles| {
                            toggles.container(
                                0x5348_5050_4203,
                                RawNodeDesc::container()
                                    .row()
                                    .gap(8.0)
                                    .align(Align::Center),
                                |item| {
                                    item.switch(
                                        KEY_BTN_TOGGLE_RELATIVE,
                                        SwitchDesc::new(
                                            Rect::ZERO,
                                            tr(
                                                locale,
                                                "Allow relative path (comparison picker)",
                                                "允许相对路径（对比框）",
                                            ),
                                        )
                                        .with_on(demo.allow_relative_compare),
                                    );
                                },
                            );
                            toggles.container(
                                0x5348_5050_4205,
                                RawNodeDesc::container()
                                    .row()
                                    .gap(8.0)
                                    .align(Align::Center),
                                |item| {
                                    item.switch(
                                        KEY_BTN_TOGGLE_HELPER,
                                        SwitchDesc::new(
                                            Rect::ZERO,
                                            tr(
                                                locale,
                                                "Reserve inline helper slot (off = focused error bubble)",
                                                "预留内联辅助槽（关 = 聚焦错误气泡）",
                                            ),
                                        )
                                        .with_on(demo.show_helper_slot),
                                    );
                                },
                            );
                        },
                    );
                    card.container(
                        0x5348_5050_4210,
                        RawNodeDesc::container()
                            .row()
                            .width(Dim::percent(100.0))
                            .gap(8.0)
                            .flags(NodeFlags::WRAP)
                            .align(Align::Center),
                        |samples| {
                            let buttons: &[(u64, &str, FluentIcon)] = &[
                                (KEY_BTN_SAMPLE_GARBAGE, "Inject \"asdfgh\"", FluentIcon::Error),
                                (KEY_BTN_SAMPLE_DRIVE, "Inject \"Z:broken\"", FluentIcon::Warning),
                                (KEY_BTN_SAMPLE_UNC, "Inject \"\\\\server\"", FluentIcon::Warning),
                                (
                                    KEY_BTN_SAMPLE_BAD_EXT,
                                    "Inject notes.txt -> Image",
                                    FluentIcon::Error,
                                ),
                                (KEY_BTN_RESET_VALID, "Reset Valid Paths", FluentIcon::Refresh),
                            ];
                            for &(btn_key, label, icon) in buttons {
                                samples.button(
                                    btn_key,
                                    ButtonDesc::new(Rect::ZERO, label)
                                        .with_variant(ButtonVariant::Subtle)
                                        .with_size(ButtonSize::Sm)
                                        .with_shell_icon(icon),
                                );
                            }
                        },
                    );
                });

                // 卡片 3：四个不同约束的真实 PathPicker 控件。
                page.container(0x5348_5050_4300, card_container(), |card| {
                    card.text_primary(
                        0x5348_5050_4301,
                        tr(
                            locale,
                            "3. PathPicker Targets (Mode, Extension Filter & Relative Comparison)",
                            "3. PathPicker 目标组（目录 / 扩展名白名单 / 保存 / 相对路径对比）",
                        ),
                        typography::font_size::BODY_STRONG,
                        typography::weight::SEMIBOLD,
                    );

                    // 3a. 目录选择（默认 require_absolute = true）
                    card.text_muted(
                        0x5348_5050_4310,
                        tr(
                            locale,
                            "Directory mode (require_absolute = true · accepts Folder only)",
                            "目录模式（默认绝对路径 · 仅接收单个文件夹）",
                        ),
                        typography::font_size::CAPTION,
                    );
                    let mut dir_desc =
                        PathPickerDesc::directory(demo.dir_path.clone()).with_description(tr(
                            locale,
                            "Asset library directory",
                            "目标资产库目录",
                        ));
                    if demo.show_helper_slot {
                        dir_desc = dir_desc.with_helper_text(tr(
                            locale,
                            "Absolute folder path required",
                            "需填写绝对目录路径",
                        ));
                    }
                    card.path_picker(KEY_PP_DIRECTORY, dir_desc);

                    // 3b. 指定扩展名文件选择（.png / .jpg / .webp）
                    card.text_muted(
                        0x5348_5050_4320,
                        tr(
                            locale,
                            "File mode (.png, .jpg, .webp · silent on folders or .txt)",
                            "文件模式（.png / .jpg / .webp · 拖入目录或 .txt 阶段 1 静默）",
                        ),
                        typography::font_size::CAPTION,
                    );
                    let mut img_desc = PathPickerDesc::file(demo.image_file_path.clone())
                        .with_accept_extensions([".png", ".jpg", ".webp"])
                        .with_description(tr(locale, "Hero cover image", "封面图片文件"));
                    if demo.show_helper_slot {
                        img_desc = img_desc.with_helper_text(tr(
                            locale,
                            "Allowed extensions: .png, .jpg, .webp",
                            "允许扩展名：.png、.jpg、.webp",
                        ));
                    }
                    card.path_picker(KEY_PP_IMAGE_FILE, img_desc);

                    // 3c. 保存文件模式（.json）
                    card.text_muted(
                        0x5348_5050_4330,
                        tr(
                            locale,
                            "SaveFile mode (.json · rejects trailing separator)",
                            "保存文件模式（.json · 拒绝末尾路径分隔符）",
                        ),
                        typography::font_size::CAPTION,
                    );
                    let mut save_desc = PathPickerDesc::save_file(demo.save_json_path.clone())
                        .with_accept_extensions([".json"])
                        .with_description(tr(locale, "Export manifest target", "导出清单目标路径"));
                    if demo.show_helper_slot {
                        save_desc = save_desc.with_helper_text(tr(
                            locale,
                            "Target .json export path",
                            "目标 .json 导出路径",
                        ));
                    }
                    card.path_picker(KEY_PP_SAVE_JSON, save_desc);

                    // 3d. 允许相对路径对比框
                    card.text_muted(
                        0x5348_5050_4340,
                        if demo.allow_relative_compare {
                            tr(
                                locale,
                                "Relative comparison (with_allow_relative(true) · accepts ./assets/textures)",
                                "相对路径对比（已开启 allow_relative · 允许 ./assets/textures）",
                            )
                        } else {
                            tr(
                                locale,
                                "Relative comparison (require_absolute = true · rejects ./assets/textures)",
                                "相对路径对比（已关闭 allow_relative · 拦截 ./assets/textures）",
                            )
                        },
                        typography::font_size::CAPTION,
                    );
                    let mut rel_desc = PathPickerDesc::directory(demo.relative_path.clone())
                        .with_allow_relative(demo.allow_relative_compare)
                        .with_description(tr(
                            locale,
                            "Relative texture directory",
                            "相对贴图目录对比",
                        ));
                    if demo.show_helper_slot {
                        rel_desc = rel_desc.with_helper_text(tr(
                            locale,
                            "Toggle switch above to compare relative vs absolute validation",
                            "切换上方开关对比相对路径与绝对路径校验",
                        ));
                    }
                    card.path_picker(KEY_PP_RELATIVE_COMPARE, rel_desc);
                });

                // 卡片 4：同台联动的多文件 `FileDrop` 投放区（对比多选载荷在 PathPicker 静默、FileDrop 亮起）。
                page.container(0x5348_5050_4400, card_container(), |card| {
                    card.text_primary(
                        0x5348_5050_4401,
                        tr(
                            locale,
                            "4. Multi-Item FileDrop Target (GlobalDragState Parity)",
                            "4. 多项 FileDrop 投放区（与 PathPicker 联动对比）",
                        ),
                        typography::font_size::BODY_STRONG,
                        typography::weight::SEMIBOLD,
                    );
                    card.text_muted_wrap(
                        0x5348_5050_4402,
                        tr(
                            locale,
                            "Dragging '2 items (Multi-file)' keeps all single-path PathPickers silent while lighting up this multi-file FileDrop immediately.",
                            "拖起「2 items (Multi-file)」时，上方所有单路径 PathPicker 保持静默，而下方支持多选的 FileDrop 立即亮起 Standby。",
                        ),
                        TextStyle::sized(typography::font_size::CAPTION),
                    );
                    let mut fd = FileDropDesc::new(Rect::new(0.0, 0.0, 420.0, 76.0));
                    fd.accept_multiple = true;
                    fd.hint = tr(
                        locale,
                        "Drop single or multiple files/folders here",
                        "拖拽单个或多个文件/文件夹至此",
                    )
                    .to_owned();
                    card.file_drop(KEY_PP_FILE_DROP, fd);
                });
            },
        );
    });
}

/// 处理 `PageId::PathPicker` 页面按钮与开关点击，返回是否已消费。
pub fn handle_path_picker_click(node: u64, state: &mut GalleryState, ctx: &mut AppContext) -> bool {
    match node {
        KEY_BTN_TOGGLE_RELATIVE => {
            state.path_picker_demo.allow_relative_compare =
                !state.path_picker_demo.allow_relative_compare;
            state.path_picker_demo.last_event_summary = format!(
                "Relative comparison mode: allow_relative={}",
                state.path_picker_demo.allow_relative_compare
            );
            state.bump();
            true
        }
        KEY_BTN_TOGGLE_HELPER => {
            state.path_picker_demo.show_helper_slot = !state.path_picker_demo.show_helper_slot;
            state.path_picker_demo.last_event_summary = if state.path_picker_demo.show_helper_slot {
                "Helper slot reserved (inline error display)".to_owned()
            } else {
                "Helper slot hidden (zero-shift focused error bubble active)".to_owned()
            };
            state.bump();
            true
        }
        KEY_BTN_SAMPLE_GARBAGE => {
            state.path_picker_demo.dir_path = "asdfgh".to_owned();
            ctx.set_path_picker_value(KEY_PP_DIRECTORY, "asdfgh");
            state.path_picker_demo.last_event_summary =
                "Injected bare gibberish \"asdfgh\" into Directory PathPicker.".to_owned();
            state.bump();
            true
        }
        KEY_BTN_SAMPLE_DRIVE => {
            state.path_picker_demo.dir_path = "Z:broken".to_owned();
            ctx.set_path_picker_value(KEY_PP_DIRECTORY, "Z:broken");
            state.path_picker_demo.last_event_summary =
                "Injected incomplete drive \"Z:broken\" into Directory PathPicker.".to_owned();
            state.bump();
            true
        }
        KEY_BTN_SAMPLE_UNC => {
            state.path_picker_demo.dir_path = "\\\\server".to_owned();
            ctx.set_path_picker_value(KEY_PP_DIRECTORY, "\\\\server");
            state.path_picker_demo.last_event_summary =
                "Injected incomplete UNC \"\\\\server\" into Directory PathPicker.".to_owned();
            state.bump();
            true
        }
        KEY_BTN_SAMPLE_BAD_EXT => {
            state.path_picker_demo.image_file_path = "/workspace/assets/notes.txt".to_owned();
            ctx.set_path_picker_value(KEY_PP_IMAGE_FILE, "/workspace/assets/notes.txt");
            state.path_picker_demo.last_event_summary =
                "Injected unsupported .txt into Image File PathPicker.".to_owned();
            state.bump();
            true
        }
        KEY_BTN_RESET_VALID => {
            let defaults = PathPickerDemoState::default();
            state.path_picker_demo.dir_path = defaults.dir_path.clone();
            state.path_picker_demo.image_file_path = defaults.image_file_path.clone();
            state.path_picker_demo.save_json_path = defaults.save_json_path.clone();
            state.path_picker_demo.relative_path = defaults.relative_path.clone();
            ctx.set_path_picker_value(KEY_PP_DIRECTORY, defaults.dir_path);
            ctx.set_path_picker_value(KEY_PP_IMAGE_FILE, defaults.image_file_path);
            ctx.set_path_picker_value(KEY_PP_SAVE_JSON, defaults.save_json_path);
            ctx.set_path_picker_value(KEY_PP_RELATIVE_COMPARE, defaults.relative_path);
            state.path_picker_demo.last_event_summary =
                "Reset all PathPicker fields to valid defaults.".to_owned();
            state.bump();
            true
        }
        _ => false,
    }
}

/// 当用户拖起虚拟源芯片时启动应用内数据拖拽会话（`begin_data_drag`），返回是否已消费。
pub fn handle_path_picker_drag_start(
    node: u64,
    pos: Vec2,
    state: &mut GalleryState,
    ctx: &mut AppContext,
) -> bool {
    let Some(summary) = payload_for_drag_chip(node) else {
        return false;
    };
    let label = summary
        .primary_label
        .clone()
        .unwrap_or_else(|| "item".to_owned());
    if ctx.begin_data_drag(summary).is_ok() {
        let _ = ctx.update_data_drag(None, Some(pos), None);
        state.path_picker_demo.active_drag_chip = Some(node);
        state.path_picker_demo.last_event_summary =
            format!("In-app DataDrag active: {label} (Standby guidance live)");
        state.bump();
        true
    } else {
        false
    }
}

/// 更新活跃应用内数据拖拽光标坐标，返回是否已消费。
pub fn handle_path_picker_drag_move(
    pos: Vec2,
    state: &mut GalleryState,
    ctx: &mut AppContext,
) -> bool {
    if state.path_picker_demo.active_drag_chip.is_none() {
        return false;
    }
    let _ = ctx.update_data_drag(None, Some(pos), None);
    state.bump();
    true
}

/// 松手结束活跃应用内数据拖拽（经 `AppRuntime` + `DragGuardSession` 签发 `DropCommitGrant` 后回填）。
pub fn handle_path_picker_pointer_up(
    pos: Vec2,
    state: &mut GalleryState,
    ctx: &mut AppContext,
) -> bool {
    if state.path_picker_demo.active_drag_chip.take().is_none() {
        return false;
    }
    let _ = ctx.update_data_drag(None, Some(pos), None);
    let _ = ctx.end_data_drag();
    state.path_picker_demo.last_event_summary =
        "Released in-app DataDrag (evaluated by DragGuardSession).".to_owned();
    state.bump();
    true
}

/// 取消活跃应用内数据拖拽会话（`Esc` 或窗口失焦）。
pub fn handle_path_picker_cancel(state: &mut GalleryState, ctx: &mut AppContext) -> bool {
    if state.path_picker_demo.active_drag_chip.take().is_none() {
        return false;
    }
    let _ = ctx.cancel_data_drag();
    state.path_picker_demo.last_event_summary = "Cancelled in-app DataDrag.".to_owned();
    state.bump();
    true
}

/// 将运行时的 4 个 `PathPicker` 输入文本回写至 `GalleryState::path_picker_demo`。
pub fn sync_path_picker_inputs(ctx: &AppContext, state: &mut GalleryState) -> bool {
    let mut changed = false;
    if let Some(val) = ctx.path_picker_value(KEY_PP_DIRECTORY)
        && val != state.path_picker_demo.dir_path
    {
        state.path_picker_demo.dir_path = val;
        changed = true;
    }
    if let Some(val) = ctx.path_picker_value(KEY_PP_IMAGE_FILE)
        && val != state.path_picker_demo.image_file_path
    {
        state.path_picker_demo.image_file_path = val;
        changed = true;
    }
    if let Some(val) = ctx.path_picker_value(KEY_PP_SAVE_JSON)
        && val != state.path_picker_demo.save_json_path
    {
        state.path_picker_demo.save_json_path = val;
        changed = true;
    }
    if let Some(val) = ctx.path_picker_value(KEY_PP_RELATIVE_COMPARE)
        && val != state.path_picker_demo.relative_path
    {
        state.path_picker_demo.relative_path = val;
        changed = true;
    }
    if changed {
        state.bump();
    }
    changed
}
