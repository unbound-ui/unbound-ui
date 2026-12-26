use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::TextCtx;
use crate::primitive;
use crate::surface_chrome::SurfaceChrome;
use crate::{AlignX, AlignY, ControlState, WidgetOutput};

pub const CANONICAL_PATH_ITEMS: [&str; 3] = ["Root", "Folder", "File.txt"];

pub const CANONICAL_PATH_SEPARATOR: &str = ">";

pub const CANONICAL_SEGMENTED_ITEMS: [&str; 3] = ["Day", "Week", "Month"];

pub const CANONICAL_TREE_ROOT: &str = "Root";

pub const CANONICAL_TREE_CHILD: &str = "Child";

pub const CANONICAL_ROW_ITEMS: [&str; 3] = ["Row 1", "Row 2", "Row 3"];

pub const CANONICAL_LIST_ITEMS: [&str; 3] = ["Item 1", "Item 2", "Item 3"];

pub const CANONICAL_PIPS_COUNT: usize = 5;

pub const CANONICAL_PIPS_SELECTED_INDEX: usize = 1;

pub const CANONICAL_PIP_SIZE_NORMAL: f32 = 4.0;

pub const CANONICAL_PIP_SIZE_SELECTED: f32 = 6.0;

pub const CANONICAL_PIP_SPACING: f32 = 12.0;

pub const CANONICAL_COMMAND_ITEMS: [(&str, &str); 2] = [("\u{E74E}", "Save"), ("\u{E8E5}", "Open")];

pub const CANONICAL_COMMAND_MORE_GLYPH: &str = "\u{E10C}";

pub const CANONICAL_MENU_ITEMS: [&str; 2] = ["File", "Edit"];

pub const CANONICAL_TITLE_BAR_TITLE: &str = "Document";

pub const CANONICAL_TITLE_BAR_SUBTITLE: &str = "WinUiReference";

pub const CANONICAL_TAB_ITEMS: [&str; 2] = ["Tab 1", "Tab 2"];

pub const CANONICAL_TAB_CONTENT: &str = "Content";

pub const CANONICAL_TAB_CLOSE_GLYPH: &str = "\u{E711}";

pub const CANONICAL_GRID_ITEMS: [&str; 4] = ["Item 1", "Item 2", "Item 3", "Item 4"];

pub const CANONICAL_FLIP_PAGES: [&str; 2] = ["Page 1", "Page 2"];

pub const CANONICAL_REFRESH_TEXT: &str = "Pull to refresh";

pub const CANONICAL_INFOBAR_TITLE: &str = "InfoBar";
pub const CANONICAL_INFOBAR_MESSAGE: &str = "Message";
pub const CANONICAL_INFOBAR_WIDTH: f32 = 320.0;
pub const CANONICAL_INFOBAR_HEIGHT: f32 = 48.0;
pub const CANONICAL_INFOBAR_ICON_GLYPH: &str = "\u{E946}";
pub const CANONICAL_INFOBAR_CLOSE_GLYPH: &str = "\u{E711}";

pub const CANONICAL_EXPANDER_HEADER: &str = "Expander";
pub const CANONICAL_EXPANDER_BODY: &str = "Body";
pub const CANONICAL_EXPANDER_WIDTH: f32 = 320.0;
pub const CANONICAL_EXPANDER_HEADER_HEIGHT: f32 = 48.0;
pub const CANONICAL_EXPANDER_CONTENT_HEIGHT: f32 = 51.0;
pub const CANONICAL_EXPANDER_CHEVRON_UP: &str = "\u{E70E}";
pub const CANONICAL_EXPANDER_CHEVRON_DOWN: &str = "\u{E70D}";

pub const CANONICAL_SPLIT_VIEW_PANE_TEXT: &str = "Pane";
pub const CANONICAL_SPLIT_VIEW_CONTENT_TEXT: &str = "Content";
pub const CANONICAL_SPLIT_VIEW_WIDTH: f32 = 320.0;
pub const CANONICAL_SPLIT_VIEW_HEIGHT: f32 = 120.0;
pub const CANONICAL_SPLIT_VIEW_PANE_WIDTH: f32 = 120.0;

pub const CANONICAL_TIME_PICKER_WIDTH: f32 = 200.0;
pub const CANONICAL_TIME_PICKER_HEIGHT: f32 = 32.0;
pub const CANONICAL_TIME_COLUMNS: [&str; 2] = ["13", "30"];

pub const CANONICAL_PERSON_PICTURE_INITIALS: &str = "AB";
pub const CANONICAL_PERSON_PICTURE_SIZE: f32 = 48.0;

pub const CANONICAL_FONT_ICON_GLYPH: &str = "\u{E71D}";
pub const CANONICAL_FONT_ICON_SIZE: f32 = 32.0;
pub const CANONICAL_FONT_ICON_FONT_SIZE: f32 = 24.0;

pub const CANONICAL_PIVOT_ITEMS: [&str; 2] = ["One", "Two"];
pub const CANONICAL_PIVOT_CONTENT: &str = "One";
pub const CANONICAL_PIVOT_WIDTH: f32 = 320.0;
pub const CANONICAL_PIVOT_HEIGHT: f32 = 120.0;
pub const CANONICAL_PIVOT_HEADER_HEIGHT: f32 = 48.0;

pub const CANONICAL_IMAGE_SIZE: Vec2 = Vec2::new(64.0, 64.0);

pub const CANONICAL_FLYOUT_TEXT: &str = "Flyout";
pub const CANONICAL_FLYOUT_WIDTH: f32 = 200.0;
pub const CANONICAL_FLYOUT_HEIGHT: f32 = 60.0;

pub const CANONICAL_MENU_FLYOUT_ITEMS: [&str; 2] = ["Item 1", "Item 2"];
pub const CANONICAL_MENU_FLYOUT_WIDTH: f32 = 200.0;
pub const CANONICAL_MENU_FLYOUT_ITEM_HEIGHT: f32 = 36.0;

pub const CANONICAL_APP_BAR_BUTTON_LABEL: &str = "Save";
pub const CANONICAL_APP_BAR_BUTTON_GLYPH: &str = "\u{E74E}";
pub const CANONICAL_APP_BAR_BUTTON_WIDTH: f32 = 68.0;
pub const CANONICAL_APP_BAR_BUTTON_HEIGHT: f32 = 48.0;

pub const CANONICAL_APP_BAR_TOGGLE_BUTTON_LABEL: &str = "Bold";
pub const CANONICAL_APP_BAR_TOGGLE_BUTTON_GLYPH: &str = "\u{E8DD}";
pub const CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH: f32 = 68.0;
pub const CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT: f32 = 48.0;

pub const STANDARD_FONT_SIZE: f32 = 14.0;

pub const STANDARD_TREE_ITEM_HEIGHT: f32 = 32.0;

pub const STANDARD_LIST_ITEM_HEIGHT: f32 = 40.0;

pub const STANDARD_STACK_SPACING: f32 = 8.0;

pub const STANDARD_TREE_INDENT: f32 = 40.0;

pub const STANDARD_GRID_WIDTH: f32 = 260.0;

pub const STANDARD_GRID_HEIGHT: f32 = 140.0;

pub const STANDARD_GRID_CELL_RADIUS: f32 = 6.0;

pub const STANDARD_FLIP_WIDTH: f32 = 220.0;

pub const STANDARD_FLIP_HEIGHT: f32 = 120.0;

pub const STANDARD_REFRESH_WIDTH: f32 = 260.0;

pub const STANDARD_REFRESH_HEIGHT: f32 = 160.0;

pub const STANDARD_REFRESH_INDICATOR_SIZE: f32 = 24.0;

pub const STANDARD_SCROLL_BAR_WIDTH: f32 = 16.0;

pub const STANDARD_SCROLL_BAR_HEIGHT: f32 = 160.0;

pub const STANDARD_SCROLL_BAR_TRACK_WIDTH: f32 = 8.0;

pub const STANDARD_PILL_WIDTH: f32 = 3.0;

pub const STANDARD_PILL_HEIGHT: f32 = 16.0;

pub const STANDARD_PILL_RADIUS: f32 = 1.5;

pub use crate::WINUI_DISABLED_OPACITY;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FixtureState {
    pub disabled: bool,
    pub focused: bool,
    pub focus_visible: bool,
    pub checked: bool,
    pub selected_index: usize,
}

