use unbound_abi::{Align, Dim, Edges, NodeFlags, Position, RawNodeDesc};
use unbound_layout::{LayoutEngine, LayoutStats};
use unbound_math::Rect;
use unbound_world::{NodeId, UiWorld};

use unbound_widgets::WidgetCatalogId;

use crate::pages::{DemoKind, ExampleDef, KnobSpec, PageId, PageTemplate};
use crate::state::GalleryState;

const PARITY_STAGE_MIN: f32 = 220.0;

pub const TOP_BAR_HEIGHT: f32 = 56.0;

const PAGE_PAD_WIDE: f32 = 36.0;
const PAGE_PAD_COMPACT: f32 = 24.0;
const PAGE_PAD_BREAKPOINT: f32 = 760.0;
const PAGE_PAD_TOP: f32 = 26.0;
const PAGE_PAD_BOTTOM: f32 = 26.0;
const PAGE_HEAD_GAP: f32 = 6.0;
const CARD_GAP: f32 = 18.0;
const CARD_PAD_X: f32 = 16.0;
const CARD_PAD_TOP: f32 = 12.0;
const CARD_PAD_BOTTOM: f32 = 10.0;
const CARD_HEAD: f32 = 64.0;
const STAGE_GAP: f32 = 6.0;
const BODY_GAP: f32 = 18.0;
const STAGE_BASIS: f32 = 314.0;
const STAGE_MIN: f32 = 120.0;
const KNOB_SHARE: f32 = 30.0;
const KNOB_MIN: f32 = 188.0;
const KNOB_MAX: f32 = 318.0;
const KNOB_BASIS: f32 = 180.0;
const KNOB_GAP: f32 = 12.0;
const KNOB_FOLDED: f32 = 96.0;
const KNOB_CAPTION: f32 = 18.0;
const KNOB_CAPTION_GAP: f32 = 16.0;
const KNOB_PAD: f32 = 10.0;
const KNOB_ROW_TOP: f32 = 34.0;
const CODE_BAR: f32 = 30.0;
const CODE_GAP: f32 = 6.0;
const CODE_PANEL_GAP: f32 = 4.0;
const WINDOW_BUTTON_WIDTH: f32 = 46.0;

#[derive(Copy, Clone, Debug)]
pub struct ShellLayout {
    pub viewport: Rect,
    pub top_bar: Rect,
    pub nav: Rect,
    pub content: Rect,
    pub nav_width: f32,
    pub nav_toggle: Rect,
    pub search: Rect,
    pub lang: Rect,
    pub theme: Rect,
    pub zoom: Rect,
    pub snap: Rect,
    pub hud: Rect,
    pub devtools: Rect,
    pub window_minimize: Rect,
    pub window_maximize: Rect,
    pub window_close: Rect,
    pub compact: bool,
    pub wide: bool,
}

#[derive(Clone, Debug)]
pub struct KnobRow {
    pub index: usize,
    pub row: Rect,
    pub label: Option<Rect>,
    pub control: Rect,
}

#[derive(Clone, Debug)]
pub struct CardLayout {
    pub index: usize,
    pub rect: Rect,
    pub stage: Rect,
    pub knobs: Rect,
    pub knob_rows: Vec<KnobRow>,
    pub code_bar: Rect,
    pub code_panel: Option<Rect>,
}

#[derive(Clone, Debug)]
pub struct PageLayout {
    pub page: PageId,
    pub template: PageTemplate,
    pub header: Rect,
    pub template_body: Rect,
    pub cards: Vec<CardLayout>,
    pub content_height: f32,
}

#[derive(Clone, Copy, Debug)]
struct ChromeNodes {
    nav_toggle: NodeId,
    search: NodeId,
    lang: NodeId,
    theme: NodeId,
    zoom: NodeId,
    snap: NodeId,
    hud: NodeId,
    devtools: NodeId,
    minimize: NodeId,
    maximize: NodeId,
    close: NodeId,
}

#[derive(Clone, Copy, Debug)]
struct KnobNodes {
    row: NodeId,
    label: Option<NodeId>,
    control: NodeId,
}

#[derive(Clone, Debug)]
struct CardNodes {
    example_index: usize,
    card: NodeId,
    body: NodeId,
    stage: NodeId,
    knobs: Option<NodeId>,
    knob_list: Option<NodeId>,
    rows: Vec<KnobNodes>,
    code_bar: NodeId,
    code_panel: Option<NodeId>,
}

