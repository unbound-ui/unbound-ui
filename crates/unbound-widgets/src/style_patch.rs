use unbound_theme::{
    ResolvedTheme, ResolvedWidgetStylePatch, ResolvedWidgetStyles, TabActiveStyle, ThemeWidgetKind,
    Token,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StylePatch {
    pub bg: Option<Token>,
    pub bg_hover: Option<Token>,
    pub bg_pressed: Option<Token>,
    pub bg_disabled: Option<Token>,
    pub bg_checked: Option<Token>,
    pub fg: Option<Token>,
    pub fg_hover: Option<Token>,
    pub fg_disabled: Option<Token>,
    pub border: Option<Token>,
    pub border_hover: Option<Token>,
    pub border_disabled: Option<Token>,
    pub border_selected: Option<Token>,
    pub accent: Option<Token>,
    pub track: Option<Token>,
    pub thumb: Option<Token>,
    pub thumb_on: Option<Token>,
    pub thumb_disabled: Option<Token>,
    pub focus_ring: Option<Token>,
    pub radius: Option<f32>,
    pub border_width: Option<f32>,
    pub padding_x: Option<f32>,
    pub padding_y: Option<f32>,
    pub height: Option<f32>,
    pub size: Option<f32>,
}

const fn or_token(primary: Option<Token>, fallback: Option<Token>) -> Option<Token> {
    match primary {
        Some(v) => Some(v),
        None => fallback,
    }
}

const fn sanitize_non_negative_f32(value: f32) -> Option<f32> {
    if value.is_finite() && value >= 0.0 {
        Some(if value == 0.0 { 0.0 } else { value })
    } else {
        None
    }
}

const fn or_f32(primary: Option<f32>, fallback: Option<f32>) -> Option<f32> {
    if let Some(v) = primary
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return Some(clean);
    }
    if let Some(v) = fallback {
        sanitize_non_negative_f32(v)
    } else {
        None
    }
}

impl StylePatch {
    pub const EMPTY: Self = Self::new();

    #[must_use]
    pub const fn new() -> Self {
        Self {
            bg: None,
            bg_hover: None,
            bg_pressed: None,
            bg_disabled: None,
            bg_checked: None,
            fg: None,
            fg_hover: None,
            fg_disabled: None,
            border: None,
            border_hover: None,
            border_disabled: None,
            border_selected: None,
            accent: None,
            track: None,
            thumb: None,
            thumb_on: None,
            thumb_disabled: None,
            focus_ring: None,
            radius: None,
            border_width: None,
            padding_x: None,
            padding_y: None,
            height: None,
            size: None,
        }
    }

    #[must_use]
    pub const fn merge(self, fallback: Self) -> Self {
        Self {
            bg: or_token(self.bg, fallback.bg),
            bg_hover: or_token(self.bg_hover, fallback.bg_hover),
            bg_pressed: or_token(self.bg_pressed, fallback.bg_pressed),
            bg_disabled: or_token(self.bg_disabled, fallback.bg_disabled),
            bg_checked: or_token(self.bg_checked, fallback.bg_checked),
            fg: or_token(self.fg, fallback.fg),
            fg_hover: or_token(self.fg_hover, fallback.fg_hover),
            fg_disabled: or_token(self.fg_disabled, fallback.fg_disabled),
            border: or_token(self.border, fallback.border),
            border_hover: or_token(self.border_hover, fallback.border_hover),
            border_disabled: or_token(self.border_disabled, fallback.border_disabled),
            border_selected: or_token(self.border_selected, fallback.border_selected),
            accent: or_token(self.accent, fallback.accent),
            track: or_token(self.track, fallback.track),
            thumb: or_token(self.thumb, fallback.thumb),
            thumb_on: or_token(self.thumb_on, fallback.thumb_on),
            thumb_disabled: or_token(self.thumb_disabled, fallback.thumb_disabled),
            focus_ring: or_token(self.focus_ring, fallback.focus_ring),
            radius: or_f32(self.radius, fallback.radius),
            border_width: or_f32(self.border_width, fallback.border_width),
            padding_x: or_f32(self.padding_x, fallback.padding_x),
            padding_y: or_f32(self.padding_y, fallback.padding_y),
            height: or_f32(self.height, fallback.height),
            size: or_f32(self.size, fallback.size),
        }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.bg.is_none()
            && self.bg_hover.is_none()
            && self.bg_pressed.is_none()
            && self.bg_disabled.is_none()
            && self.bg_checked.is_none()
            && self.fg.is_none()
            && self.fg_hover.is_none()
            && self.fg_disabled.is_none()
            && self.border.is_none()
            && self.border_hover.is_none()
            && self.border_disabled.is_none()
            && self.border_selected.is_none()
            && self.accent.is_none()
            && self.track.is_none()
            && self.thumb.is_none()
            && self.thumb_on.is_none()
            && self.thumb_disabled.is_none()
            && self.focus_ring.is_none()
            && self.radius.is_none()
            && self.border_width.is_none()
            && self.padding_x.is_none()
            && self.padding_y.is_none()
            && self.height.is_none()
            && self.size.is_none()
    }

    #[must_use]
    pub const fn with_bg(mut self, token: Token) -> Self {
        self.bg = Some(token);
        self
    }

    #[must_use]
    pub const fn with_bg_hover(mut self, token: Token) -> Self {
        self.bg_hover = Some(token);
        self
    }

    #[must_use]
    pub const fn with_bg_pressed(mut self, token: Token) -> Self {
        self.bg_pressed = Some(token);
        self
    }

    #[must_use]
    pub const fn with_bg_disabled(mut self, token: Token) -> Self {
        self.bg_disabled = Some(token);
        self
    }

    #[must_use]
    pub const fn with_bg_checked(mut self, token: Token) -> Self {
        self.bg_checked = Some(token);
        self
    }

    #[must_use]
    pub const fn with_fg(mut self, token: Token) -> Self {
        self.fg = Some(token);
        self
    }

    #[must_use]
    pub const fn with_fg_hover(mut self, token: Token) -> Self {
        self.fg_hover = Some(token);
        self
    }