impl FixtureState {
    #[must_use]
    pub const fn normal() -> Self {
        Self {
            disabled: false,
            focused: false,
            focus_visible: false,
            checked: false,
            selected_index: 0,
        }
    }

    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            disabled: true,
            focused: false,
            focus_visible: false,
            checked: false,
            selected_index: 0,
        }
    }

    #[must_use]
    pub const fn checked() -> Self {
        Self {
            disabled: false,
            focused: false,
            focus_visible: false,
            checked: true,
            selected_index: 0,
        }
    }

    #[must_use]
    pub const fn focused() -> Self {
        Self {
            disabled: false,
            focused: true,
            focus_visible: true,
            checked: false,
            selected_index: 0,
        }
    }

    #[must_use]
    pub const fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    #[must_use]
    pub const fn with_selected(mut self, selected_index: usize) -> Self {
        self.selected_index = selected_index;
        self
    }

    #[must_use]
    pub const fn from_control_state(control: ControlState, checked: bool) -> Self {
        Self {
            disabled: control.disabled,
            focused: control.focused,
            focus_visible: control.focus_visible,
            checked,
            selected_index: 0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct PathFixtureOutput {
    pub output: WidgetOutput,
    pub item_rects: Vec<Rect>,
    pub separator_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct TreeFixtureOutput {
    pub output: WidgetOutput,
    pub root_rect: Rect,
    pub child_rect: Rect,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct TextRowsFixtureOutput {
    pub output: WidgetOutput,
    pub row_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct ListRowsFixtureOutput {
    pub output: WidgetOutput,
    pub item_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct PipsPagerFixtureOutput {
    pub output: WidgetOutput,
    pub pip_rects: Vec<Rect>,
    pub selected_index: usize,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct CommandBarFixtureOutput {
    pub output: WidgetOutput,
    pub button_rects: Vec<Rect>,
    pub separator_rect: Option<Rect>,
    pub more_button_rect: Option<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct MenuBarFixtureOutput {
    pub output: WidgetOutput,
    pub item_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct TitleBarFixtureOutput {
    pub output: WidgetOutput,
    pub title_rect: Rect,
    pub subtitle_rect: Rect,
    pub caption_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct TabViewFixtureOutput {
    pub output: WidgetOutput,
    pub tab_rects: Vec<Rect>,
    pub content_rect: Rect,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct GridFixtureOutput {
    pub output: WidgetOutput,
    pub cell_rects: Vec<Rect>,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct FlipViewFixtureOutput {
    pub output: WidgetOutput,
    pub card_rect: Rect,
    pub prev_button_rect: Rect,
    pub next_button_rect: Rect,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct RefreshFixtureOutput {
    pub output: WidgetOutput,
    pub indicator_rect: Rect,
    pub card_rect: Rect,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct AnnotatedScrollBarFixtureOutput {
    pub output: WidgetOutput,
    pub track_rect: Rect,
    pub thumb_rect: Rect,
    pub total_size: Vec2,
}

#[derive(Clone, Debug, Default)]
pub struct InfoBarFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct ExpanderFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub header_rect: Rect,
    pub content_rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct SplitViewFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub pane_rect: Rect,
    pub content_rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct TimePickerFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct PersonPictureFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct FontIconFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct PivotFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub header_rect: Rect,
    pub content_rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct ImageFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct FlyoutFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct MenuFlyoutFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct AppBarButtonFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct AppBarToggleButtonFixtureOutput {
    pub output: WidgetOutput,
    pub total_size: Vec2,
    pub rect: Rect,
}

pub fn emit_canonical_path_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> PathFixtureOutput {
    let mut out = WidgetOutput::default();
    let mut item_rects = Vec::with_capacity(3);
    let mut separator_rects = Vec::with_capacity(2);

    let row_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        32.0
    };
    let gap = 4.0;
    let mut cur_x = rect.origin.x + 1.0;

    let sep_w = 9.0;

    for (idx, &item_text) in CANONICAL_PATH_ITEMS.iter().enumerate() {
        let is_last = idx == CANONICAL_PATH_ITEMS.len() - 1;
        let weight = 400;
        let text_color = if state.disabled && !is_last {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };

        let item_measure = text_ctx.measure_line(item_text, STANDARD_FONT_SIZE, weight);
        let item_w = item_measure.x.ceil().max(20.0);
        let item_r = Rect::new(cur_x, rect.origin.y, item_w, row_h);
        item_rects.push(item_r);

        let quads = text_ctx.shape_line_styled(
            item_text,
            item_r,
            STANDARD_FONT_SIZE,
            weight,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_color,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );

        cur_x += item_w;

        if !is_last {
            cur_x += gap;
            let sep_r = Rect::new(cur_x, rect.origin.y + 1.0, sep_w, row_h);
            separator_rects.push(sep_r);

            let sep_color = Token::TEXT_PRIMARY;

            out.icons.push(crate::IconDrawCommand::centered(
                unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::ChevronRight),
                sep_r,
                12.0,
                unbound_icons::IconRenderOptions::new(sep_color).with_z(z + 2),
            ));

            cur_x += sep_w + gap + 1.0;
        }
    }

    if state.focus_visible && !state.disabled {
        let focus_idx = if state.selected_index < item_rects.len() {
            state.selected_index
        } else {
            item_rects.len().saturating_sub(1)
        };
        if let Some(r) = item_rects.get(focus_idx) {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(*r, 2.0));
        }
    }

    let total_w = cur_x - rect.origin.x;
    PathFixtureOutput {
        output: out,
        item_rects,
        separator_rects,
        total_size: Vec2::new(total_w, row_h),
    }
}

pub fn emit_canonical_segmented_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let slot_count = CANONICAL_SEGMENTED_ITEMS.len() as f32;
    let pad = 2.0;
    let available_w = (rect.width() - pad * 2.0).max(1.0);
    let slot_w = available_w / slot_count;
    let slot_h = (rect.height() - pad * 2.0).max(1.0);

    for (idx, &text) in CANONICAL_SEGMENTED_ITEMS.iter().enumerate() {
        let slot_x = rect.origin.x + pad + idx as f32 * slot_w;
        let slot_r = Rect::new(slot_x, rect.origin.y + pad, slot_w, slot_h);
        let is_selected = idx == state.selected_index;

        if is_selected && !state.disabled {
            out.primitives
                .push(primitive::surface(slot_r, 4.0, Token::HOVER, z + 2));

            let pill = Rect::new(
                slot_r.origin.x + 3.0,
                slot_r.origin.y + (slot_h - STANDARD_PILL_HEIGHT) * 0.5,
                STANDARD_PILL_WIDTH,
                STANDARD_PILL_HEIGHT,
            );
            out.primitives.push(primitive::surface(
                pill,
                STANDARD_PILL_RADIUS,
                if state.disabled {
                    Token::CONTROL_DISABLED_THUMB
                } else {
                    Token::PRIMARY
                },
                z + 5,
            ));

            if state.focus_visible {
                out.focus_visual = Some(crate::FocusVisualSpec::standard(slot_r, 4.0));
            }
        }

        let text_color = if state.disabled {
            Token::TEXT_DISABLED
        } else if is_selected {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };

        let weight = if is_selected && !state.disabled {
            600
        } else {
            400
        };

        let quads = text_ctx.shape_line_styled(
            text,
            slot_r,
            STANDARD_FONT_SIZE,
            weight,
            None,
            AlignX::Center,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_color,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    out
}

pub fn emit_canonical_selector_bar_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> WidgetOutput {
    let mut out = WidgetOutput::default();
    let item_offsets = [12.0_f32, 60.0, 119.0];
    let row_h = 40.0;

    if state.selected_index == 0 {
        let indicator_w = 16.0;
        let indicator_h = 3.0;
        let indicator_x = rect.origin.x + 16.0;
        let indicator_y = rect.origin.y + row_h;
        let indicator_r = Rect::new(indicator_x, indicator_y, indicator_w, indicator_h);
        let indicator_color = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::PRIMARY
        };
        out.primitives
            .push(primitive::surface(indicator_r, 1.5, indicator_color, z + 2));
    }

    let text_color = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    for (idx, &text) in CANONICAL_SEGMENTED_ITEMS.iter().enumerate() {
        let x = rect.origin.x + item_offsets.get(idx).copied().unwrap_or(0.0);
        let item_r = Rect::new(x, rect.origin.y + 4.0, 60.0, row_h);

        let quads =
            text_ctx.shape_line_styled(text, item_r, 14.0, 400, None, AlignX::Left, AlignY::Middle);
        primitive::glyphs(
            &quads,
            text_color,
            z + 1,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    out
}

pub fn emit_canonical_tree_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> TreeFixtureOutput {
    let mut out = WidgetOutput::default();
    let item_h = STANDARD_TREE_ITEM_HEIGHT;
    let tree_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        220.0
    };

    let root_y = rect.origin.y + 2.0;
    let root_r = Rect::new(rect.origin.x + 4.0, root_y, (tree_w - 8.0).max(1.0), item_h);
    let root_selected = state.checked || state.selected_index == 0;

    let root_bg_r = Rect::new(
        root_r.origin.x,
        root_y,
        root_r.width(),
        (item_h - 4.0).max(1.0),
    );
    if root_selected {
        out.primitives
            .push(primitive::surface(root_bg_r, 4.0, Token::HOVER, z + 2));

        let pill = Rect::new(
            root_r.origin.x,
            root_y + (root_bg_r.height() - STANDARD_PILL_HEIGHT) * 0.5,
            STANDARD_PILL_WIDTH,
            STANDARD_PILL_HEIGHT,
        );
        out.primitives.push(primitive::surface(
            pill,
            STANDARD_PILL_RADIUS,
            Token::PRIMARY,
            z + 5,
        ));

        if state.focus_visible {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(root_r, 4.0));
        }
    }

    let chevron_cx = root_r.origin.x + 16.0;
    let chevron_cy = root_y + root_bg_r.height() * 0.5;
    let chevron_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    primitive::curve_stroke(
        [chevron_cx - 4.0, chevron_cy - 2.0],
        [chevron_cx, chevron_cy + 2.0],
        1.5,
        chevron_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );
    primitive::curve_stroke(
        [chevron_cx, chevron_cy + 2.0],
        [chevron_cx + 4.0, chevron_cy - 2.0],
        1.5,
        chevron_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    let indent = STANDARD_TREE_INDENT;
    let child_y = root_y + item_h - 2.0;
    let child_r = Rect::new(
        rect.origin.x + 4.0 + indent,
        child_y,
        (tree_w - 8.0 - indent).max(1.0),
        item_h,
    );

    let text_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let root_weight = if root_selected { 600 } else { 400 };
    let root_label_r = Rect::new(
        root_r.origin.x + 32.0,
        root_bg_r.origin.y,
        (root_r.max().x - (root_r.origin.x + 32.0)).max(1.0),
        root_bg_r.height(),
    );
    let root_quads = text_ctx.shape_line_styled(
        CANONICAL_TREE_ROOT,
        root_label_r,
        STANDARD_FONT_SIZE,
        root_weight,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &root_quads,
        text_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    let child_label_r = Rect::new(
        child_r.origin.x + 16.0,
        child_r.origin.y,
        (child_r.max().x - (child_r.origin.x + 16.0)).max(1.0),
        child_r.height(),
    );
    let child_quads = text_ctx.shape_line_styled(
        CANONICAL_TREE_CHILD,
        child_label_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &child_quads,
        text_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    TreeFixtureOutput {
        output: out,
        root_rect: root_r,
        child_rect: child_r,
        total_size: Vec2::new(tree_w, item_h * 2.0 + 2.0),
    }
}

pub fn emit_canonical_text_rows_fixture(
    rect: Rect,
    spacing: f32,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> TextRowsFixtureOutput {
    let mut out = WidgetOutput::default();
    let mut row_rects = Vec::with_capacity(3);

    let line_h = 19.0;
    let mut cur_y = rect.origin.y;
    let text_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let row_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        200.0
    };

    for &row_text in &CANONICAL_ROW_ITEMS {
        let row_r = Rect::new(rect.origin.x, cur_y, row_w, line_h);
        row_rects.push(row_r);

        let quads = text_ctx.shape_line_styled(
            row_text,
            row_r,
            STANDARD_FONT_SIZE,
            400,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );

        cur_y += line_h + spacing;
    }

    let total_h = (cur_y - spacing) - rect.origin.y;
    TextRowsFixtureOutput {
        output: out,
        row_rects,
        total_size: Vec2::new(row_w, total_h),
    }
}

pub fn emit_canonical_list_rows_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> ListRowsFixtureOutput {
    let mut out = WidgetOutput::default();
    let mut item_rects = Vec::with_capacity(3);

    let item_h = STANDARD_LIST_ITEM_HEIGHT;
    let list_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        220.0
    };
    let _list_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        item_h * 3.0
    };

    for (idx, &text) in CANONICAL_LIST_ITEMS.iter().enumerate() {
        let y = rect.origin.y + idx as f32 * item_h;
        let row_r = Rect::new(
            rect.origin.x + 4.0,
            y + 2.0,
            (list_w - 8.0).max(1.0),
            item_h - 4.0,
        );
        item_rects.push(row_r);

        let is_selected = idx == state.selected_index;

        if is_selected {
            out.primitives
                .push(primitive::surface(row_r, 4.0, Token::HOVER, z + 2));

            let pill = Rect::new(
                row_r.origin.x,
                y + (item_h - STANDARD_PILL_HEIGHT) * 0.5,
                STANDARD_PILL_WIDTH,
                STANDARD_PILL_HEIGHT,
            );
            out.primitives.push(primitive::surface(
                pill,
                STANDARD_PILL_RADIUS,
                if state.disabled {
                    Token::CONTROL_DISABLED_THUMB
                } else {
                    Token::PRIMARY
                },
                z + 5,
            ));

            if state.focus_visible {
                out.focus_visual = Some(crate::FocusVisualSpec::standard(row_r, 4.0));
            }
        }

        let text_ink = Token::TEXT_PRIMARY;

        let label_r = Rect::new(
            rect.origin.x + 16.0,
            row_r.origin.y,
            (row_r.max().x - (rect.origin.x + 16.0)).max(1.0),
            row_r.height(),
        );

        let weight = 400;
        let mut quads = text_ctx.shape_line_styled(
            text,
            label_r,
            STANDARD_FONT_SIZE,
            weight,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        for quad in &mut quads {
            quad.rect.origin.y += 1.0;
        }
        primitive::glyphs(
            &quads,
            text_ink,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    ListRowsFixtureOutput {
        output: out,
        item_rects,
        total_size: Vec2::new(list_w, item_h * 3.0),
    }
}

pub fn emit_canonical_listbox_rows_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> ListRowsFixtureOutput {
    let mut out = WidgetOutput::default();
    let mut item_rects = Vec::with_capacity(3);
    let item_h = STANDARD_LIST_ITEM_HEIGHT;
    let list_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        220.0
    };
    let list_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        item_h * 3.0
    };
    out.primitives.push(primitive::surface(
        Rect::new(rect.origin.x, rect.origin.y, list_w, list_h),
        0.0,
        Token::new(331),
        z,
    ));

    for (idx, &text) in CANONICAL_LIST_ITEMS.iter().enumerate() {
        let y = rect.origin.y + idx as f32 * item_h;
        let row_r = Rect::new(rect.origin.x, y, list_w, item_h);
        item_rects.push(row_r);

        let is_selected = !state.disabled && idx == state.selected_index;
        if is_selected {
            out.primitives
                .push(primitive::surface(row_r, 0.0, Token::PRIMARY_SOFT, z + 2));
        }

        let text_ink = if state.disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_PRIMARY
        };
        let label_r = Rect::new(rect.origin.x + 12.0, y, (list_w - 12.0).max(1.0), item_h);
        let mut quads = text_ctx.shape_line_styled(
            text,
            label_r,
            STANDARD_FONT_SIZE,
            400,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        for quad in &mut quads {
            quad.rect.origin.y -= 1.0;
        }
        primitive::glyphs(
            &quads,
            text_ink,
            z + 4,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    ListRowsFixtureOutput {
        output: out,
        item_rects,
        total_size: Vec2::new(list_w, item_h * 3.0),
    }
}

pub fn emit_canonical_pips_pager_fixture(
    rect: Rect,
    state: FixtureState,
    z: u16,
) -> PipsPagerFixtureOutput {
    let mut out = WidgetOutput::default();
    let count = CANONICAL_PIPS_COUNT;
    let mut pip_rects = Vec::with_capacity(count);

    let total_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        320.0
    };
    let total_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        32.0
    };
    let center_x = rect.origin.x + total_w * 0.5;
    let center_y = rect.origin.y + total_h * 0.5;

    let span = (count - 1) as f32 * CANONICAL_PIP_SPACING;
    let start_x = center_x - span * 0.5;

    let sel_idx = if state.selected_index == 0 {
        CANONICAL_PIPS_SELECTED_INDEX
    } else if state.selected_index < count {
        state.selected_index
    } else {
        CANONICAL_PIPS_SELECTED_INDEX
    };

    for idx in 0..count {
        let cx = start_x + idx as f32 * CANONICAL_PIP_SPACING;
        let is_selected = idx == sel_idx;
        let size = if is_selected {
            CANONICAL_PIP_SIZE_SELECTED
        } else {
            CANONICAL_PIP_SIZE_NORMAL
        };
        let pip_r = Rect::new(cx - size * 0.5, center_y - size * 0.5, size, size);
        pip_rects.push(pip_r);

        let fill = if state.disabled {
            Token::SLIDER_TRACK_DISABLED
        } else {
            Token::CONTROL_TRACK
        };

        out.primitives
            .push(primitive::surface(pip_r, size * 0.5, fill, z + 2));

        if is_selected && state.focus_visible && !state.disabled {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(pip_r, size * 0.5));
        }
    }

    PipsPagerFixtureOutput {
        output: out,
        pip_rects,
        selected_index: sel_idx,
        total_size: Vec2::new(total_w, total_h),
    }
}

pub fn emit_canonical_command_bar_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> CommandBarFixtureOutput {
    let mut out = WidgetOutput::default();
    let bar_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        320.0
    };
    let bar_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        48.0
    };
    let bar_r = Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h);

    let more_w = 48.0;
    let btn_w = 68.0;
    let sep_w = 1.0;
    let total_cmd_w = CANONICAL_COMMAND_ITEMS.len() as f32 * btn_w + sep_w + 4.0 + more_w;
    let mut button_rects = Vec::with_capacity(CANONICAL_COMMAND_ITEMS.len());
    let mut cur_x = (bar_r.max().x - total_cmd_w).max(bar_r.origin.x);

    let icon_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    for (idx, &(glyph, _label)) in CANONICAL_COMMAND_ITEMS.iter().enumerate() {
        let btn_r = Rect::new(cur_x, bar_r.origin.y + 2.0, btn_w, bar_h - 4.0);
        button_rects.push(btn_r);

        if idx == 0 && state.focus_visible && !state.disabled {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(btn_r, 3.0));
        }

        if let Some(quads) = text_ctx.shape_symbol_glyph(glyph, btn_r, 16.0) {
            primitive::glyphs(
                &quads,
                icon_ink,
                z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
        } else {
            let fluent_icon = if glyph == CANONICAL_COMMAND_ITEMS[0].0 {
                unbound_icons::FluentIcon::Save
            } else {
                unbound_icons::FluentIcon::FolderOpen
            };
            out.icons.push(crate::IconDrawCommand::centered(
                unbound_icons::IconSource::fluent(fluent_icon),
                btn_r,
                16.0,
                unbound_icons::IconRenderOptions::new(icon_ink).with_z(z + 2),
            ));
        }

        cur_x += btn_w;
    }

    let sep_r = Rect::new(
        cur_x + 2.0,
        bar_r.origin.y + (bar_h - 32.0) * 0.5,
        sep_w,
        32.0,
    );
    let sep_ink = if state.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::DIVIDER
    };
    out.primitives
        .push(primitive::surface(sep_r, 0.0, sep_ink, z + 2));

    let more_r = Rect::new(
        bar_r.max().x - more_w - 1.0,
        bar_r.origin.y + 2.0,
        more_w,
        bar_h - 4.0,
    );
    let more_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if let Some(quads) = text_ctx.shape_symbol_glyph(CANONICAL_COMMAND_MORE_GLYPH, more_r, 16.0) {
        primitive::glyphs(
            &quads,
            more_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    } else {
        out.icons.push(crate::IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Ellipsis),
            more_r,
            16.0,
            unbound_icons::IconRenderOptions::new(more_ink).with_z(z + 2),
        ));
    }

    CommandBarFixtureOutput {
        output: out,
        button_rects,
        separator_rect: Some(sep_r),
        more_button_rect: Some(more_r),
        total_size: Vec2::new(bar_w, bar_h),
    }
}

pub fn emit_canonical_menu_bar_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> MenuBarFixtureOutput {
    let mut out = WidgetOutput::default();
    let bar_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        320.0
    };
    let bar_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        40.0
    };
    let bar_r = Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h);

    let text_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let mut item_rects = Vec::with_capacity(CANONICAL_MENU_ITEMS.len());
    let mut cur_x = bar_r.origin.x + 2.0;
    let row_h = 40.0_f32.min(bar_h);
    let row_y = bar_r.origin.y + (bar_h - row_h) * 0.5 + 1.0;

    for (idx, &item_text) in CANONICAL_MENU_ITEMS.iter().enumerate() {
        let measured = text_ctx.measure_line(item_text, STANDARD_FONT_SIZE, 400);
        let item_w = (measured.x + 20.0).max(44.0);
        let item_r = Rect::new(cur_x, row_y, item_w, row_h);
        item_rects.push(item_r);

        if idx == 0 && state.focus_visible && !state.disabled {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(item_r, 3.0));
        }

        let quads = text_ctx.shape_line_styled(
            item_text,
            item_r,
            STANDARD_FONT_SIZE,
            400,
            None,
            AlignX::Center,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );

        cur_x += item_w + 7.0;
    }

    MenuBarFixtureOutput {
        output: out,
        item_rects,
        total_size: Vec2::new(bar_w, bar_h),
    }
}

pub fn emit_canonical_title_bar_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> TitleBarFixtureOutput {
    let mut out = WidgetOutput::default();
    let bar_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        420.0
    };
    let bar_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        32.0
    };
    let bar_r = Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h);

    let chrome_fill = Token::HEADER_BG;
    out.primitives
        .push(primitive::surface(bar_r, 0.0, chrome_fill, z));

    let title_x = bar_r.origin.x + 14.0;
    let title_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let subtitle_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };

    let title_measured = text_ctx.measure_line(CANONICAL_TITLE_BAR_TITLE, 12.0, 600);
    let title_w = title_measured.x.ceil().max(20.0);
    let title_r = Rect::new(title_x, bar_r.origin.y + 1.0, title_w, bar_h);

    let title_quads = text_ctx.shape_line_styled(
        CANONICAL_TITLE_BAR_TITLE,
        title_r,
        12.0,
        600,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &title_quads,
        title_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    let sub_x = title_x + title_w + 7.0;
    let sub_measured = text_ctx.measure_line(CANONICAL_TITLE_BAR_SUBTITLE, 12.0, 400);
    let sub_w = sub_measured.x.ceil().max(20.0);
    let sub_r = Rect::new(sub_x, bar_r.origin.y + 1.0, sub_w, bar_h);

    let sub_quads = text_ctx.shape_line_styled(
        CANONICAL_TITLE_BAR_SUBTITLE,
        sub_r,
        12.0,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &sub_quads,
        subtitle_ink,
        z + 4,
        &mut out.primitives,
        &mut out.payloads,
    );

    let caption_w = crate::title_bar::TITLE_BAR_CAPTION_WIDTH;
    let kinds = [
        crate::title_bar::WindowCaptionKind::Minimize,
        crate::title_bar::WindowCaptionKind::Maximize { maximized: false },
        crate::title_bar::WindowCaptionKind::Close,
    ];
    let mut caption_rects = Vec::with_capacity(kinds.len());
    let count = kinds.len();
    for (index, _kind) in kinds.into_iter().enumerate() {
        let left = bar_r.max().x - caption_w * (count - index) as f32;
        let button_rect = Rect::new(left, bar_r.origin.y, caption_w, bar_h);
        caption_rects.push(button_rect);
    }

    TitleBarFixtureOutput {
        output: out,
        title_rect: title_r,
        subtitle_rect: sub_r,
        caption_rects,
        total_size: Vec2::new(bar_w, bar_h),
    }
}