pub struct ShellTree {
    world: UiWorld,
    engine: LayoutEngine,
    root: NodeId,
    top_bar: NodeId,
    body: NodeId,
    nav: NodeId,
    content: NodeId,
    page: NodeId,
    header: NodeId,
    cards_list: NodeId,
    chrome: ChromeNodes,
    cards: Vec<CardNodes>,
    template_body: Option<NodeId>,
    page_key: Option<(PageId, Option<WidgetCatalogId>, Option<usize>)>,
    last_stats: LayoutStats,
}

impl Default for ShellTree {
    fn default() -> Self {
        Self::new()
    }
}

#[track_caller]
fn insert(world: &mut UiWorld, parent: NodeId, desc: RawNodeDesc) -> NodeId {
    world.insert(parent, desc, core::panic::Location::caller())
}

fn column() -> RawNodeDesc {
    RawNodeDesc::container().column()
}

fn row() -> RawNodeDesc {
    RawNodeDesc::container().row()
}

fn absolute(x: f32, y: f32, width: f32, height: f32) -> RawNodeDesc {
    let mut desc = RawNodeDesc::container();
    desc.position = Position::Absolute as u8;
    desc.width = Dim::px(width);
    desc.height = Dim::px(height);
    desc.inset = Edges {
        left: x,
        top: y,
        right: 0.0,
        bottom: 0.0,
    };
    desc
}

fn required_knobs_height(knobs: &[KnobSpec]) -> f32 {
    if knobs.is_empty() {
        return 0.0;
    }
    let rows_h: f32 = knobs.iter().map(|spec| knob_row_metrics(spec).0).sum();
    let gaps = knobs.len().saturating_sub(1) as f32 * KNOB_GAP;
    KNOB_ROW_TOP + rows_h + gaps + 16.0
}

fn knob_row_metrics(spec: &KnobSpec) -> (f32, f32, bool) {
    match spec {
        KnobSpec::Toggle { .. } | KnobSpec::CheckBox { .. } => (44.0, 30.0, false),
        KnobSpec::Slider { .. } => (58.0, 28.0, true),
        KnobSpec::Segmented { .. } => (60.0, 28.0, true),
    }
}

fn code_panel_height(example: &ExampleDef) -> f32 {
    let lines = example.code.lines().count().min(12);
    12.0 + lines as f32 * 15.0 + 24.0
}

fn chrome_rects(width: f32, compact: bool) -> [Rect; 11] {
    let close = Rect::new(
        (width - WINDOW_BUTTON_WIDTH).max(0.0),
        0.0,
        WINDOW_BUTTON_WIDTH,
        TOP_BAR_HEIGHT,
    );
    let maximize = Rect::new(
        close.origin.x - WINDOW_BUTTON_WIDTH,
        0.0,
        WINDOW_BUTTON_WIDTH,
        TOP_BAR_HEIGHT,
    );
    let minimize = Rect::new(
        maximize.origin.x - WINDOW_BUTTON_WIDTH,
        0.0,
        WINDOW_BUTTON_WIDTH,
        TOP_BAR_HEIGHT,
    );
    let nav_toggle = Rect::new(12.0, 12.0, 32.0, 32.0);

    let left_limit = nav_toggle.origin.x + nav_toggle.size.x + 8.0;
    let right_limit = (minimize.origin.x - 10.0).max(left_limit);
    let mut cursor = right_limit;
    let mut take = |w: f32| -> Rect {
        if cursor - w >= left_limit {
            let placed = Rect::new(cursor - w, 12.0, w, 32.0);
            cursor = placed.origin.x - 8.0;
            placed
        } else {
            let hidden = Rect::new(cursor.max(left_limit), 12.0, 0.0, 32.0);
            cursor = left_limit;
            hidden
        }
    };

    let devtools = take(32.0);
    let hud = take(32.0);
    let snap = take(32.0);
    let zoom = take(if compact { 64.0 } else { 78.0 });
    let theme = take(32.0);
    let lang = take(if compact { 68.0 } else { 96.0 });

    let search_width = if width < 900.0 {
        32.0
    } else if width < 1140.0 {
        170.0
    } else {
        (width * 0.24).clamp(220.0, 380.0)
    };
    let rightmost_control_x = if lang.size.x > 0.0 {
        lang.origin.x
    } else if theme.size.x > 0.0 {
        theme.origin.x
    } else {
        cursor + 8.0
    };
    let search_right = rightmost_control_x - 20.0;
    let search_x = (width * 0.5 - search_width * 0.5)
        .max(left_limit)
        .min((search_right - search_width).max(left_limit));
    let search = if search_width > 0.0 && search_right - search_width >= left_limit {
        Rect::new(search_x, 12.0, search_width, 32.0)
    } else {
        Rect::new(0.0, 12.0, 0.0, 32.0)
    };
    [
        nav_toggle, search, lang, theme, zoom, snap, hud, devtools, minimize, maximize, close,
    ]
}

