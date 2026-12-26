pub mod weight {
    pub const REGULAR: u16 = 400;
    pub const SEMIBOLD: u16 = 600;
}

pub mod font_size {
    pub const DISPLAY: f32 = 68.0;
    pub const TITLE: f32 = 28.0;
    pub const PAGE_TITLE: f32 = 28.0;
    pub const TITLE_LARGE: f32 = 20.0;
    pub const SUBTITLE: f32 = 16.0;
    pub const BODY_STRONG: f32 = 14.0;
    pub const BODY: f32 = 14.0;
    pub const CAPTION: f32 = 12.0;
    pub const MICRO: f32 = 11.0;
}

pub mod geometry {
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CARD_RADIUS: f32 = crate::corner::CornerRole::Card.base_radius();
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CONTROL_RADIUS: f32 = crate::corner::CornerRole::Control.base_radius();
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const NAV_RADIUS: f32 = crate::corner::CornerRole::Nav.base_radius();
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const CAPSULE_RADIUS: f32 = crate::corner::CornerRole::Capsule.base_radius();

    pub const NAV_ITEM_HEIGHT: f32 = 34.0;
    pub const NAV_ICON_SIZE: f32 = 16.0;
    pub const SETTINGS_NAV_ICON_SIZE: f32 = 20.0;
    pub const NAV_ICON_GAP: f32 = 12.0;
    pub const NAV_PADDING_X: f32 = 8.0;
    pub const SETTINGS_SIDEBAR_PADDING_X: f32 = 12.0;
    pub const SETTINGS_SIDEBAR_SEPARATOR_HEIGHT: f32 = 9.0;
    pub const SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT: f32 = 24.0;
    pub const NAV_INDICATOR_WIDTH: f32 = 3.0;

    pub const PIVOT_HEIGHT: f32 = 40.0;
    pub const PIVOT_GAP: f32 = 24.0;
    pub const PIVOT_INDICATOR_HEIGHT: f32 = 2.0;
    pub const PIVOT_LABEL_PADDING: f32 = 12.0;

    pub const CARD_PADDING: f32 = 16.0;
    pub const CARD_GAP: f32 = 12.0;
    pub const PAGE_PADDING: f32 = 32.0;
    pub const PAGE_GAP: f32 = 24.0;
    pub const READABLE_FORM_MAX_WIDTH: f32 = 1000.0;

    pub const TOGGLE_TRACK_W: f32 = 40.0;
    pub const TOGGLE_TRACK_H: f32 = 20.0;
    pub const TOGGLE_THUMB: f32 = 12.0;

    pub const BUTTON_HEIGHT: f32 = 32.0;
    pub const BUTTON_HEIGHT_SM: f32 = 28.0;
    pub const BUTTON_PADDING_X: f32 = 12.0;
    pub const INPUT_HEIGHT: f32 = 32.0;

    pub const SETTINGS_ROW_ICON_INSET: f32 = 17.0;
    pub const SETTINGS_ROW_ICON_SLOT_WIDTH: f32 = 24.0;
    pub const SETTINGS_ROW_ICON_SLOT_HEIGHT: f32 = 20.0;
    pub const SETTINGS_ROW_ICON_SIZE: f32 = 20.0;
    pub const SETTINGS_ROW_ICON_GAP: f32 = 18.0;
    pub const SETTINGS_ROW_TEXT_INSET: f32 =
        SETTINGS_ROW_ICON_INSET + SETTINGS_ROW_ICON_SLOT_WIDTH + SETTINGS_ROW_ICON_GAP;
    pub const SETTINGS_ICONLESS_TEXT_INSET: f32 = 17.0;
    pub const SETTINGS_CARD_MIN_HEIGHT: f32 = 69.0;
    pub const SETTINGS_CARD_TOGGLE_MIN_HEIGHT: f32 = 70.0;
    pub const SETTINGS_EXPANDER_HEADER_HEIGHT: f32 = 68.0;
    pub const SETTINGS_EXPANDER_DIVIDER_THICKNESS: f32 = 1.0;
    pub const SETTINGS_EXPANDER_ITEM_HEIGHT: f32 = 50.0;
    pub const SETTINGS_TRAILING_INSET: f32 = 17.0;
    pub const SETTINGS_TRAILING_CHEVRON_OFFSET: f32 = 28.0;
    pub const SETTINGS_TRAILING_EXPANDER_INSET: f32 =
        SETTINGS_TRAILING_INSET + SETTINGS_TRAILING_CHEVRON_OFFSET;
    pub const SETTINGS_TRAILING_CHEVRON_GAP: f32 = 4.0;
    pub const SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE: f32 = 32.0;
    pub const SETTINGS_SELECT_WIDTH: f32 = 200.0;
    pub const SETTINGS_SLIDER_WIDTH: f32 = 180.0;
    pub const SETTINGS_INPUT_WIDTH: f32 = 200.0;
    pub const SETTINGS_BUTTON_MIN_WIDTH: f32 = 90.0;
    pub const SETTINGS_SECTION_GAP: f32 = 32.0;
    pub const SETTINGS_SECTION_HEADER_GAP: f32 = 8.0;
    pub const SETTINGS_NAV_COLLAPSE_BREAKPOINT: f32 = 900.0;
    pub const SETTINGS_PAGE_PADDING_WIDE: f32 = 36.0;
    pub const SETTINGS_PAGE_PADDING_NARROW: f32 = 16.0;
    pub const COLOR_SWATCH_SIZE: f32 = 48.0;
    pub const COLOR_SWATCH_GAP: f32 = 4.0;