pub fn emit_canonical_tab_view_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> TabViewFixtureOutput {
    let mut out = WidgetOutput::default();
    let tab_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        360.0
    };
    let tab_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        120.0
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, tab_w, tab_h);

    let strip_h = 39.0;
    let tab_item_w = 176.0;
    let disabled = state.disabled;
    let selected_idx = state.selected_index;

    let mut tab_rects = Vec::with_capacity(CANONICAL_TAB_ITEMS.len());

    let ear_r = 4.0_f32;
    let divider_y = total_r.origin.y + strip_h;
    let active_x = total_r.origin.x + 4.0 + selected_idx as f32 * tab_item_w;
    let active_max_x = active_x + tab_item_w;
    let left_end = (active_x - ear_r).max(total_r.origin.x);
    if left_end > total_r.origin.x {
        out.primitives.push(primitive::surface(
            Rect::new(
                total_r.origin.x,
                divider_y,
                left_end - total_r.origin.x,
                1.0,
            ),
            0.0,
            Token::CARD_BORDER,
            z + 1,
        ));
    }
    let right_start = (active_max_x + ear_r).min(total_r.max().x);
    if total_r.max().x > right_start {
        out.primitives.push(primitive::surface(
            Rect::new(right_start, divider_y, total_r.max().x - right_start, 1.0),
            0.0,
            Token::CARD_BORDER,
            z + 1,
        ));
    }

    let mut cur_x = total_r.origin.x + 4.0;
    for (idx, &title) in CANONICAL_TAB_ITEMS.iter().enumerate() {
        let is_selected = idx == selected_idx;
        let t_rect = Rect::new(cur_x, total_r.origin.y + 8.0, tab_item_w, strip_h - 7.0);
        let t_content_r = Rect::new(t_rect.origin.x, t_rect.origin.y, tab_item_w, strip_h - 7.0);
        tab_rects.push(t_rect);

        if is_selected {
            let fill_r = Rect::new(
                t_rect.origin.x,
                t_rect.origin.y,
                t_rect.width(),
                strip_h - 7.0,
            );
            out.primitives
                .push(primitive::surface(fill_r, 7.0, Token::CARD_BG, z + 2));
            out.primitives.push(primitive::surface(
                Rect::new(t_rect.origin.x, divider_y - 7.0, t_rect.width(), 8.0),
                0.0,
                Token::CARD_BG,
                z + 2,
            ));
            let border_clip_idx = out.clips.len() as u32;
            out.clips.push(unbound_gpu::data::GpuClipNode::from_aabb([
                t_rect.origin.x - 1.0,
                t_rect.origin.y - 1.0,
                t_rect.max().x + 1.0,
                divider_y - ear_r + 0.5,
            ]));
            let mut border_prim = primitive::outlined(
                Rect::new(
                    t_rect.origin.x,
                    t_rect.origin.y,
                    t_rect.width(),
                    strip_h - 6.0,
                ),
                7.0,
                Token::NONE,
                Token::CARD_BORDER,
                1.0,
                0.0,
                z + 2,
            );
            border_prim.clip_idx = border_clip_idx;
            out.primitives.push(border_prim);
            primitive::arc_stroke(
                [t_rect.origin.x - ear_r, divider_y - ear_r],
                ear_r,
                0.0,
                std::f32::consts::FRAC_PI_2,
                1.0,
                Token::CARD_BORDER,
                1.0,
                z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
            primitive::arc_stroke(
                [t_rect.max().x + ear_r, divider_y - ear_r],
                ear_r,
                std::f32::consts::FRAC_PI_2,
                std::f32::consts::FRAC_PI_2,
                1.0,
                Token::CARD_BORDER,
                1.0,
                z + 2,
                &mut out.primitives,
                &mut out.payloads,
            );
        }

        if is_selected && state.focus_visible && !disabled {
            out.focus_visual = Some(crate::FocusVisualSpec::standard(t_rect, 6.0));
        }

        let text_ink = if disabled {
            Token::TEXT_DISABLED
        } else if is_selected {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };

        let label_r = Rect::new(
            t_content_r.origin.x + 12.0,
            t_content_r.origin.y + 1.0,
            t_content_r.width() - 36.0,
            t_content_r.height(),
        );
        let weight = if is_selected { 600 } else { 400 };
        let quads = text_ctx.shape_line_styled(
            title,
            label_r,
            12.0,
            weight,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );

        let close_ink = if disabled {
            Token::TEXT_DISABLED
        } else {
            Token::TEXT_SECONDARY
        };
        let close_r = Rect::new(
            t_content_r.max().x - 26.0,
            t_content_r.origin.y,
            16.0,
            t_content_r.height(),
        );
        out.icons.push(crate::IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Close),
            close_r,
            12.0,
            unbound_icons::IconRenderOptions::new(close_ink).with_z(z + 3),
        ));

        cur_x += tab_item_w;
    }

    let content_r = Rect::new(
        total_r.origin.x,
        total_r.origin.y + strip_h,
        tab_w,
        (tab_h - strip_h).max(1.0),
    );

    let content_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let content_label_r = Rect::new(
        content_r.origin.x,
        content_r.origin.y + 1.0,
        content_r.width(),
        20.0,
    );
    let content_quads = text_ctx.shape_line_styled(
        CANONICAL_TAB_CONTENT,
        content_label_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &content_quads,
        content_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    TabViewFixtureOutput {
        output: out,
        tab_rects,
        content_rect: content_r,
        total_size: Vec2::new(tab_w, tab_h),
    }
}