impl ShellTree {
    #[must_use]
    pub fn new() -> Self {
        let mut world = UiWorld::new();
        let root = world.root();

        let mut top_bar_desc = row();
        top_bar_desc.height = Dim::px(TOP_BAR_HEIGHT);
        let top_bar = insert(&mut world, root, top_bar_desc);

        let mut body_desc = row();
        body_desc.height = Dim::px(0.0);
        let body = insert(&mut world, root, body_desc);

        let mut nav_desc = column();
        nav_desc.flex_shrink = 0.0;
        let nav = insert(&mut world, body, nav_desc);

        let mut content_desc = column();
        content_desc.flex_shrink = 0.0;
        content_desc = content_desc.flags(NodeFlags::CLIP | NodeFlags::SCROLL_Y);
        let content = insert(&mut world, body, content_desc);

        let mut page_desc = column();
        page_desc.padding = Edges {
            left: 0.0,
            top: PAGE_PAD_TOP,
            right: 0.0,
            bottom: PAGE_PAD_BOTTOM,
        };
        let page = insert(&mut world, content, page_desc);

        let mut header_desc = column();
        header_desc.width = Dim::px(0.0);
        header_desc.height = Dim::px(140.0);
        let header = insert(&mut world, page, header_desc);

        let mut list_desc = column();
        list_desc.width = Dim::percent(100.0);
        list_desc.gap_row = CARD_GAP;
        list_desc.margin = Edges {
            left: 0.0,
            top: PAGE_HEAD_GAP,
            right: 0.0,
            bottom: 0.0,
        };
        let cards_list = insert(&mut world, page, list_desc);

        let chrome = ChromeNodes {
            nav_toggle: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            search: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            lang: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            theme: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            zoom: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            snap: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            hud: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            devtools: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            minimize: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            maximize: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
            close: insert(&mut world, top_bar, absolute(0.0, 0.0, 0.0, 0.0)),
        };

        Self {
            world,
            engine: LayoutEngine::new(),
            root,
            top_bar,
            body,
            nav,
            content,
            page,
            header,
            cards_list,
            chrome,
            cards: Vec::new(),
            template_body: None,
            page_key: None,
            last_stats: LayoutStats::default(),
        }
    }

    #[must_use]
    pub fn node_count(&self) -> usize {
        self.world.len()
    }

    #[must_use]
    pub fn boundary_count(&self) -> usize {
        self.world.relayout_boundary_count()
    }

    #[must_use]
    pub fn card_boundary_count(&self) -> usize {
        self.cards
            .iter()
            .filter(|nodes| self.world.node(nodes.card).is_relayout_boundary())
            .count()
    }