    pub const TAB_STRIP_HEIGHT: f32 = 48.0;
    pub const TAB_SHELL_ITEM_HEIGHT: f32 = 38.0;
    pub const ADDRESS_BAR_HEIGHT: f32 = 36.0;
    pub const TREE_ICON_GAP: f32 = 10.0;
    pub const TREE_DIVIDER_HEIGHT: f32 = 14.0;
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const ITEM_SELECTED_RADIUS: f32 = crate::corner::CornerRole::ItemSelected.base_radius();
    pub const SETTINGS_CARD_STACK_GAP: f32 = 3.0;
    pub const SETTINGS_CARD_VISUAL_GAP: f32 = SETTINGS_CARD_STACK_GAP + 2.0;
    pub const SETTINGS_UPDATE_HERO_ICON_SIZE: f32 = 96.0;
    pub const SETTINGS_UPDATE_HERO_ICON_GAP: f32 = 18.0;
    pub const SETTINGS_UPDATE_HERO_TITLE_SIZE: f32 = 18.0;
    pub const SETTINGS_UPDATE_HERO_SUBTITLE_SIZE: f32 = 14.0;
    pub const SETTINGS_UPDATE_HERO_BUTTON_WIDTH: f32 = 136.0;
    pub const SETTINGS_UPDATE_HERO_BUTTON_HEIGHT: f32 = 32.0;
    pub const SETTINGS_UPDATE_HERO_PROGRESS_WIDTH: f32 = 293.0;
    pub const SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT: f32 = 3.0;
    pub const SETTINGS_UPDATE_HERO_BOTTOM_GAP: f32 = 14.0;
    pub const SETTINGS_HERO_MEDIA_WIDTH: f32 = 112.0;
    pub const SETTINGS_HERO_MEDIA_HEIGHT: f32 = 82.0;
    pub const SETTINGS_LIST_SEARCH_WIDTH: f32 = 367.0;
    pub const SETTINGS_LIST_SEARCH_HEIGHT: f32 = 32.0;
    pub const SETTINGS_LIST_TOOLBAR_ROW_GAP: f32 = 26.0;
    pub const SETTINGS_LIST_TOOLBAR_BOTTOM_GAP: f32 = 10.0;
    pub const SETTINGS_LIST_ITEM_ICON_SIZE: f32 = 24.0;
    pub const SETTINGS_LIST_ITEM_ICON_GAP: f32 = 16.0;
    pub const SETTINGS_LIST_ITEM_TEXT_INSET: f32 =
        SETTINGS_ROW_ICON_INSET + SETTINGS_LIST_ITEM_ICON_SIZE + SETTINGS_LIST_ITEM_ICON_GAP;
    pub const SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE: f32 = 40.0;
    #[deprecated(note = "use unbound_theme::CornerRole and CornerContext instead")]
    pub const OVERLAY_RADIUS: f32 = crate::corner::CornerRole::Overlay.base_radius();

    #[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
    pub enum SectionDensity {
        Compact,
        Balanced,
        Spacious,
        Settings,
    }

    impl SectionDensity {
        #[must_use]
        pub const fn section_gap(self) -> f32 {
            match self {
                Self::Compact => 12.0,
                Self::Balanced => 16.0,
                Self::Spacious => 24.0,
                Self::Settings => SETTINGS_SECTION_GAP,
            }
        }

        #[must_use]
        pub const fn header_gap(self) -> f32 {
            match self {
                Self::Compact => 4.0,
                Self::Balanced => 6.0,
                Self::Spacious => 8.0,
                Self::Settings => SETTINGS_SECTION_HEADER_GAP,
            }
        }

        #[must_use]
        pub const fn item_gap(self) -> f32 {
            match self {
                Self::Compact => 4.0,
                Self::Balanced => 4.0,
                Self::Spacious => 8.0,
                Self::Settings => SETTINGS_CARD_STACK_GAP,
            }
        }
    }

    const _: () = {
        assert!(
            SectionDensity::Compact.section_gap() >= 2.0 * SectionDensity::Compact.header_gap()
        );
        assert!(
            SectionDensity::Balanced.section_gap() >= 2.0 * SectionDensity::Balanced.header_gap()
        );
        assert!(
            SectionDensity::Spacious.section_gap() >= 2.0 * SectionDensity::Spacious.header_gap()
        );
        assert!(
            SectionDensity::Settings.section_gap() >= 2.0 * SectionDensity::Settings.header_gap()
        );
    };
}