pub fn emit_canonical_grid_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> GridFixtureOutput {
    let mut out = WidgetOutput::default();
    let grid_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        STANDARD_GRID_WIDTH
    };
    let grid_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        STANDARD_GRID_HEIGHT
    };

    let cell_w = 42.0;
    let cell_h = 42.0;
    let gap = 6.0;
    let per_row = ((grid_w + gap) / (cell_w + gap)).floor().max(1.0) as usize;

    let mut cell_rects = Vec::with_capacity(CANONICAL_GRID_ITEMS.len());

    for (idx, &text) in CANONICAL_GRID_ITEMS.iter().enumerate() {
        let col = idx % per_row;
        let row = idx / per_row;
        let x = rect.origin.x + col as f32 * (cell_w + gap);
        let y = rect.origin.y + row as f32 * (cell_h + gap);
        let cell_r = Rect::new(x, y, cell_w, cell_h);
        cell_rects.push(cell_r);

        let is_selected = idx == state.selected_index;
        if is_selected {
            out.primitives.push(primitive::outlined(
                Rect::new(
                    cell_r.origin.x,
                    cell_r.origin.y,
                    cell_r.width() + 2.0,
                    cell_r.height() + 2.0,
                ),
                4.0,
                Token::HOVER,
                if state.disabled {
                    Token::new(332)
                } else {
                    Token::PRIMARY
                },
                2.0,
                0.0,
                z + 2,
            ));

            if state.focus_visible {
                out.focus_visual = Some(crate::FocusVisualSpec::standard(cell_r, 4.0));
            }
        }

        let text_ink = Token::TEXT_PRIMARY;
        let text_r = Rect::new(
            cell_r.origin.x,
            cell_r.origin.y + 2.0,
            cell_r.width() + 2.0,
            cell_r.height(),
        );
        let quads = text_ctx.shape_line_styled(
            text,
            text_r,
            STANDARD_FONT_SIZE,
            400,
            None,
            AlignX::Center,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 3,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    GridFixtureOutput {
        output: out,
        cell_rects,
        total_size: Vec2::new(grid_w, grid_h),
    }
}

pub fn emit_canonical_flip_view_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> FlipViewFixtureOutput {
    let mut out = WidgetOutput::default();
    let flip_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        STANDARD_FLIP_WIDTH
    };
    let flip_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        STANDARD_FLIP_HEIGHT
    };
    let card_r = Rect::new(rect.origin.x, rect.origin.y, flip_w, flip_h);

    if state.focus_visible && !state.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(card_r, 4.0));
    }

    let btn_size = 28.0;
    let prev_x = card_r.origin.x + 8.0;
    let prev_y = card_r.origin.y + (flip_h - btn_size) * 0.5;
    let prev_btn_r = Rect::new(prev_x, prev_y, btn_size, btn_size);

    let next_x = card_r.max().x - 8.0 - btn_size;
    let next_y = prev_y;
    let next_btn_r = Rect::new(next_x, next_y, btn_size, btn_size);

    let current_page = CANONICAL_FLIP_PAGES[0];
    let page_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let page_r = Rect::new(card_r.origin.x, card_r.origin.y, flip_w, 20.0);
    let quads = text_ctx.shape_line_styled(
        current_page,
        page_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Top,
    );
    primitive::glyphs(
        &quads,
        page_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    FlipViewFixtureOutput {
        output: out,
        card_rect: card_r,
        prev_button_rect: prev_btn_r,
        next_button_rect: next_btn_r,
        total_size: Vec2::new(flip_w, flip_h),
    }
}