    #[must_use]
    pub const fn with_fg_disabled(mut self, token: Token) -> Self {
        self.fg_disabled = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border(mut self, token: Token) -> Self {
        self.border = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border_hover(mut self, token: Token) -> Self {
        self.border_hover = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border_disabled(mut self, token: Token) -> Self {
        self.border_disabled = Some(token);
        self
    }

    #[must_use]
    pub const fn with_border_selected(mut self, token: Token) -> Self {
        self.border_selected = Some(token);
        self
    }

    #[must_use]
    pub const fn with_accent(mut self, token: Token) -> Self {
        self.accent = Some(token);
        self
    }

    #[must_use]
    pub const fn with_track(mut self, token: Token) -> Self {
        self.track = Some(token);
        self
    }

    #[must_use]
    pub const fn with_thumb(mut self, token: Token) -> Self {
        self.thumb = Some(token);
        self
    }

    #[must_use]
    pub const fn with_thumb_on(mut self, token: Token) -> Self {
        self.thumb_on = Some(token);
        self
    }

    #[must_use]
    pub const fn with_thumb_disabled(mut self, token: Token) -> Self {
        self.thumb_disabled = Some(token);
        self
    }

    #[must_use]
    pub const fn with_focus_ring(mut self, token: Token) -> Self {
        self.focus_ring = Some(token);
        self
    }

    #[must_use]
    pub const fn with_radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }

    #[must_use]
    pub const fn with_border_width(mut self, border_width: f32) -> Self {
        self.border_width = Some(border_width);
        self
    }

    #[must_use]
    pub const fn with_padding_x(mut self, padding_x: f32) -> Self {
        self.padding_x = Some(padding_x);
        self
    }

    #[must_use]
    pub const fn with_padding_y(mut self, padding_y: f32) -> Self {
        self.padding_y = Some(padding_y);
        self
    }

    #[must_use]
    pub const fn with_height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    #[must_use]
    pub const fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    #[must_use]
    pub const fn sanitized(self) -> Self {
        self.merge(Self::EMPTY)
    }

    #[must_use]
    pub const fn from_resolved(patch: ResolvedWidgetStylePatch) -> Self {
        Self {
            bg: patch.bg,
            bg_hover: patch.bg_hover,
            bg_pressed: patch.bg_pressed,
            bg_disabled: patch.bg_disabled,
            bg_checked: patch.bg_checked,
            fg: patch.fg,
            fg_hover: patch.fg_hover,
            fg_disabled: patch.fg_disabled,
            border: patch.border,
            border_hover: patch.border_hover,
            border_disabled: patch.border_disabled,
            border_selected: patch.border_selected,
            accent: patch.accent,
            track: patch.track,
            thumb: patch.thumb,
            thumb_on: patch.thumb_on,
            thumb_disabled: patch.thumb_disabled,
            focus_ring: patch.focus_ring,
            radius: patch.radius,
            border_width: patch.border_width,
            padding_x: patch.padding_x,
            padding_y: patch.padding_y,
            height: patch.height,
            size: patch.size,
        }
        .sanitized()
    }
}

impl From<ResolvedWidgetStylePatch> for StylePatch {
    fn from(patch: ResolvedWidgetStylePatch) -> Self {
        Self::from_resolved(patch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetStyleKind {
    Button,
    Checkbox,
    Switch,
    Radio,
    Segmented,
    Progress,
    Card,
    TextInput,
    Tabs,
    FloatingPanel,
    CanvasToolbar,
    Dialog,
    ListBox,
    Dropdown,
    Slider,
    NavigationView,
    FormField,
    ContextMenu,
}

impl WidgetStyleKind {
    pub const COUNT: usize = 18;

    pub const ALL: [Self; Self::COUNT] = [
        Self::Button,
        Self::Checkbox,
        Self::Switch,
        Self::Radio,
        Self::Segmented,
        Self::Progress,
        Self::Card,
        Self::TextInput,
        Self::Tabs,
        Self::FloatingPanel,
        Self::CanvasToolbar,
        Self::Dialog,
        Self::ListBox,
        Self::Dropdown,
        Self::Slider,
        Self::NavigationView,
        Self::FormField,
        Self::ContextMenu,
    ];

    #[must_use]
    pub const fn to_theme_kind(self) -> ThemeWidgetKind {
        match self {
            Self::Button => ThemeWidgetKind::Button,
            Self::Checkbox => ThemeWidgetKind::Checkbox,
            Self::Switch => ThemeWidgetKind::Switch,
            Self::Radio => ThemeWidgetKind::Radio,
            Self::Segmented => ThemeWidgetKind::Segmented,
            Self::Progress => ThemeWidgetKind::Progress,
            Self::Card => ThemeWidgetKind::Card,
            Self::TextInput => ThemeWidgetKind::TextInput,
            Self::Tabs => ThemeWidgetKind::Tabs,
            Self::FloatingPanel => ThemeWidgetKind::FloatingPanel,
            Self::CanvasToolbar => ThemeWidgetKind::CanvasToolbar,
            Self::Dialog => ThemeWidgetKind::Dialog,
            Self::ListBox => ThemeWidgetKind::ListBox,
            Self::Dropdown => ThemeWidgetKind::Dropdown,
            Self::Slider => ThemeWidgetKind::Slider,
            Self::NavigationView => ThemeWidgetKind::NavigationView,
            Self::FormField => ThemeWidgetKind::FormField,
            Self::ContextMenu => ThemeWidgetKind::ContextMenu,
        }
    }

    #[must_use]
    pub const fn from_theme_kind(kind: ThemeWidgetKind) -> Self {
        match kind {
            ThemeWidgetKind::Button => Self::Button,
            ThemeWidgetKind::Checkbox => Self::Checkbox,
            ThemeWidgetKind::Switch => Self::Switch,
            ThemeWidgetKind::Radio => Self::Radio,
            ThemeWidgetKind::Segmented => Self::Segmented,
            ThemeWidgetKind::Progress => Self::Progress,
            ThemeWidgetKind::Card => Self::Card,
            ThemeWidgetKind::TextInput => Self::TextInput,
            ThemeWidgetKind::Tabs => Self::Tabs,
            ThemeWidgetKind::FloatingPanel => Self::FloatingPanel,
            ThemeWidgetKind::CanvasToolbar => Self::CanvasToolbar,
            ThemeWidgetKind::Dialog => Self::Dialog,
            ThemeWidgetKind::ListBox => Self::ListBox,
            ThemeWidgetKind::Dropdown => Self::Dropdown,
            ThemeWidgetKind::Slider => Self::Slider,
            ThemeWidgetKind::NavigationView => Self::NavigationView,
            ThemeWidgetKind::FormField => Self::FormField,
            ThemeWidgetKind::ContextMenu => Self::ContextMenu,
        }
    }
}

impl From<ThemeWidgetKind> for WidgetStyleKind {
    fn from(kind: ThemeWidgetKind) -> Self {
        Self::from_theme_kind(kind)
    }
}

impl From<WidgetStyleKind> for ThemeWidgetKind {
    fn from(kind: WidgetStyleKind) -> Self {
        kind.to_theme_kind()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WidgetStyleDefaults {
    pub button: StylePatch,
    pub checkbox: StylePatch,
    pub switch: StylePatch,
    pub radio: StylePatch,
    pub segmented: StylePatch,
    pub progress: StylePatch,
    pub card: StylePatch,
    pub text_input: StylePatch,
    pub tabs: StylePatch,
    pub floating_panel: StylePatch,
    pub canvas_toolbar: StylePatch,
    pub dialog: StylePatch,
    pub list_box: StylePatch,
    pub dropdown: StylePatch,
    pub slider: StylePatch,
    pub navigation_view: StylePatch,
    pub form_field: StylePatch,
    pub context_menu: StylePatch,
    pub tab_active_style: Option<TabActiveStyle>,
}

impl WidgetStyleDefaults {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            button: StylePatch::EMPTY,
            checkbox: StylePatch::EMPTY,
            switch: StylePatch::EMPTY,
            radio: StylePatch::EMPTY,
            segmented: StylePatch::EMPTY,
            progress: StylePatch::EMPTY,
            card: StylePatch::EMPTY,
            text_input: StylePatch::EMPTY,
            tabs: StylePatch::EMPTY,
            floating_panel: StylePatch::EMPTY,
            canvas_toolbar: StylePatch::EMPTY,
            dialog: StylePatch::EMPTY,
            list_box: StylePatch::EMPTY,
            dropdown: StylePatch::EMPTY,
            slider: StylePatch::EMPTY,
            navigation_view: StylePatch::EMPTY,
            form_field: StylePatch::EMPTY,
            context_menu: StylePatch::EMPTY,
            tab_active_style: None,
        }
    }

    #[must_use]
    pub const fn from_resolved_widget_styles(
        styles: &ResolvedWidgetStyles,
        tab_active_style: Option<TabActiveStyle>,
    ) -> Self {
        Self {
            button: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Button)),
            checkbox: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Checkbox)),
            switch: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Switch)),
            radio: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Radio)),
            segmented: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Segmented)),
            progress: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Progress)),
            card: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Card)),
            text_input: StylePatch::from_resolved(styles.get(ThemeWidgetKind::TextInput)),
            tabs: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Tabs)),
            floating_panel: StylePatch::from_resolved(styles.get(ThemeWidgetKind::FloatingPanel)),
            canvas_toolbar: StylePatch::from_resolved(styles.get(ThemeWidgetKind::CanvasToolbar)),
            dialog: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Dialog)),
            list_box: StylePatch::from_resolved(styles.get(ThemeWidgetKind::ListBox)),
            dropdown: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Dropdown)),
            slider: StylePatch::from_resolved(styles.get(ThemeWidgetKind::Slider)),
            navigation_view: StylePatch::from_resolved(styles.get(ThemeWidgetKind::NavigationView)),
            form_field: StylePatch::from_resolved(styles.get(ThemeWidgetKind::FormField)),
            context_menu: StylePatch::from_resolved(styles.get(ThemeWidgetKind::ContextMenu)),
            tab_active_style,
        }
    }

    #[must_use]
    pub const fn from_resolved_theme(theme: &ResolvedTheme) -> Self {
        Self::from_resolved_widget_styles(&theme.widgets, Some(theme.surface.tab_active_style))
    }

    #[must_use]
    pub const fn merge(self, fallback: Self) -> Self {
        Self {
            button: self.button.merge(fallback.button),
            checkbox: self.checkbox.merge(fallback.checkbox),
            switch: self.switch.merge(fallback.switch),
            radio: self.radio.merge(fallback.radio),
            segmented: self.segmented.merge(fallback.segmented),
            progress: self.progress.merge(fallback.progress),
            card: self.card.merge(fallback.card),
            text_input: self.text_input.merge(fallback.text_input),
            tabs: self.tabs.merge(fallback.tabs),
            floating_panel: self.floating_panel.merge(fallback.floating_panel),
            canvas_toolbar: self.canvas_toolbar.merge(fallback.canvas_toolbar),
            dialog: self.dialog.merge(fallback.dialog),
            list_box: self.list_box.merge(fallback.list_box),
            dropdown: self.dropdown.merge(fallback.dropdown),
            slider: self.slider.merge(fallback.slider),
            navigation_view: self.navigation_view.merge(fallback.navigation_view),
            form_field: self.form_field.merge(fallback.form_field),
            context_menu: self.context_menu.merge(fallback.context_menu),
            tab_active_style: match self.tab_active_style {
                Some(v) => Some(v),
                None => fallback.tab_active_style,
            },
        }
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.button.is_empty()
            && self.checkbox.is_empty()
            && self.switch.is_empty()
            && self.radio.is_empty()
            && self.segmented.is_empty()
            && self.progress.is_empty()
            && self.card.is_empty()
            && self.text_input.is_empty()
            && self.tabs.is_empty()
            && self.floating_panel.is_empty()
            && self.canvas_toolbar.is_empty()
            && self.dialog.is_empty()
            && self.list_box.is_empty()
            && self.dropdown.is_empty()
            && self.slider.is_empty()
            && self.navigation_view.is_empty()
            && self.form_field.is_empty()
            && self.context_menu.is_empty()
            && self.tab_active_style.is_none()
    }

    #[must_use]
    pub const fn get(&self, kind: WidgetStyleKind) -> StylePatch {
        match kind {
            WidgetStyleKind::Button => self.button,
            WidgetStyleKind::Checkbox => self.checkbox,
            WidgetStyleKind::Switch => self.switch,
            WidgetStyleKind::Radio => self.radio,
            WidgetStyleKind::Segmented => self.segmented,
            WidgetStyleKind::Progress => self.progress,
            WidgetStyleKind::Card => self.card,
            WidgetStyleKind::TextInput => self.text_input,
            WidgetStyleKind::Tabs => self.tabs,
            WidgetStyleKind::FloatingPanel => self.floating_panel,
            WidgetStyleKind::CanvasToolbar => self.canvas_toolbar,
            WidgetStyleKind::Dialog => self.dialog,
            WidgetStyleKind::ListBox => self.list_box,
            WidgetStyleKind::Dropdown => self.dropdown,
            WidgetStyleKind::Slider => self.slider,
            WidgetStyleKind::NavigationView => self.navigation_view,
            WidgetStyleKind::FormField => self.form_field,
            WidgetStyleKind::ContextMenu => self.context_menu,
        }
    }

    #[must_use]
    pub const fn with_kind(mut self, kind: WidgetStyleKind, patch: StylePatch) -> Self {
        match kind {
            WidgetStyleKind::Button => self.button = patch,
            WidgetStyleKind::Checkbox => self.checkbox = patch,
            WidgetStyleKind::Switch => self.switch = patch,
            WidgetStyleKind::Radio => self.radio = patch,
            WidgetStyleKind::Segmented => self.segmented = patch,
            WidgetStyleKind::Progress => self.progress = patch,
            WidgetStyleKind::Card => self.card = patch,
            WidgetStyleKind::TextInput => self.text_input = patch,
            WidgetStyleKind::Tabs => self.tabs = patch,
            WidgetStyleKind::FloatingPanel => self.floating_panel = patch,
            WidgetStyleKind::CanvasToolbar => self.canvas_toolbar = patch,
            WidgetStyleKind::Dialog => self.dialog = patch,
            WidgetStyleKind::ListBox => self.list_box = patch,
            WidgetStyleKind::Dropdown => self.dropdown = patch,
            WidgetStyleKind::Slider => self.slider = patch,
            WidgetStyleKind::NavigationView => self.navigation_view = patch,
            WidgetStyleKind::FormField => self.form_field = patch,
            WidgetStyleKind::ContextMenu => self.context_menu = patch,
        }
        self
    }

    #[must_use]
    pub const fn button(&self) -> StylePatch {
        self.button
    }

    #[must_use]
    pub const fn checkbox(&self) -> StylePatch {
        self.checkbox
    }

    #[must_use]
    pub const fn switch(&self) -> StylePatch {
        self.switch
    }

    #[must_use]
    pub const fn radio(&self) -> StylePatch {
        self.radio
    }

    #[must_use]
    pub const fn segmented(&self) -> StylePatch {
        self.segmented
    }

    #[must_use]
    pub const fn progress(&self) -> StylePatch {
        self.progress
    }

    #[must_use]
    pub const fn card(&self) -> StylePatch {
        self.card
    }

    #[must_use]
    pub const fn text_input(&self) -> StylePatch {
        self.text_input
    }

    #[must_use]
    pub const fn tabs(&self) -> StylePatch {
        self.tabs
    }

    #[must_use]
    pub const fn floating_panel(&self) -> StylePatch {
        self.floating_panel
    }

    #[must_use]
    pub const fn canvas_toolbar(&self) -> StylePatch {
        self.canvas_toolbar
    }

    #[must_use]
    pub const fn dialog(&self) -> StylePatch {
        self.dialog
    }

    #[must_use]
    pub const fn list_box(&self) -> StylePatch {
        self.list_box
    }

    #[must_use]
    pub const fn dropdown(&self) -> StylePatch {
        self.dropdown
    }

    #[must_use]
    pub const fn slider(&self) -> StylePatch {
        self.slider
    }

    #[must_use]
    pub const fn navigation_view(&self) -> StylePatch {
        self.navigation_view
    }

    #[must_use]
    pub const fn form_field(&self) -> StylePatch {
        self.form_field
    }

    #[must_use]
    pub const fn context_menu(&self) -> StylePatch {
        self.context_menu
    }

    #[must_use]
    pub const fn tab_active_style(&self) -> Option<TabActiveStyle> {
        self.tab_active_style
    }

    #[must_use]
    pub const fn with_button(mut self, patch: StylePatch) -> Self {
        self.button = patch;
        self
    }

    #[must_use]
    pub const fn with_checkbox(mut self, patch: StylePatch) -> Self {
        self.checkbox = patch;
        self
    }

    #[must_use]
    pub const fn with_switch(mut self, patch: StylePatch) -> Self {
        self.switch = patch;
        self
    }

    #[must_use]
    pub const fn with_radio(mut self, patch: StylePatch) -> Self {
        self.radio = patch;
        self
    }

    #[must_use]
    pub const fn with_segmented(mut self, patch: StylePatch) -> Self {
        self.segmented = patch;
        self
    }

    #[must_use]
    pub const fn with_progress(mut self, patch: StylePatch) -> Self {
        self.progress = patch;
        self
    }

    #[must_use]
    pub const fn with_card(mut self, patch: StylePatch) -> Self {
        self.card = patch;
        self
    }

    #[must_use]
    pub const fn with_text_input(mut self, patch: StylePatch) -> Self {
        self.text_input = patch;
        self
    }

    #[must_use]
    pub const fn with_tabs(mut self, patch: StylePatch) -> Self {
        self.tabs = patch;
        self
    }

    #[must_use]
    pub const fn with_floating_panel(mut self, patch: StylePatch) -> Self {
        self.floating_panel = patch;
        self
    }

    #[must_use]
    pub const fn with_canvas_toolbar(mut self, patch: StylePatch) -> Self {
        self.canvas_toolbar = patch;
        self
    }

    #[must_use]
    pub const fn with_dialog(mut self, patch: StylePatch) -> Self {
        self.dialog = patch;
        self
    }

    #[must_use]
    pub const fn with_list_box(mut self, patch: StylePatch) -> Self {
        self.list_box = patch;
        self
    }

    #[must_use]
    pub const fn with_dropdown(mut self, patch: StylePatch) -> Self {
        self.dropdown = patch;
        self
    }

    #[must_use]
    pub const fn with_slider(mut self, patch: StylePatch) -> Self {
        self.slider = patch;
        self
    }

    #[must_use]
    pub const fn with_navigation_view(mut self, patch: StylePatch) -> Self {
        self.navigation_view = patch;
        self
    }

    #[must_use]
    pub const fn with_form_field(mut self, patch: StylePatch) -> Self {
        self.form_field = patch;
        self
    }

    #[must_use]
    pub const fn with_context_menu(mut self, patch: StylePatch) -> Self {
        self.context_menu = patch;
        self
    }

    #[must_use]
    pub const fn with_tab_active_style(mut self, style: TabActiveStyle) -> Self {
        self.tab_active_style = Some(style);
        self
    }
}