    pub fn solve(&mut self, state: &GalleryState, viewport: Rect, nav_width: f32) -> ShellLayout {
        let width = viewport.size.x;
        let compact = width < 1080.0;
        let wide = width >= 1240.0;

        let content_width = (width - nav_width).max(0.0);
        let pad = if content_width < PAGE_PAD_BREAKPOINT {
            PAGE_PAD_COMPACT
        } else {
            PAGE_PAD_WIDE
        };
        let page_width = (content_width - pad * 2.0).max(160.0);

        {
            let root = &mut self.world.node_mut(self.root).desc;
            root.width = Dim::px(width);
            root.height = Dim::px(viewport.size.y);
        }
        {
            let body = &mut self.world.node_mut(self.body).desc;
            body.height = Dim::px((viewport.size.y - TOP_BAR_HEIGHT).max(0.0));
        }
        self.world.node_mut(self.nav).desc.width = Dim::px(nav_width);
        self.world.node_mut(self.content).desc.width = Dim::px(content_width);
        {
            let page = &mut self.world.node_mut(self.page).desc;
            page.margin.left = pad;
            page.width = Dim::px(page_width);
        }
        self.world.node_mut(self.header).desc.width = Dim::px(page_width);

        let rects = chrome_rects(width, compact);
        let ids = [
            self.chrome.nav_toggle,
            self.chrome.search,
            self.chrome.lang,
            self.chrome.theme,
            self.chrome.zoom,
            self.chrome.snap,
            self.chrome.hud,
            self.chrome.devtools,
            self.chrome.minimize,
            self.chrome.maximize,
            self.chrome.close,
        ];
        for (id, rect) in ids.into_iter().zip(rects) {
            let desc = &mut self.world.node_mut(id).desc;
            desc.position = Position::Absolute as u8;
            desc.width = Dim::px(rect.size.x);
            desc.height = Dim::px(rect.size.y);
            desc.inset = Edges {
                left: rect.origin.x,
                top: rect.origin.y,
                right: 0.0,
                bottom: 0.0,
            };
        }

        self.ensure_page(state);
        let avail_body_h =
            (viewport.size.y - TOP_BAR_HEIGHT - PAGE_PAD_TOP - PAGE_PAD_BOTTOM).max(0.0);
        self.update_page(state, page_width, avail_body_h, false);
        self.last_stats = self.engine.solve(&mut self.world, self.root, viewport.size);
        if self.options_folded() {
            self.update_page(state, page_width, avail_body_h, true);
            self.last_stats = self.engine.solve(&mut self.world, self.root, viewport.size);
        }

        let rect = |id: NodeId| self.rect_of(id);
        ShellLayout {
            viewport,
            top_bar: rect(self.top_bar),
            nav: rect(self.nav),
            content: rect(self.content),
            nav_width,
            nav_toggle: rect(self.chrome.nav_toggle),
            search: rect(self.chrome.search),
            lang: rect(self.chrome.lang),
            theme: rect(self.chrome.theme),
            zoom: rect(self.chrome.zoom),
            snap: rect(self.chrome.snap),
            hud: rect(self.chrome.hud),
            devtools: rect(self.chrome.devtools),
            window_minimize: rect(self.chrome.minimize),
            window_maximize: rect(self.chrome.maximize),
            window_close: rect(self.chrome.close),
            compact,
            wide,
        }
    }