fn emit_refresh_ring_icon(
    cx: f32,
    cy: f32,
    color: Token,
    z: u16,
    primitives: &mut Vec<GpuPrimitiveInstance>,
    payloads: &mut Vec<unbound_gpu::data::GpuPayload>,
) {
    let r = 9.2_f32;
    let stroke = 1.5_f32;
    let start_deg = 2.0_f32;
    let end_deg = 328.0_f32;
    let start_rad = start_deg.to_radians();
    let sweep_rad = (end_deg - start_deg).to_radians();
    primitive::arc_stroke(
        [cx, cy],
        r,
        start_rad,
        sweep_rad,
        stroke,
        color,
        1.0,
        z,
        primitives,
        payloads,
    );

    let end_rad = end_deg.to_radians();
    let tip = [cx + r * end_rad.cos(), cy + r * end_rad.sin()];
    primitive::curve_stroke(
        [tip[0], tip[1] - 3.8],
        tip,
        stroke,
        color,
        z,
        primitives,
        payloads,
    );
    primitive::curve_stroke(
        [tip[0] - 4.6, tip[1]],
        tip,
        stroke,
        color,
        z,
        primitives,
        payloads,
    );
}

pub fn emit_canonical_refresh_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> RefreshFixtureOutput {
    let mut out = WidgetOutput::default();
    let refresh_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        STANDARD_REFRESH_WIDTH
    };
    let refresh_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        STANDARD_REFRESH_HEIGHT
    };
    let refresh_rect = Rect::new(rect.origin.x, rect.origin.y, refresh_w, refresh_h);

    let ring_size = STANDARD_REFRESH_INDICATOR_SIZE;
    let ring_cx = refresh_rect.origin.x + refresh_w * 0.5;
    let ring_cy = refresh_rect.origin.y + 49.5;
    let ring_rect = Rect::new(
        ring_cx - ring_size * 0.5,
        ring_cy - ring_size * 0.5,
        ring_size,
        ring_size,
    );
    let card_rect = refresh_rect;

    let refresh_icon_ink = Token::TEXT_DISABLED;
    emit_refresh_ring_icon(
        ring_cx,
        ring_cy,
        refresh_icon_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    if state.focus_visible && !state.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(refresh_rect, 4.0));
    }

    let ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let label_r = Rect::new(
        refresh_rect.origin.x,
        refresh_rect.origin.y - 1.0,
        refresh_w,
        20.0,
    );
    let quads = text_ctx.shape_line_styled(
        CANONICAL_REFRESH_TEXT,
        label_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Top,
    );
    primitive::glyphs(&quads, ink, z + 4, &mut out.primitives, &mut out.payloads);

    RefreshFixtureOutput {
        output: out,
        indicator_rect: ring_rect,
        card_rect,
        total_size: Vec2::new(refresh_w, refresh_h),
    }
}