#[must_use]
pub const fn resolve_four_level_token(
    local: Option<Token>,
    legacy: Option<Token>,
    default_slot: Option<Token>,
    fluent: Token,
) -> Token {
    if let Some(v) = local {
        v
    } else if let Some(v) = legacy {
        v
    } else if let Some(v) = default_slot {
        v
    } else {
        fluent
    }
}

#[must_use]
pub const fn resolve_four_level_f32(
    local: Option<f32>,
    legacy: Option<f32>,
    default_slot: Option<f32>,
    fluent: f32,
) -> f32 {
    if let Some(v) = local
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(v) = legacy
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(v) = default_slot
        && let Some(clean) = sanitize_non_negative_f32(v)
    {
        return clean;
    }
    if let Some(clean) = sanitize_non_negative_f32(fluent) {
        clean
    } else {
        0.0
    }
}

#[must_use]
pub const fn resolve_patch_with_defaults(
    local: StylePatch,
    defaults: Option<&WidgetStyleDefaults>,
    kind: WidgetStyleKind,
) -> StylePatch {
    match defaults {
        Some(table) => local.merge(table.get(kind)),
        None => local,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::button::{ButtonDesc, ButtonTokens, emit_button_with_defaults};
    use crate::checkbox::{CheckboxDesc, CheckboxTokens, emit_checkbox_with_defaults};
    use crate::containers::{CardDesc, CardTokens, emit_card_with_defaults};
    use crate::progress::{ProgressDesc, ProgressState, emit_progress_with_defaults};
    use crate::radio::{RadioDesc, RadioTokens, emit_radio_with_defaults};
    use crate::segmented::{SegmentedDesc, SegmentedTokens, emit_segmented_with_defaults};
    use crate::switch::{SwitchDesc, SwitchTokens, emit_switch_with_defaults};
    use crate::text_input::{
        TextEditState, TextInputDesc, TextInputVisual, emit_text_input_with_defaults,
    };
    use crate::{ControlState, PointerPhase};
    use unbound_math::Rect;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn style_patch_is_copy_and_merge_respects_priority() {
        assert_copy::<StylePatch>();
        assert_copy::<WidgetStyleDefaults>();
        assert_copy::<WidgetStyleKind>();

        assert!(StylePatch::default().is_empty());
        let fallback = StylePatch::new()
            .with_bg(Token::CARD_BG)
            .with_fg(Token::TEXT_PRIMARY)
            .with_radius(8.0);
        let local = StylePatch::new()
            .with_bg(Token::custom(1))
            .with_radius(12.0);
        assert!(!local.is_empty());

        let merged = local.merge(fallback);
        assert_eq!(merged.bg, Some(Token::custom(1)));
        assert_eq!(merged.fg, Some(Token::TEXT_PRIMARY));
        assert_eq!(merged.radius, Some(12.0));
        assert_eq!(merged.border, None);
    }

    #[test]
    fn widget_style_defaults_stores_all_eight_slots_independently() {
        let p_btn = StylePatch::new().with_bg(Token::custom(1));
        let p_chk = StylePatch::new().with_bg(Token::custom(2));
        let p_sw = StylePatch::new().with_track(Token::custom(3));
        let p_rad = StylePatch::new().with_thumb(Token::custom(4));
        let p_seg = StylePatch::new().with_bg_checked(Token::custom(5));
        let p_prg = StylePatch::new().with_accent(Token::custom(6));
        let p_crd = StylePatch::new().with_radius(14.0);
        let p_txt = StylePatch::new().with_border(Token::custom(7));

        let table = WidgetStyleDefaults::new()
            .with_button(p_btn)
            .with_checkbox(p_chk)
            .with_switch(p_sw)
            .with_radio(p_rad)
            .with_segmented(p_seg)
            .with_progress(p_prg)
            .with_card(p_crd)
            .with_text_input(p_txt);

        assert_eq!(table.button(), p_btn);
        assert_eq!(table.checkbox(), p_chk);
        assert_eq!(table.switch(), p_sw);
        assert_eq!(table.radio(), p_rad);
        assert_eq!(table.segmented(), p_seg);
        assert_eq!(table.progress(), p_prg);
        assert_eq!(table.card(), p_crd);
        assert_eq!(table.text_input(), p_txt);

        assert_eq!(table.get(WidgetStyleKind::Button), p_btn);
        assert_eq!(table.get(WidgetStyleKind::Checkbox), p_chk);
        assert_eq!(table.get(WidgetStyleKind::Switch), p_sw);
        assert_eq!(table.get(WidgetStyleKind::Radio), p_rad);
        assert_eq!(table.get(WidgetStyleKind::Segmented), p_seg);
        assert_eq!(table.get(WidgetStyleKind::Progress), p_prg);
        assert_eq!(table.get(WidgetStyleKind::Card), p_crd);
        assert_eq!(table.get(WidgetStyleKind::TextInput), p_txt);

        let p_tabs = StylePatch::new().with_bg(Token::custom(8));
        let p_panel = StylePatch::new().with_radius(12.0);
        let p_bar = StylePatch::new().with_border(Token::custom(9));
        let extended = table
            .with_tabs(p_tabs)
            .with_floating_panel(p_panel)
            .with_canvas_toolbar(p_bar)
            .with_tab_active_style(TabActiveStyle::TranslucentAccentBorder);
        assert_eq!(extended.tabs(), p_tabs);
        assert_eq!(extended.floating_panel(), p_panel);
        assert_eq!(extended.canvas_toolbar(), p_bar);
        assert_eq!(extended.get(WidgetStyleKind::Tabs), p_tabs);
        assert_eq!(extended.get(WidgetStyleKind::FloatingPanel), p_panel);
        assert_eq!(extended.get(WidgetStyleKind::CanvasToolbar), p_bar);
        assert_eq!(
            extended.tab_active_style(),
            Some(TabActiveStyle::TranslucentAccentBorder)
        );
    }

    #[test]
    fn four_level_resolution_follows_deterministic_precedence() {
        let local = Token::custom(1);
        let legacy = Token::custom(2);
        let default = Token::custom(3);
        let fluent = Token::PRIMARY;

        assert_eq!(
            resolve_four_level_token(Some(local), Some(legacy), Some(default), fluent),
            local
        );
        assert_eq!(
            resolve_four_level_token(None, Some(legacy), Some(default), fluent),
            legacy
        );
        assert_eq!(
            resolve_four_level_token(None, None, Some(default), fluent),
            default
        );
        assert_eq!(resolve_four_level_token(None, None, None, fluent), fluent);

        assert_eq!(
            resolve_four_level_f32(Some(10.0), Some(8.0), Some(6.0), 4.0),
            10.0
        );
        assert_eq!(resolve_four_level_f32(None, Some(8.0), Some(6.0), 4.0), 8.0);
        assert_eq!(resolve_four_level_f32(None, None, Some(6.0), 4.0), 6.0);
        assert_eq!(resolve_four_level_f32(None, None, None, 4.0), 4.0);

        assert_eq!(
            resolve_four_level_f32(Some(f32::NAN), Some(8.0), Some(6.0), 4.0),
            8.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::INFINITY), Some(-2.0), Some(6.0), 4.0),
            6.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::NEG_INFINITY), Some(f32::NAN), Some(-1.0), 4.0),
            4.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(f32::NAN), None, None, -5.0),
            0.0
        );
        assert_eq!(
            resolve_four_level_f32(Some(-0.0), None, None, 4.0).to_bits(),
            0.0_f32.to_bits()
        );

        let dirty = StylePatch::new()
            .with_radius(f32::NAN)
            .with_border_width(-1.5)
            .with_padding_x(f32::INFINITY)
            .with_padding_y(f32::NEG_INFINITY)
            .with_height(32.0)
            .with_size(-0.0);
        let clean = dirty.sanitized();
        assert_eq!(clean.radius, None);
        assert_eq!(clean.border_width, None);
        assert_eq!(clean.padding_x, None);
        assert_eq!(clean.padding_y, None);
        assert_eq!(clean.height, Some(32.0));
        assert_eq!(clean.size.map(f32::to_bits), Some(0.0_f32.to_bits()));
    }

    #[test]
    fn button_respects_four_level_priority_and_falls_back_to_fluent() {
        let rect = Rect::new(0.0, 0.0, 120.0, 36.0);
        let base_tokens = ButtonDesc::new(rect, "OK").tokens();

        let out_fluent = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK"),
            ControlState::default(),
            &mut [],
            None,
        );
        assert_eq!(
            out_fluent.primitives[0].fill_token_or_uv,
            base_tokens.fill.raw() as u32
        );

        let defaults = WidgetStyleDefaults::new().with_button(
            StylePatch::new()
                .with_bg(Token::custom(10))
                .with_border(Token::custom(11)),
        );
        let out_default = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK"),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_default.primitives[0].fill_token_or_uv,
            Token::custom(10).raw() as u32
        );
        assert_eq!(
            out_default.primitives[0].border_token_or_tex,
            Token::custom(11).raw() as u32
        );

        let legacy = ButtonTokens {
            fill: Token::custom(20),
            border: Token::custom(21),
            ..base_tokens
        };
        let out_legacy = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK").with_tokens(legacy),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_legacy.primitives[0].fill_token_or_uv,
            Token::custom(20).raw() as u32
        );
        assert_eq!(
            out_legacy.primitives[0].border_token_or_tex,
            Token::custom(21).raw() as u32
        );

        let out_local = emit_button_with_defaults(
            1,
            &ButtonDesc::new(rect, "OK")
                .with_tokens(legacy)
                .with_style_patch(StylePatch::new().with_bg(Token::custom(30))),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            out_local.primitives[0].fill_token_or_uv,
            Token::custom(30).raw() as u32
        );
        assert_eq!(
            out_local.primitives[0].border_token_or_tex,
            Token::custom(21).raw() as u32
        );
    }

    #[test]
    fn checkbox_switch_radio_apply_style_patch_and_defaults() {
        let rect = Rect::new(0.0, 0.0, 180.0, 32.0);

        let chk_defaults = WidgetStyleDefaults::new().with_checkbox(
            StylePatch::new()
                .with_bg(Token::custom(40))
                .with_border(Token::custom(41)),
        );
        let chk_fluent = emit_checkbox_with_defaults(
            1,
            &CheckboxDesc::new(rect, "A"),
            ControlState::default(),
            &[],
            &[],
            CheckboxTokens::standard(),
            None,
        );
        assert_eq!(
            chk_fluent.primitives[0].fill_token_or_uv,
            CheckboxTokens::standard().box_empty.raw() as u32
        );
        let chk_patched = emit_checkbox_with_defaults(
            1,
            &CheckboxDesc::new(rect, "A")
                .with_style_patch(StylePatch::new().with_bg(Token::custom(42))),
            ControlState::default(),
            &[],
            &[],
            CheckboxTokens::standard(),
            Some(&chk_defaults),
        );
        assert_eq!(
            chk_patched.primitives[0].fill_token_or_uv,
            Token::custom(42).raw() as u32
        );
        assert_eq!(
            chk_patched.primitives[0].border_token_or_tex,
            Token::custom(41).raw() as u32
        );

        let sw_defaults = WidgetStyleDefaults::new().with_switch(
            StylePatch::new()
                .with_track(Token::custom(50))
                .with_thumb(Token::custom(51)),
        );
        let sw_fluent = emit_switch_with_defaults(
            1,
            &SwitchDesc::new(rect, "S"),
            ControlState::default(),
            &[],
            SwitchTokens::standard(),
            None,
        );
        assert_eq!(
            sw_fluent.primitives[0].fill_token_or_uv,
            SwitchTokens::standard().track.raw() as u32
        );
        let sw_patched = emit_switch_with_defaults(
            1,
            &SwitchDesc::new(rect, "S")
                .with_style_patch(StylePatch::new().with_track(Token::custom(52))),
            ControlState::default(),
            &[],
            SwitchTokens::standard(),
            Some(&sw_defaults),
        );
        assert_eq!(
            sw_patched.primitives[0].fill_token_or_uv,
            Token::custom(52).raw() as u32
        );
        assert_eq!(
            sw_patched.primitives[1].fill_token_or_uv,
            Token::custom(51).raw() as u32
        );

        let rad_defaults = WidgetStyleDefaults::new().with_radio(
            StylePatch::new()
                .with_bg(Token::custom(60))
                .with_thumb(Token::custom(61)),
        );
        let rad_fluent = emit_radio_with_defaults(
            1,
            &RadioDesc::new(rect, "R").with_selected(true),
            ControlState::default(),
            &[],
            RadioTokens::standard(),
            None,
        );
        assert_eq!(
            rad_fluent.primitives[0].fill_token_or_uv,
            RadioTokens::standard().circle.raw() as u32
        );
        let rad_patched = emit_radio_with_defaults(
            1,
            &RadioDesc::new(rect, "R")
                .with_selected(true)
                .with_style_patch(StylePatch::new().with_bg(Token::custom(62))),
            ControlState::default(),
            &[],
            RadioTokens::standard(),
            Some(&rad_defaults),
        );
        assert_eq!(
            rad_patched.primitives[0].fill_token_or_uv,
            Token::custom(62).raw() as u32
        );
        assert_eq!(
            rad_patched.primitives[1].fill_token_or_uv,
            Token::custom(61).raw() as u32
        );
    }

    #[test]
    fn segmented_progress_card_text_input_apply_style_patch_and_defaults() {
        let rect = Rect::new(0.0, 0.0, 240.0, 36.0);

        let seg_defaults = WidgetStyleDefaults::new().with_segmented(
            StylePatch::new()
                .with_bg(Token::custom(70))
                .with_border(Token::custom(71)),
        );
        let seg_fluent = emit_segmented_with_defaults(
            1,
            &SegmentedDesc::new(rect, &["A", "B"]),
            ControlState::default(),
            None,
        );
        assert_eq!(
            seg_fluent.primitives[0].fill_token_or_uv,
            SegmentedTokens::standard().frame.raw() as u32
        );
        let seg_patched = emit_segmented_with_defaults(
            1,
            &SegmentedDesc::new(rect, &["A", "B"])
                .with_style_patch(StylePatch::new().with_bg(Token::custom(72))),
            ControlState::default(),
            Some(&seg_defaults),
        );
        assert_eq!(
            seg_patched.primitives[0].fill_token_or_uv,
            Token::custom(72).raw() as u32
        );
        assert_eq!(
            seg_patched.primitives[0].border_token_or_tex,
            Token::custom(71).raw() as u32
        );

        let prg_defaults = WidgetStyleDefaults::new().with_progress(
            StylePatch::new()
                .with_track(Token::custom(80))
                .with_accent(Token::custom(81)),
        );
        let mut pstate = ProgressState::new();
        pstate.jump_to(0.5);
        let prg_fluent = emit_progress_with_defaults(&ProgressDesc::new(rect), &pstate, None);
        assert_eq!(
            prg_fluent.primitives[0].fill_token_or_uv,
            Token::CONTROL_TRACK_STROKE.raw() as u32
        );
        assert_eq!(
            prg_fluent.primitives[1].fill_token_or_uv,
            Token::PRIMARY.raw() as u32
        );
        let prg_patched = emit_progress_with_defaults(
            &ProgressDesc::new(rect)
                .with_style_patch(StylePatch::new().with_accent(Token::custom(82))),
            &pstate,
            Some(&prg_defaults),
        );
        assert_eq!(
            prg_patched.primitives[0].fill_token_or_uv,
            Token::custom(80).raw() as u32
        );
        assert_eq!(
            prg_patched.primitives[1].fill_token_or_uv,
            Token::custom(82).raw() as u32
        );

        let card_defaults = WidgetStyleDefaults::new().with_card(
            StylePatch::new()
                .with_bg(Token::custom(90))
                .with_radius(14.0),
        );
        let card_fluent =
            emit_card_with_defaults(&CardDesc::new(rect), CardTokens::standard(), None);
        assert_eq!(
            card_fluent.surfaces[0].corner_radii,
            [crate::containers::CARD_RADIUS; 4]
        );
        let card_patched = emit_card_with_defaults(
            &CardDesc::new(rect).with_style_patch(StylePatch::new().with_border(Token::custom(91))),
            CardTokens::standard(),
            Some(&card_defaults),
        );
        assert_eq!(card_patched.surfaces[0].corner_radii, [14.0; 4]);
        assert_eq!(
            card_patched.surfaces[0].fill_override,
            Some(Token::custom(90))
        );
        assert_eq!(
            card_patched.surfaces[0].border_override,
            Some(Token::custom(91))
        );

        let txt_defaults = WidgetStyleDefaults::new().with_text_input(
            StylePatch::new()
                .with_bg(Token::custom(100))
                .with_border(Token::custom(101)),
        );
        let edit = TextEditState::new();
        let visual = TextInputVisual::default();
        let txt_fluent = emit_text_input_with_defaults(
            1,
            &TextInputDesc::new(rect),
            ControlState::default(),
            &edit,
            &visual,
            &mut [],
            None,
        );
        assert_eq!(
            txt_fluent.primitives[0].fill_token_or_uv,
            Token::CONTROL_FILL.raw() as u32
        );
        assert_eq!(
            txt_fluent.primitives[0].border_token_or_tex,
            Token::CONTROL_STROKE.raw() as u32
        );
        let txt_patched = emit_text_input_with_defaults(
            1,
            &TextInputDesc::new(rect)
                .with_style_patch(StylePatch::new().with_bg_hover(Token::custom(102))),
            ControlState {
                phase: PointerPhase::Hovered,
                ..ControlState::default()
            },
            &edit,
            &visual,
            &mut [],
            Some(&txt_defaults),
        );
        assert_eq!(
            txt_patched.primitives[0].fill_token_or_uv,
            Token::custom(102).raw() as u32
        );
        assert_eq!(
            txt_patched.primitives[0].border_token_or_tex,
            Token::custom(101).raw() as u32
        );
    }

    #[test]
    fn all_eighteen_widget_style_kinds_round_trip_and_zero_alloc_from_resolved_theme() {
        assert_eq!(WidgetStyleKind::COUNT, ThemeWidgetKind::COUNT);
        assert_eq!(WidgetStyleKind::ALL.len(), 18);
        for (idx, kind) in WidgetStyleKind::ALL.into_iter().enumerate() {
            let theme_kind = kind.to_theme_kind();
            assert_eq!(ThemeWidgetKind::ALL[idx], theme_kind);
            assert_eq!(WidgetStyleKind::from_theme_kind(theme_kind), kind);
            assert_eq!(WidgetStyleKind::from(theme_kind), kind);
            assert_eq!(ThemeWidgetKind::from(kind), theme_kind);
        }

        let mut file = unbound_theme::ThemeFile::new(unbound_theme::ThemeMeta::new(
            "m3-t4-all-17",
            "M3-T4 All 17",
        ));
        for (idx, kind) in ThemeWidgetKind::ALL.into_iter().enumerate() {
            let patch = unbound_theme::ThemeWidgetStylePatch {
                bg: Some(format!("CUSTOM_{}", idx + 1)),
                border: Some(format!("CUSTOM_{}", idx + 40)),
                radius: Some(6.0 + (idx % 5) as f32),
                ..unbound_theme::ThemeWidgetStylePatch::default()
            };
            file.widgets.insert(kind.name().to_owned(), patch);
        }
        let resolve_ctx = unbound_theme::ThemeResolveContext::new(
            unbound_theme::AccessibilityContext::new(unbound_theme::ThemeKind::Dark, true),
            unbound_theme::CornerContext::default(),
            1.0,
        );
        let (resolved, _) = unbound_theme::resolve_theme_file(
            &file,
            &unbound_theme::ThemeSet::default_set(),
            resolve_ctx,
        );
        let defaults = WidgetStyleDefaults::from_resolved_theme(&resolved);
        assert!(!defaults.is_empty());
        for (idx, kind) in WidgetStyleKind::ALL.into_iter().enumerate() {
            let slot = defaults.get(kind);
            assert_eq!(slot.bg, Some(Token::custom((idx + 1) as u8)));
            assert_eq!(slot.border, Some(Token::custom((idx + 40) as u8)));
            assert_eq!(slot.radius, Some(6.0 + (idx % 5) as f32));
        }

        let rect = Rect::new(0.0, 0.0, 320.0, 180.0);
        let dialog_out = crate::alert_dialog::emit_alert_dialog_with_defaults(
            10,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &crate::alert_dialog::AlertDialogDesc::new(rect, "Confirm"),
            &[],
            ControlState::default(),
            Some(&defaults),
        );
        let dialog_chrome = dialog_out.output.overlays[0]
            .surface_chrome
            .expect("alert dialog chrome");
        assert_eq!(dialog_chrome.fill_override, defaults.dialog().bg);
        assert_eq!(dialog_chrome.border_override, defaults.dialog().border);

        let modal_out = crate::modal::emit_modal_with_defaults(
            11,
            Rect::new(0.0, 0.0, 800.0, 600.0),
            &crate::modal::ModalDesc::new(rect),
            unbound_input::ScopeId::from_raw(11),
            ControlState::default(),
            Some(&defaults),
        );
        assert_eq!(
            modal_out.output.surfaces[0].fill_override,
            defaults.dialog().bg
        );
        assert_eq!(
            modal_out.output.surfaces[0].border_override,
            defaults.dialog().border
        );

        let lb_out = crate::list_box::emit_list_box_with_defaults(
            12,
            &crate::list_box::ListBoxDesc::new(rect, ["A", "B"]),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            lb_out.primitives[0].fill_token_or_uv,
            defaults.list_box().bg.unwrap().raw() as u32
        );
        assert_eq!(
            lb_out.primitives[0].border_token_or_tex,
            defaults.list_box().border.unwrap().raw() as u32
        );

        let select_out = crate::select::emit_select_with_defaults(
            13,
            &crate::select::SelectDesc::new(
                Rect::new(0.0, 0.0, 180.0, 32.0),
                vec!["One".to_owned()],
            ),
            &crate::select::SelectState::default(),
            ControlState::default(),
            &[],
            Some(&defaults),
        );
        assert_eq!(
            select_out.primitives[0].fill_token_or_uv,
            defaults.dropdown().bg.unwrap().raw() as u32
        );
        assert_eq!(
            select_out.primitives[0].border_token_or_tex,
            defaults.dropdown().border.unwrap().raw() as u32
        );

        let combo_out = crate::combobox::emit_combobox_trigger_with_defaults(
            14,
            &crate::combobox::ComboboxDesc::new(
                Rect::new(0.0, 0.0, 180.0, 32.0),
                vec![crate::combobox::ComboItem::new("alpha", "Alpha")],
            ),
            &crate::combobox::ComboboxState::default(),
            ControlState::default(),
            &mut [],
            Some(&defaults),
        );
        assert_eq!(
            combo_out.primitives[0].fill_token_or_uv,
            defaults.dropdown().bg.unwrap().raw() as u32
        );
        assert_eq!(
            combo_out.primitives[1].border_token_or_tex,
            defaults.dropdown().border.unwrap().raw() as u32
        );

        let slider_defaults = WidgetStyleDefaults::new().with_slider(
            StylePatch::new()
                .with_track(Token::custom(71))
                .with_accent(Token::custom(72))
                .with_thumb(Token::custom(73)),
        );
        let slider_out = crate::slider::emit_slider_with_defaults(
            15,
            &crate::slider::SliderDesc::new(Rect::new(0.0, 0.0, 200.0, 32.0), "Vol", 0.5, 0.0, 1.0),
            ControlState::default(),
            &[],
            crate::slider::SliderTokens::standard(),
            Some(&slider_defaults),
        );
        assert_eq!(
            slider_out.primitives[0].fill_token_or_uv,
            Token::custom(71).raw() as u32
        );
        assert_eq!(
            slider_out.primitives[1].fill_token_or_uv,
            Token::custom(72).raw() as u32
        );

        let card_out = crate::settings_card::emit_settings_card_with_defaults(
            16,
            &crate::settings_card::SettingsCardDesc::new(Rect::new(0.0, 0.0, 320.0, 64.0), "Theme"),
            ControlState::default(),
            &[],
            &[],
            &[],
            Some(&defaults),
        );
        assert_eq!(card_out.surfaces[0].fill_override, defaults.card().bg);
        assert_eq!(card_out.surfaces[0].border_override, defaults.card().border);

        let field = crate::form::FormField::new(
            17,
            crate::form::FormFieldDesc::new("Name").help("Required field"),
        );
        let field_layout = crate::form::FormFieldLayout {
            key: 17,
            label: Rect::new(0.0, 0.0, 120.0, 20.0),
            input: Rect::new(0.0, 22.0, 200.0, 32.0),
            message: Rect::new(0.0, 56.0, 200.0, 20.0),
        };
        let msg_out = crate::form::emit_form_message_with_defaults(
            &field,
            &field_layout,
            Some("Invalid"),
            &mut [],
            720,
            Some(&defaults),
        );
        assert_eq!(
            msg_out.primitives[0].fill_token_or_uv,
            defaults.form_field().bg.unwrap().raw() as u32
        );
    }
}