pub use geometry::SectionDensity;

pub const TITLE_BAR_HEIGHT: f32 = 40.0;

pub const TITLE_BAR_FUSED_HEIGHT: f32 = 48.0;

pub const STATUS_BAR_HEIGHT: f32 = 32.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(deprecated)]
    fn win11_fluent_typography_and_geometry_scale_constants() {
        assert!((font_size::DISPLAY - 68.0).abs() < f32::EPSILON);
        assert!((font_size::TITLE - 28.0).abs() < f32::EPSILON);
        assert!((font_size::BODY_STRONG - 14.0).abs() < f32::EPSILON);
        assert!((font_size::BODY - 14.0).abs() < f32::EPSILON);
        assert!((font_size::CAPTION - 12.0).abs() < f32::EPSILON);
        assert!((geometry::NAV_ICON_SIZE - 16.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_NAV_ICON_SIZE - 20.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_PADDING_X - 12.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_SEPARATOR_HEIGHT - 9.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SIDEBAR_GROUP_HEADER_HEIGHT - 24.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_STACK_GAP - 3.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_VISUAL_GAP - 5.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SECTION_GAP - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SECTION_HEADER_GAP - 8.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_MIN_HEIGHT - 69.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_CARD_TOGGLE_MIN_HEIGHT - 70.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_SLOT_WIDTH - 24.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_SLOT_HEIGHT - 20.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ROW_TEXT_INSET - 59.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_ICONLESS_TEXT_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_HEADER_HEIGHT - 68.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_DIVIDER_THICKNESS - 1.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_EXPANDER_ITEM_HEIGHT - 50.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_INSET - 17.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_OFFSET - 28.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_EXPANDER_INSET - 45.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_GAP - 4.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_TRAILING_CHEVRON_BUTTON_SIZE - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SELECT_WIDTH - 200.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_SLIDER_WIDTH - 180.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_INPUT_WIDTH - 200.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_BUTTON_MIN_WIDTH - 90.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_ICON_SIZE - 96.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BUTTON_WIDTH - 136.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_PROGRESS_WIDTH - 293.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT - 3.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_UPDATE_HERO_BOTTOM_GAP - 14.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_SEARCH_WIDTH - 367.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_SEARCH_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_TOOLBAR_ROW_GAP - 26.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_TOOLBAR_BOTTOM_GAP - 10.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_ICON_SIZE - 24.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_TEXT_INSET - 57.0).abs() < f32::EPSILON);
        assert!((geometry::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE - 40.0).abs() < f32::EPSILON);
        assert!((geometry::CARD_RADIUS - 4.0).abs() < f32::EPSILON);
        assert!((geometry::OVERLAY_RADIUS - 8.0).abs() < f32::EPSILON);
        assert!((TITLE_BAR_FUSED_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((STATUS_BAR_HEIGHT - 32.0).abs() < f32::EPSILON);
        assert!((geometry::TAB_STRIP_HEIGHT - 48.0).abs() < f32::EPSILON);
        assert!((36.0..=38.0).contains(&geometry::TAB_SHELL_ITEM_HEIGHT));
        assert!((34.0..=36.0).contains(&geometry::ADDRESS_BAR_HEIGHT));
        assert!((10.0..=12.0).contains(&geometry::TREE_ICON_GAP));
        assert!((geometry::TREE_DIVIDER_HEIGHT - 14.0).abs() < f32::EPSILON);
        assert!((geometry::ITEM_SELECTED_RADIUS - 4.0).abs() < f32::EPSILON);
    }

    #[test]
    fn section_density_contract_matches_single_source_and_gestalt_ratio() {
        assert!((SectionDensity::Compact.section_gap() - 12.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Compact.header_gap() - 4.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Compact.item_gap() - 4.0).abs() < f32::EPSILON);

        assert!((SectionDensity::Balanced.section_gap() - 16.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Balanced.header_gap() - 6.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Balanced.item_gap() - 4.0).abs() < f32::EPSILON);

        assert!((SectionDensity::Spacious.section_gap() - 24.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Spacious.header_gap() - 8.0).abs() < f32::EPSILON);
        assert!((SectionDensity::Spacious.item_gap() - 8.0).abs() < f32::EPSILON);

        assert!(
            (SectionDensity::Settings.section_gap() - geometry::SETTINGS_SECTION_GAP).abs()
                < f32::EPSILON
        );
        assert!(
            (SectionDensity::Settings.header_gap() - geometry::SETTINGS_SECTION_HEADER_GAP).abs()
                < f32::EPSILON
        );
        assert!(
            (SectionDensity::Settings.item_gap() - geometry::SETTINGS_CARD_STACK_GAP).abs()
                < f32::EPSILON
        );

        for density in [
            SectionDensity::Compact,
            SectionDensity::Balanced,
            SectionDensity::Spacious,
            SectionDensity::Settings,
        ] {
            assert!(
                density.section_gap() >= 2.0 * density.header_gap(),
                "{density:?} must satisfy section_gap >= 2.0 * header_gap"
            );
        }
    }
}