pub fn emit_canonical_annotated_scroll_bar_fixture(
    rect: Rect,
    state: FixtureState,
    _text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> AnnotatedScrollBarFixtureOutput {
    let mut out = WidgetOutput::default();
    let bar_w = if rect.width() > 0.0 {
        rect.width()
    } else {
        STANDARD_SCROLL_BAR_WIDTH
    };
    let bar_h = if rect.height() > 0.0 {
        rect.height()
    } else {
        STANDARD_SCROLL_BAR_HEIGHT
    };

    let track_rect = Rect::new(rect.origin.x, rect.origin.y, bar_w, bar_h);
    let arrow_ink = if state.disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let thumb_w = (bar_w - 14.0).clamp(12.0, 30.0);
    let cx = if bar_w >= thumb_w {
        rect.origin.x + bar_w - thumb_w * 0.5
    } else {
        rect.origin.x + bar_w * 0.5
    };

    for row in 0..4 {
        let w = (row * 2 + 2) as f32;
        out.primitives.push(primitive::surface(
            Rect::new(cx - w * 0.5, rect.origin.y + 6.0 + row as f32, w, 1.0),
            0.0,
            arrow_ink,
            z + 2,
        ));
    }

    let thumb_h = 3.0;
    let thumb_rect = Rect::new(cx - thumb_w * 0.5, rect.origin.y + 19.0, thumb_w, thumb_h);
    let thumb_token = Token::PRIMARY;
    out.primitives
        .push(primitive::surface(thumb_rect, 1.5, thumb_token, z + 4));

    for row in 0..4 {
        let w = ((3 - row) * 2 + 2) as f32;
        out.primitives.push(primitive::surface(
            Rect::new(
                cx - w * 0.5,
                rect.origin.y + bar_h - 11.0 + row as f32,
                w,
                1.0,
            ),
            0.0,
            arrow_ink,
            z + 2,
        ));
    }

    if state.focus_visible && !state.disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(thumb_rect, 3.0));
    }

    AnnotatedScrollBarFixtureOutput {
        output: out,
        track_rect,
        thumb_rect,
        total_size: Vec2::new(bar_w, bar_h),
    }
}

pub fn emit_canonical_info_bar_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> InfoBarFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_INFOBAR_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_INFOBAR_HEIGHT
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;

    out.primitives
        .push(primitive::surface(total_r, 4.0, Token::new(324), z));
    out.primitives.push(primitive::outlined(
        total_r,
        4.0,
        Token::NONE,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z,
    ));

    let badge_fill = Token::PRIMARY;
    let icon_r = Rect::new(
        total_r.origin.x + 17.0,
        total_r.origin.y + (h - 15.0) * 0.5 + 1.0,
        15.0,
        15.0,
    );
    out.primitives
        .push(primitive::surface(icon_r, 7.5, badge_fill, z + 1));
    let badge_ink = Token::ON_PRIMARY;
    let info_quads =
        text_ctx.shape_line_styled("i", icon_r, 9.0, 600, None, AlignX::Center, AlignY::Middle);
    primitive::glyphs(
        &info_quads,
        badge_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let title_ink = Token::TEXT_PRIMARY;
    let title_r = Rect::new(total_r.origin.x + 47.0, total_r.origin.y, 56.0, h);
    let title_quads = text_ctx.shape_line_styled(
        CANONICAL_INFOBAR_TITLE,
        title_r,
        STANDARD_FONT_SIZE,
        600,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &title_quads,
        title_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let msg_r = Rect::new(
        total_r.origin.x + 106.0,
        total_r.origin.y,
        (total_r.width() - 146.0).max(10.0),
        h,
    );
    let msg_quads = text_ctx.shape_line_styled(
        CANONICAL_INFOBAR_MESSAGE,
        msg_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &msg_quads,
        title_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let close_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let close_r = Rect::new(
        total_r.max().x - 33.0,
        total_r.origin.y + (h - 16.0) * 0.5 - 1.0,
        16.0,
        16.0,
    );
    out.icons.push(crate::IconDrawCommand::centered(
        unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Close),
        close_r,
        14.0,
        unbound_icons::IconRenderOptions::new(close_ink).with_z(z + 2),
    ));

    if state.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(total_r, 3.0));
    }

    InfoBarFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

pub fn emit_canonical_expander_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> ExpanderFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_EXPANDER_WIDTH
    };
    let header_h = CANONICAL_EXPANDER_HEADER_HEIGHT;
    let content_h = CANONICAL_EXPANDER_CONTENT_HEIGHT;
    let total_h = header_h + content_h;
    let disabled = state.disabled;

    let header_r = Rect::new(rect.origin.x, rect.origin.y, w, header_h);
    let content_r = Rect::new(rect.origin.x, rect.origin.y + header_h, w, content_h);

    out.primitives
        .push(primitive::surface(header_r, 4.0, Token::CARD_BG, z));
    out.primitives.push(primitive::outlined(
        header_r,
        4.0,
        Token::NONE,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z,
    ));

    let header_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let header_text_r = Rect::new(
        header_r.origin.x + 17.0,
        header_r.origin.y + 1.0,
        w - 64.0,
        header_h,
    );
    let header_quads = text_ctx.shape_line_styled(
        CANONICAL_EXPANDER_HEADER,
        header_text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &header_quads,
        header_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let chevron_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_SECONDARY
    };
    let chevron_r = Rect::new(
        header_r.max().x - 33.0,
        header_r.origin.y + (header_h - 16.0) * 0.5 + 1.0,
        16.0,
        16.0,
    );
    out.icons.push(crate::IconDrawCommand::centered(
        unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::ChevronUp),
        chevron_r,
        12.0,
        unbound_icons::IconRenderOptions::new(chevron_ink).with_z(z + 2),
    ));

    out.primitives.push(primitive::surface(
        Rect::new(header_r.origin.x, header_r.max().y - 1.0, w, 1.0),
        0.0,
        Token::CARD_BORDER,
        z + 1,
    ));

    out.primitives
        .push(primitive::surface(content_r, 4.0, Token::new(324), z));
    out.primitives.push(primitive::outlined(
        content_r,
        4.0,
        Token::NONE,
        Token::CARD_BORDER,
        1.0,
        0.0,
        z,
    ));

    let body_ink = Token::TEXT_PRIMARY;
    let body_text_r = Rect::new(
        content_r.origin.x + 16.0,
        content_r.origin.y,
        w - 32.0,
        content_h,
    );
    let body_quads = text_ctx.shape_line_styled(
        CANONICAL_EXPANDER_BODY,
        body_text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Center,
        AlignY::Middle,
    );
    primitive::glyphs(
        &body_quads,
        body_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    if state.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(header_r, 3.0));
    }

    ExpanderFixtureOutput {
        output: out,
        total_size: Vec2::new(w, total_h),
        header_rect: header_r,
        content_rect: content_r,
    }
}