    #[must_use]
    pub fn stats(&self) -> LayoutStats {
        self.last_stats
    }

    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.rect_of(self.page).size.y
    }

    #[must_use]
    pub fn page_layout(&self, state: &GalleryState, scroll: f32) -> PageLayout {
        let shift = |rect: Rect| {
            Rect::new(
                rect.origin.x,
                rect.origin.y - scroll,
                rect.size.x,
                rect.size.y,
            )
        };
        let rect = |id: NodeId| shift(self.rect_of(id));
        let mut cards = Vec::with_capacity(self.cards.len());
        for nodes in &self.cards {
            let mut knob_rows = Vec::with_capacity(nodes.rows.len());
            for (row_index, row) in nodes.rows.iter().enumerate() {
                knob_rows.push(KnobRow {
                    index: row_index,
                    row: rect(row.row),
                    label: row.label.map(rect),
                    control: rect(row.control),
                });
            }
            cards.push(CardLayout {
                index: nodes.example_index,
                rect: rect(nodes.card),
                stage: rect(nodes.stage),
                knobs: nodes.knobs.map_or_else(Rect::default, rect),
                knob_rows,
                code_bar: rect(nodes.code_bar),
                code_panel: nodes.code_panel.map(rect),
            });
        }
        PageLayout {
            page: state.active_page,
            template: state.page_template(),
            header: rect(self.header),
            template_body: self.template_body.map_or(Rect::ZERO, rect),
            cards,
            content_height: self.content_height(),
        }
    }

    fn rect_of(&self, id: NodeId) -> Rect {
        self.engine
            .world_rect(&self.world, id)
            .unwrap_or(Rect::ZERO)
    }

    fn options_folded(&self) -> bool {
        self.cards.iter().any(|nodes| {
            let Some(knobs) = nodes.knobs else {
                return false;
            };
            let stage = self.rect_of(nodes.stage);
            let panel = self.rect_of(knobs);
            panel.origin.y > stage.origin.y + 0.5
        })
    }

    fn ensure_page(&mut self, state: &GalleryState) {
        let key = (
            state.active_page,
            state.active_component,
            state.active_roadmap,
        );
        if self.page_key == Some(key) {
            return;
        }
        self.page_key = Some(key);
        self.rebuild_page(state);
    }

    fn rebuild_page(&mut self, state: &GalleryState) {
        for nodes in self.cards.drain(..) {
            self.world.remove(nodes.card);
        }
        if let Some(node) = self.template_body.take() {
            self.world.remove(node);
        }

        let template = state.page_template();
        if matches!(
            template,
            PageTemplate::Landing | PageTemplate::CategoryHub | PageTemplate::Inspector
        ) {
            let mut body_desc = column();
            body_desc.width = Dim::px(0.0);
            body_desc.height = Dim::px(0.0);
            self.template_body = Some(insert(&mut self.world, self.cards_list, body_desc));
            return;
        }

        let page = state.active_page;
        let examples = page.examples();
        let selected_indices: Vec<usize> = if page == PageId::Components {
            if let Some(comp_id) = state.active_component {
                vec![crate::pages::component_card_index(comp_id)]
            } else {
                Vec::new()
            }
        } else {
            (0..examples.len()).collect()
        };

        for example_index in selected_indices {
            let Some(example) = examples.get(example_index) else {
                continue;
            };
            let mut card_desc = column();
            card_desc.width = Dim::px(0.0);
            card_desc.height = Dim::px(0.0);
            card_desc.padding = Edges {
                left: CARD_PAD_X,
                top: CARD_PAD_TOP,
                right: CARD_PAD_X,
                bottom: CARD_PAD_BOTTOM,
            };
            card_desc = card_desc.flags(NodeFlags::CLIP);
            let card = insert(&mut self.world, self.cards_list, card_desc);

            let mut head_desc = column();
            head_desc.width = Dim::percent(100.0);
            head_desc.height = Dim::px(CARD_HEAD);
            insert(&mut self.world, card, head_desc);

            let effective_stage_h = example
                .stage_height
                .max(required_knobs_height(example.knobs));
            let mut body_desc = row();
            body_desc.width = Dim::percent(100.0);
            body_desc.height = Dim::px(effective_stage_h);
            body_desc.gap_column = BODY_GAP;
            body_desc.gap_row = STAGE_GAP;
            body_desc = body_desc.align(Align::FlexStart);
            body_desc = body_desc.flags(NodeFlags::WRAP);
            let body = insert(&mut self.world, card, body_desc);

            let mut stage_desc = column();
            stage_desc.height = Dim::px(effective_stage_h);
            stage_desc.flex_grow = 1.0;
            stage_desc.flex_basis = Dim::px(STAGE_BASIS);
            stage_desc.min_width = Dim::px(STAGE_MIN);
            let stage = insert(&mut self.world, body, stage_desc);

            let mut knobs = None;
            let mut knob_list = None;
            let mut rows = Vec::new();
            if !example.knobs.is_empty() {
                let mut panel_desc = column();
                panel_desc.width = Dim::percent(KNOB_SHARE);
                panel_desc.min_width = Dim::px(KNOB_MIN);
                panel_desc.max_width = Dim::px(KNOB_MAX);
                panel_desc.height = Dim::px(effective_stage_h);
                let panel = insert(&mut self.world, body, panel_desc);
                knobs = Some(panel);

                let mut caption_desc = column();
                caption_desc.width = Dim::percent(100.0);
                caption_desc.height = Dim::px(KNOB_CAPTION);
                insert(&mut self.world, panel, caption_desc);

                let mut list_desc = row();
                list_desc.width = Dim::percent(100.0);
                list_desc.height = Dim::px((effective_stage_h - KNOB_ROW_TOP).max(0.0));
                list_desc.gap_column = KNOB_GAP;
                list_desc.gap_row = KNOB_GAP;
                list_desc = list_desc.align(Align::FlexStart);
                list_desc.margin = Edges {
                    left: KNOB_PAD,
                    top: KNOB_CAPTION_GAP,
                    right: KNOB_PAD,
                    bottom: 0.0,
                };
                list_desc = list_desc.flags(NodeFlags::WRAP);
                let list = insert(&mut self.world, panel, list_desc);
                knob_list = Some(list);

                for spec in example.knobs {
                    let (row_height, control_height, captioned) = knob_row_metrics(spec);
                    let mut row_desc = column();
                    row_desc.height = Dim::px(row_height);
                    row_desc.flex_grow = 1.0;
                    row_desc.flex_basis = Dim::px(KNOB_BASIS);
                    let row = insert(&mut self.world, list, row_desc);

                    let label = if captioned {
                        let mut label_desc = column();
                        label_desc.width = Dim::percent(100.0);
                        label_desc.height = Dim::px(16.0);
                        label_desc.margin = Edges {
                            left: 0.0,
                            top: 0.0,
                            right: 0.0,
                            bottom: 4.0,
                        };
                        Some(insert(&mut self.world, row, label_desc))
                    } else {
                        None
                    };

                    let mut control_desc = column();
                    control_desc.width = Dim::percent(100.0);
                    control_desc.height = Dim::px(control_height);
                    if !captioned {
                        control_desc.margin = Edges {
                            left: 0.0,
                            top: 6.0,
                            right: 0.0,
                            bottom: 0.0,
                        };
                    }
                    let control = insert(&mut self.world, row, control_desc);
                    rows.push(KnobNodes {
                        row,
                        label,
                        control,
                    });
                }
            }

            let mut code_desc = column();
            code_desc.width = Dim::percent(100.0);
            code_desc.height = Dim::px(CODE_BAR);
            code_desc.margin = Edges {
                left: 0.0,
                top: CODE_GAP,
                right: 0.0,
                bottom: 0.0,
            };
            let code_bar = insert(&mut self.world, card, code_desc);

            self.cards.push(CardNodes {
                example_index,
                card,
                body,
                stage,
                knobs,
                knob_list,
                rows,
                code_bar,
                code_panel: None,
            });
        }
    }

    fn update_page(
        &mut self,
        state: &GalleryState,
        page_width: f32,
        avail_body_h: f32,
        folded: bool,
    ) {
        let page = state.active_page;
        let template = state.page_template();

        self.world.node_mut(self.content).desc.flags = if template == PageTemplate::Inspector {
            NodeFlags::CLIP.bits()
        } else {
            (NodeFlags::CLIP | NodeFlags::SCROLL_Y).bits()
        };

        let header_h = match template {
            PageTemplate::Landing | PageTemplate::Inspector => 0.0,
            PageTemplate::CategoryHub => 88.0,
            PageTemplate::Workshop => 118.0,
        };
        self.world.node_mut(self.header).desc.height = Dim::px(header_h);
        self.world.node_mut(self.cards_list).desc.margin.top =
            if header_h > 0.0 { PAGE_HEAD_GAP } else { 0.0 };

        if let Some(body_node) = self.template_body {
            let body_h = match template {
                PageTemplate::Landing => crate::pages::home::landing_height(page_width, state),
                PageTemplate::CategoryHub => {
                    crate::pages::components::hub_height(page_width, state)
                }
                PageTemplate::Inspector => avail_body_h,
                PageTemplate::Workshop => 0.0,
            };
            let desc = &mut self.world.node_mut(body_node).desc;
            desc.width = Dim::px(page_width);
            desc.height = Dim::px(body_h);
            return;
        }

        let inner = (page_width - CARD_PAD_X * 2.0).max(0.0);

        for nodes in &mut self.cards {
            let example_index = nodes.example_index;
            let Some(example) = page.examples().get(example_index) else {
                continue;
            };
            let open = state.code_open(page, example_index as u8);
            let panel_height = if open {
                code_panel_height(example)
            } else {
                0.0
            };
            let folded = folded && nodes.knobs.is_some();
            let knobs_min_h = if folded {
                0.0
            } else {
                required_knobs_height(example.knobs)
            };
            let stage_height = if matches!(example.demo, DemoKind::ParityReport) {
                avail_body_h.max(PARITY_STAGE_MIN)
            } else {
                example.stage_height.max(knobs_min_h)
            };
            {
                let desc = &mut self.world.node_mut(nodes.stage).desc;
                desc.height = Dim::px(stage_height);
            }
            let body_height = stage_height + if folded { STAGE_GAP + KNOB_FOLDED } else { 0.0 };
            let card_height = CARD_PAD_TOP
                + CARD_HEAD
                + body_height
                + CODE_GAP
                + CODE_BAR
                + if open {
                    CODE_PANEL_GAP + panel_height
                } else {
                    0.0
                }
                + CARD_PAD_BOTTOM;

            {
                let desc = &mut self.world.node_mut(nodes.card).desc;
                desc.width = Dim::px(page_width);
                desc.height = Dim::px(card_height);
            }
            {
                let desc = &mut self.world.node_mut(nodes.body).desc;
                desc.height = Dim::px(body_height);
            }
            if let Some(panel) = nodes.knobs {
                let knob_height = if folded { KNOB_FOLDED } else { stage_height };
                let desc = &mut self.world.node_mut(panel).desc;
                desc.width = if folded {
                    Dim::percent(100.0)
                } else {
                    Dim::percent(KNOB_SHARE)
                };
                desc.min_width = if folded { Dim::AUTO } else { Dim::px(KNOB_MIN) };
                desc.max_width = if folded { Dim::AUTO } else { Dim::px(KNOB_MAX) };
                desc.height = Dim::px(knob_height);

                let count = nodes.rows.len().max(1) as f32;
                let basis = if folded {
                    ((inner - KNOB_PAD * 2.0 - KNOB_GAP * (count - 1.0)) / count).max(80.0)
                } else {
                    KNOB_BASIS
                };
                if let Some(list) = nodes.knob_list {
                    let desc = &mut self.world.node_mut(list).desc;
                    desc.height = Dim::px((knob_height - KNOB_ROW_TOP).max(0.0));
                    for row in &nodes.rows {
                        let desc = &mut self.world.node_mut(row.row).desc;
                        desc.flex_basis = Dim::px(basis);
                    }
                }
            }

            match (open, nodes.code_panel) {
                (true, None) => {
                    let mut desc = column();
                    desc.width = Dim::percent(100.0);
                    desc.height = Dim::px(panel_height);
                    desc.margin = Edges {
                        left: 0.0,
                        top: CODE_PANEL_GAP,
                        right: 0.0,
                        bottom: 0.0,
                    };
                    let panel = insert(&mut self.world, nodes.card, desc);
                    nodes.code_panel = Some(panel);
                }
                (false, Some(_)) => {
                    if let Some(panel) = nodes.code_panel.take() {
                        self.world.remove(panel);
                    }
                }
                (true, Some(panel)) => {
                    self.world.node_mut(panel).desc.height = Dim::px(panel_height);
                }
                (false, None) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::PageId;

    fn workshop_state(page: PageId) -> GalleryState {
        let mut state = GalleryState::default();
        state.active_page = page;
        state
    }

    #[test]
    fn code_panel_open_close_reopen_roundtrip_does_not_panic() {
        let mut tree = ShellTree::new();
        let mut state = workshop_state(PageId::Buttons);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);

        tree.solve(&state, viewport, 240.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_none());

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, viewport, 240.0);
        let opened = tree.page_layout(&state, 0.0).cards[0].code_panel;
        assert!(opened.is_some());
        assert!(opened.unwrap_or(Rect::ZERO).size.y > 0.0);

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, viewport, 240.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_none());

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, viewport, 240.0);
        let reopened = tree.page_layout(&state, 0.0).cards[0].code_panel;
        assert!(reopened.is_some());
        assert!(reopened.unwrap_or(Rect::ZERO).size.y > 0.0);
    }

    #[test]
    fn code_panel_toggle_under_narrow_folded_viewport_does_not_panic() {
        let mut tree = ShellTree::new();
        let mut state = workshop_state(PageId::Buttons);
        let narrow = Rect::new(0.0, 0.0, 560.0, 720.0);

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, narrow, 0.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_some());

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, narrow, 0.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_none());

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, narrow, 0.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_some());
    }

    #[test]
    fn page_switch_after_code_panel_open_rebuilds_cleanly() {
        let mut tree = ShellTree::new();
        let mut state = workshop_state(PageId::Buttons);
        let viewport = Rect::new(0.0, 0.0, 1280.0, 800.0);

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, viewport, 240.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_some());

        state.active_page = PageId::Toggles;
        tree.solve(&state, viewport, 240.0);

        state.active_page = PageId::Buttons;
        tree.solve(&state, viewport, 240.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_some());

        state.toggle_code(PageId::Buttons, 0);
        tree.solve(&state, viewport, 240.0);
        assert!(tree.page_layout(&state, 0.0).cards[0].code_panel.is_none());
    }
}