pub fn emit_canonical_split_view_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> SplitViewFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_SPLIT_VIEW_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_SPLIT_VIEW_HEIGHT
    };
    let pane_w = CANONICAL_SPLIT_VIEW_PANE_WIDTH;
    let disabled = state.disabled;

    let pane_r = Rect::new(rect.origin.x, rect.origin.y, pane_w, h);
    let content_r = Rect::new(
        rect.origin.x + pane_w,
        rect.origin.y,
        (w - pane_w).max(1.0),
        h,
    );

    out.primitives
        .push(primitive::surface(pane_r, 0.0, Token::new(325), z));

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let pane_text_r = Rect::new(pane_r.origin.x, pane_r.origin.y - 1.0, pane_w, 20.0);
    let pane_quads = text_ctx.shape_line_styled(
        CANONICAL_SPLIT_VIEW_PANE_TEXT,
        pane_text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Top,
    );
    primitive::glyphs(
        &pane_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let content_text_r = Rect::new(
        content_r.origin.x,
        content_r.origin.y,
        content_r.width(),
        20.0,
    );
    let content_quads = text_ctx.shape_line_styled(
        CANONICAL_SPLIT_VIEW_CONTENT_TEXT,
        content_text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Top,
    );
    primitive::glyphs(
        &content_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    if disabled {
        apply_recursive_disabled_propagation(&mut out, true);
    }

    SplitViewFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        pane_rect: pane_r,
        content_rect: content_r,
    }
}

pub fn emit_canonical_time_picker_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> TimePickerFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_TIME_PICKER_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_TIME_PICKER_HEIGHT
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;

    let fill = if disabled {
        Token::CONTROL_DISABLED_BG
    } else {
        Token::CONTROL_FILL
    };
    let border = if disabled {
        Token::CONTROL_DISABLED_BORDER
    } else {
        Token::CONTROL_STROKE
    };
    out.primitives
        .push(primitive::surface(total_r, 4.0, fill, z));
    out.primitives.push(primitive::outlined(
        total_r,
        4.0,
        Token::NONE,
        border,
        1.0,
        0.0,
        z,
    ));

    if !disabled && !state.focused {
        out.primitives.push(primitive::surface(
            Rect::new(
                total_r.origin.x + 3.0,
                total_r.max().y - 1.0,
                (w - 6.0).max(0.0),
                1.0,
            ),
            0.0,
            Token::CONTROL_STROKE_SECONDARY,
            z + 1,
        ));
    }

    let split_x = (w * 0.605).round();
    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    out.primitives.push(primitive::surface(
        Rect::new(
            total_r.origin.x + split_x,
            total_r.origin.y + 4.0,
            1.0,
            h - 8.0,
        ),
        0.0,
        Token::DIVIDER,
        z + 1,
    ));

    let hour_r = Rect::new(total_r.origin.x + 1.0, total_r.origin.y - 1.0, split_x, h);
    let hour_quads = text_ctx.shape_line_styled(
        CANONICAL_TIME_COLUMNS[0],
        hour_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Center,
        AlignY::Middle,
    );
    primitive::glyphs(
        &hour_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    let min_r = Rect::new(
        total_r.origin.x + split_x + 1.0,
        total_r.origin.y - 1.0,
        (w - split_x - 11.0).max(1.0),
        h,
    );
    let min_quads = text_ctx.shape_line_styled(
        CANONICAL_TIME_COLUMNS[1],
        min_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Right,
        AlignY::Middle,
    );
    primitive::glyphs(
        &min_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    if state.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(total_r, 3.0));
    }

    TimePickerFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

pub fn emit_canonical_person_picture_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> PersonPictureFixtureOutput {
    let mut out = WidgetOutput::default();
    let size = if rect.width() > 0.0 {
        rect.width().min(if rect.height() > 0.0 {
            rect.height()
        } else {
            rect.width()
        })
    } else {
        CANONICAL_PERSON_PICTURE_SIZE
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, size, size);
    let disabled = state.disabled;

    let _ = disabled;
    out.primitives
        .push(primitive::surface(total_r, size * 0.5, Token::new(327), z));

    let text_ink = Token::TEXT_PRIMARY;
    let font_size = (size * 0.4167).round().clamp(11.0, 24.0);
    let text_r = Rect::new(total_r.origin.x, total_r.origin.y + 1.0, size, size);
    let quads = text_ctx.shape_line_styled(
        CANONICAL_PERSON_PICTURE_INITIALS,
        text_r,
        font_size,
        600,
        None,
        AlignX::Center,
        AlignY::Middle,
    );
    primitive::glyphs(
        &quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    PersonPictureFixtureOutput {
        output: out,
        total_size: Vec2::new(size, size),
        rect: total_r,
    }
}

pub fn emit_canonical_font_icon_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> FontIconFixtureOutput {
    let mut out = WidgetOutput::default();
    let size = if rect.width() > 0.0 {
        rect.width().min(if rect.height() > 0.0 {
            rect.height()
        } else {
            rect.width()
        })
    } else {
        CANONICAL_FONT_ICON_SIZE
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, size, size);
    let disabled = state.disabled;

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    if let Some(quads) = text_ctx.shape_symbol_glyph(
        CANONICAL_FONT_ICON_GLYPH,
        total_r,
        CANONICAL_FONT_ICON_FONT_SIZE,
    ) {
        primitive::glyphs(
            &quads,
            text_ink,
            z + 1,
            &mut out.primitives,
            &mut out.payloads,
        );
    } else {
        out.icons.push(crate::IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::AllApps),
            total_r,
            CANONICAL_FONT_ICON_FONT_SIZE,
            unbound_icons::IconRenderOptions::new(text_ink).with_z(z + 1),
        ));
    }

    FontIconFixtureOutput {
        output: out,
        total_size: Vec2::new(size, size),
        rect: total_r,
    }
}

pub fn emit_canonical_pivot_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> PivotFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_PIVOT_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_PIVOT_HEIGHT
    };
    let header_h = 46.0;
    let disabled = state.disabled;

    let header_r = Rect::new(rect.origin.x, rect.origin.y, w, header_h);
    let content_r = Rect::new(
        rect.origin.x,
        rect.origin.y + header_h,
        w,
        (h - header_h).max(1.0),
    );

    let item_w = 44.0;
    let gap = 24.0;
    let mut cur_x = header_r.origin.x + 11.0;

    for (idx, &item_name) in CANONICAL_PIVOT_ITEMS.iter().enumerate() {
        let is_selected = !disabled && (idx == state.selected_index);
        let item_r = Rect::new(cur_x, header_r.origin.y + 2.0, item_w, header_h);

        let text_ink = if disabled {
            Token::TEXT_DISABLED
        } else if is_selected {
            Token::TEXT_PRIMARY
        } else {
            Token::TEXT_SECONDARY
        };
        let weight = if is_selected { 600 } else { 400 };

        let quads = text_ctx.shape_line_styled(
            item_name,
            item_r,
            24.0,
            weight,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );

        if is_selected {
            let indicator_r =
                Rect::new(item_r.origin.x, header_r.max().y - 3.0, item_r.width(), 3.0);
            out.primitives
                .push(primitive::surface(indicator_r, 1.5, Token::PRIMARY, z + 5));

            if state.focus_visible {
                out.focus_visual = Some(crate::FocusVisualSpec::standard(item_r, 3.0));
            }
        }

        cur_x += item_w + gap;
    }

    let content_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let content_text_r = Rect::new(
        content_r.origin.x + 12.0,
        content_r.origin.y,
        content_r.width() - 24.0,
        24.0,
    );
    let content_quads = text_ctx.shape_line_styled(
        CANONICAL_PIVOT_CONTENT,
        content_text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Middle,
    );
    primitive::glyphs(
        &content_quads,
        content_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    if disabled {
        apply_recursive_disabled_propagation(&mut out, true);
    }

    PivotFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        header_rect: header_r,
        content_rect: content_r,
    }
}

pub fn emit_canonical_image_fixture(
    rect: Rect,
    state: FixtureState,
    _text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> ImageFixtureOutput {
    let mut out = WidgetOutput::default();
    let size = if rect.width() > 0.0 && rect.height() > 0.0 {
        rect.size
    } else {
        CANONICAL_IMAGE_SIZE
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, size.x, size.y);
    let disabled = state.disabled;

    let (fill_tok, border_tok) = if disabled {
        (Token::new(333), Token::new(334))
    } else {
        (Token::new(328), Token::new(329))
    };
    out.primitives
        .push(primitive::surface(total_r, 0.0, fill_tok, z));
    out.primitives.push(primitive::outlined(
        total_r,
        0.0,
        Token::NONE,
        border_tok,
        1.0,
        0.0,
        z,
    ));

    ImageFixtureOutput {
        output: out,
        total_size: size,
        rect: total_r,
    }
}

pub fn emit_canonical_flyout_fixture(
    rect: Rect,
    state: FixtureState,
    dark: bool,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> FlyoutFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_FLYOUT_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_FLYOUT_HEIGHT
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;

    let shadow_blur = if dark { 6.0 } else { 12.0 };
    out.surfaces.push(
        SurfaceChrome::overlay(total_r, z)
            .with_radius(8.0)
            .with_shadow(shadow_blur)
            .with_border_token(Token::new(335))
            .with_border_width(1.0),
    );

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    let text_r = Rect::new(
        total_r.origin.x + 17.0,
        total_r.origin.y + 15.0,
        (w - 32.0).max(1.0),
        20.0,
    );
    let quads = text_ctx.shape_line_styled(
        CANONICAL_FLYOUT_TEXT,
        text_r,
        STANDARD_FONT_SIZE,
        400,
        None,
        AlignX::Left,
        AlignY::Top,
    );
    primitive::glyphs(
        &quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    FlyoutFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

pub fn emit_canonical_menu_flyout_fixture(
    rect: Rect,
    state: FixtureState,
    dark: bool,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> MenuFlyoutFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_MENU_FLYOUT_WIDTH
    };
    let item_h = CANONICAL_MENU_FLYOUT_ITEM_HEIGHT;
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        item_h * 2.0 + 8.0
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;

    let shadow_blur = if dark { 6.0 } else { 12.0 };
    out.surfaces.push(
        SurfaceChrome::overlay(total_r, z)
            .with_radius(8.0)
            .with_shadow(shadow_blur)
            .with_fill_token(Token::new(330))
            .with_border_token(Token::new(335))
            .with_border_width(1.0),
    );

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };
    for (idx, &item_name) in CANONICAL_MENU_FLYOUT_ITEMS.iter().enumerate() {
        let row_y = total_r.origin.y + 6.0 + idx as f32 * (item_h + 2.0);
        let row_r = Rect::new(total_r.origin.x + 4.0, row_y, w - 8.0, item_h);

        if idx == state.selected_index && state.checked && !disabled {
            out.primitives
                .push(primitive::surface(row_r, 4.0, Token::CONTROL_HOVER, z + 1));
        }

        let text_r = Rect::new(total_r.origin.x + 16.0, row_y, (w - 32.0).max(1.0), item_h);
        let quads = text_ctx.shape_line_styled(
            item_name,
            text_r,
            STANDARD_FONT_SIZE,
            400,
            None,
            AlignX::Left,
            AlignY::Middle,
        );
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    }

    MenuFlyoutFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

pub fn emit_canonical_app_bar_button_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> AppBarButtonFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_APP_BAR_BUTTON_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_APP_BAR_BUTTON_HEIGHT
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;

    out.primitives
        .push(primitive::surface(total_r, 4.0, Token::NONE, z));
    if state.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(total_r, 3.0));
    }

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else {
        Token::TEXT_PRIMARY
    };

    let stack_top = total_r.origin.y + ((h - 30.0) * 0.5).round();
    let icon_r = Rect::new(total_r.origin.x, stack_top - 1.0, w, 16.0);
    if let Some(quads) = text_ctx.shape_symbol_glyph(CANONICAL_APP_BAR_BUTTON_GLYPH, icon_r, 16.0) {
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    } else {
        out.icons.push(crate::IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Save),
            icon_r,
            16.0,
            unbound_icons::IconRenderOptions::new(text_ink).with_z(z + 2),
        ));
    }

    let label_r = Rect::new(total_r.origin.x, stack_top + 18.0, w, 12.0);
    let label_quads = text_ctx.shape_line_styled(
        CANONICAL_APP_BAR_BUTTON_LABEL,
        label_r,
        12.0,
        400,
        None,
        AlignX::Center,
        AlignY::Middle,
    );
    primitive::glyphs(
        &label_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    AppBarButtonFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

pub fn emit_canonical_app_bar_toggle_button_fixture(
    rect: Rect,
    state: FixtureState,
    text_ctx: &mut TextCtx<'_>,
    z: u16,
) -> AppBarToggleButtonFixtureOutput {
    let mut out = WidgetOutput::default();
    let w = if rect.width() > 0.0 {
        rect.width()
    } else {
        CANONICAL_APP_BAR_TOGGLE_BUTTON_WIDTH
    };
    let h = if rect.height() > 0.0 {
        rect.height()
    } else {
        CANONICAL_APP_BAR_TOGGLE_BUTTON_HEIGHT
    };
    let total_r = Rect::new(rect.origin.x, rect.origin.y, w, h);
    let disabled = state.disabled;
    let checked = state.checked;

    let fill = if checked && !disabled {
        Token::PRIMARY
    } else {
        Token::NONE
    };
    let visual_r = if checked && !disabled {
        Rect::new(
            total_r.origin.x + 2.0,
            total_r.origin.y + 6.0,
            (w - 4.0).max(1.0),
            (h - 12.0).max(1.0),
        )
    } else {
        total_r
    };
    out.primitives
        .push(primitive::surface(visual_r, 4.5, fill, z));

    if state.focus_visible && !disabled {
        out.focus_visual = Some(crate::FocusVisualSpec::standard(total_r, 3.0));
    }

    let text_ink = if disabled {
        Token::TEXT_DISABLED
    } else if checked {
        Token::ON_PRIMARY
    } else {
        Token::TEXT_PRIMARY
    };

    let stack_top = total_r.origin.y + ((h - 30.0) * 0.5).round();
    let icon_r = Rect::new(total_r.origin.x, stack_top - 1.0, w, 16.0);
    if let Some(quads) =
        text_ctx.shape_symbol_glyph(CANONICAL_APP_BAR_TOGGLE_BUTTON_GLYPH, icon_r, 16.0)
    {
        primitive::glyphs(
            &quads,
            text_ink,
            z + 2,
            &mut out.primitives,
            &mut out.payloads,
        );
    } else {
        out.icons.push(crate::IconDrawCommand::centered(
            unbound_icons::IconSource::fluent(unbound_icons::FluentIcon::Bold),
            icon_r,
            16.0,
            unbound_icons::IconRenderOptions::new(text_ink).with_z(z + 2),
        ));
    }

    let label_r = Rect::new(total_r.origin.x, stack_top + 18.0, w, 12.0);
    let label_quads = text_ctx.shape_line_styled(
        CANONICAL_APP_BAR_TOGGLE_BUTTON_LABEL,
        label_r,
        12.0,
        400,
        None,
        AlignX::Center,
        AlignY::Middle,
    );
    primitive::glyphs(
        &label_quads,
        text_ink,
        z + 2,
        &mut out.primitives,
        &mut out.payloads,
    );

    AppBarToggleButtonFixtureOutput {
        output: out,
        total_size: Vec2::new(w, h),
        rect: total_r,
    }
}

#[must_use]
pub fn remap_token_to_disabled(token: Token) -> Token {
    match token {
        Token::TEXT_PRIMARY
        | Token::TEXT_SECONDARY
        | Token::ON_SURFACE
        | Token::ON_PRIMARY
        | Token::ON_ACCENT
        | Token::ON_SELECTION => Token::TEXT_DISABLED,

        Token::PRIMARY
        | Token::ACCENT
        | Token::PRIMARY_HOVER
        | Token::PRIMARY_PRESSED
        | Token::CONTROL_TRACK_STROKE
        | Token::SCROLLBAR_THUMB => Token::CONTROL_DISABLED_THUMB,

        Token::HOVER
        | Token::PRESSED
        | Token::NAV_SELECTED
        | Token::NAV_HOVER
        | Token::FOCUS_RING
        | Token::PRIMARY_SOFT => Token::NONE,

        Token::CONTROL_STROKE | Token::CARD_BORDER | Token::DIVIDER => {
            Token::CONTROL_DISABLED_BORDER
        }

        other => other,
    }
}

pub fn apply_recursive_disabled_propagation(output: &mut WidgetOutput, attenuate_opacity: bool) {
    for prim in &mut output.primitives {
        let prim_type = prim.prim_type();

        if matches!(
            prim_type,
            PrimType::Glyph | PrimType::GlyphColor | PrimType::Curve
        ) {
            let token = Token::new(prim.fill_token_or_uv as u16);
            let disabled_token = remap_token_to_disabled(token);
            prim.fill_token_or_uv = u32::from(disabled_token.raw());
        } else if matches!(prim_type, PrimType::RoundedRect | PrimType::Stroke) {
            let fill = Token::new(prim.fill_token_or_uv as u16);
            let border = Token::new(prim.border_token_or_tex as u16);

            let new_fill = remap_token_to_disabled(fill);
            let new_border = remap_token_to_disabled(border);

            prim.fill_token_or_uv = u32::from(new_fill.raw());
            prim.border_token_or_tex = u32::from(new_border.raw());
        }

        if attenuate_opacity {
            let cur_opacity = prim.opacity();
            let new_opacity = cur_opacity * WINUI_DISABLED_OPACITY;
            prim.z_and_opacity =
                GpuPrimitiveInstance::pack_z_opacity(prim.depth_u16(), new_opacity);
        }
    }
}
