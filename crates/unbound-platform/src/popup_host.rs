use crate::window::ScreenRect;
use crate::windows::WindowId;

pub mod popup_style_bits {
    pub const WS_POPUP: u32 = 0x8000_0000;
    pub const WS_EX_TOPMOST: u32 = 0x0000_0008;
    pub const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    pub const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PopupWindowConfig {
    pub owner: WindowId,
    pub screen_rect: ScreenRect,
    pub anchor_rect: Option<ScreenRect>,
    pub topmost: bool,
    pub clamp_to_work_area: bool,
    pub click_through: bool,
}

impl PopupWindowConfig {
    #[must_use]
    pub const fn new(owner: WindowId, screen_rect: ScreenRect) -> Self {
        Self {
            owner,
            screen_rect,
            anchor_rect: None,
            topmost: true,
            clamp_to_work_area: true,
            click_through: false,
        }
    }

    #[must_use]
    pub const fn with_anchor_rect(mut self, anchor_rect: ScreenRect) -> Self {
        self.anchor_rect = Some(anchor_rect);
        self
    }

    #[must_use]
    pub const fn with_click_through(mut self, click_through: bool) -> Self {
        self.click_through = click_through;
        self
    }

    #[must_use]
    pub const fn resolve_global_rect(&self, owner_origin: (i32, i32)) -> ScreenRect {
        if let Some(anchor) = self.anchor_rect {
            ScreenRect::new(
                owner_origin.0.saturating_add(anchor.x),
                owner_origin.1.saturating_add(anchor.y),
                self.screen_rect.width,
                self.screen_rect.height,
            )
        } else {
            self.screen_rect
        }
    }

    #[must_use]
    pub const fn win32_style_bits(&self) -> u32 {
        popup_style_bits::WS_POPUP
    }

    #[must_use]
    pub const fn win32_ex_style_bits(&self) -> u32 {
        let mut bits = popup_style_bits::WS_EX_NOACTIVATE | popup_style_bits::WS_EX_TOOLWINDOW;
        if self.topmost {
            bits |= popup_style_bits::WS_EX_TOPMOST;
        }
        bits
    }
}

#[must_use]
pub fn clamp_popup_to_work_area(desired: ScreenRect, work_area: ScreenRect) -> ScreenRect {
    if work_area.is_empty() {
        return desired;
    }

    let wa_left = i64::from(work_area.x);
    let wa_top = i64::from(work_area.y);
    let wa_w = i64::from(work_area.width);
    let wa_h = i64::from(work_area.height);
    let wa_right = wa_left + wa_w;
    let wa_bottom = wa_top + wa_h;

    let (x, width) = if i64::from(desired.width) >= wa_w {
        (wa_left, work_area.width)
    } else {
        let max_x = wa_right - i64::from(desired.width);
        let clamped_x = i64::from(desired.x).clamp(wa_left, max_x);
        (clamped_x, desired.width)
    };

    let (y, height) = if i64::from(desired.height) >= wa_h {
        (wa_top, work_area.height)
    } else {
        let max_y = wa_bottom - i64::from(desired.height);
        let clamped_y = i64::from(desired.y).clamp(wa_top, max_y);
        (clamped_y, desired.height)
    };

    ScreenRect::new(
        x.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        y.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
        width,
        height,
    )
}

#[must_use]
pub const fn screen_rects_intersect(a: ScreenRect, b: ScreenRect) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let a_left = a.x as i64;
    let a_top = a.y as i64;
    let a_right = a_left + a.width as i64;
    let a_bottom = a_top + a.height as i64;

    let b_left = b.x as i64;
    let b_top = b.y as i64;
    let b_right = b_left + b.width as i64;
    let b_bottom = b_top + b.height as i64;

    a_left < b_right && a_right > b_left && a_top < b_bottom && a_bottom > b_top
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PopupHostEntry {
    pub id: u64,
    pub window_id: WindowId,
    pub owner: WindowId,
    pub config: PopupWindowConfig,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PopupSyncAction {
    Create {
        id: u64,
        window_id: WindowId,
        config: PopupWindowConfig,
    },
    Reposition {
        id: u64,
        window_id: WindowId,
        config: PopupWindowConfig,
    },
    Close {
        id: u64,
        window_id: WindowId,
    },
}

#[derive(Clone, Debug)]
pub struct PopupHostRegistry {
    entries: Vec<PopupHostEntry>,
    next_window_id: u64,
}

impl Default for PopupHostRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl PopupHostRegistry {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_window_id: 1,
        }
    }

    #[must_use]
    pub const fn with_starting_window_id(start: u64) -> Self {
        Self {
            entries: Vec::new(),
            next_window_id: start,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&PopupHostEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    #[must_use]
    pub fn get_by_window(&self, window_id: WindowId) -> Option<&PopupHostEntry> {
        self.entries
            .iter()
            .find(|entry| entry.window_id == window_id)
    }

    pub fn bind_native_window(&mut self, id: u64, window_id: WindowId) -> bool {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.window_id = window_id;
            true
        } else {
            false
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &PopupHostEntry> {
        self.entries.iter()
    }

    #[must_use]
    pub fn has_active_for_owner(&self, owner: WindowId) -> bool {
        self.entries.iter().any(|entry| entry.owner == owner)
    }

    pub fn active_for_owner(&self, owner: WindowId) -> impl Iterator<Item = &PopupHostEntry> {
        self.entries
            .iter()
            .filter(move |entry| entry.owner == owner)
    }

    #[must_use]
    pub fn popups_overlapping_rect(
        &self,
        owner: WindowId,
        rect: ScreenRect,
    ) -> Vec<PopupHostEntry> {
        self.entries
            .iter()
            .filter(|entry| {
                entry.owner == owner && screen_rects_intersect(entry.config.screen_rect, rect)
            })
            .copied()
            .collect()
    }

    pub fn sync_popup_above_child_windows(
        &mut self,
        id: u64,
        mut config: PopupWindowConfig,
        owner_has_active_child: bool,
    ) -> Option<PopupSyncAction> {
        if owner_has_active_child {
            config.topmost = true;
        }
        self.sync_popup(id, config)
    }

    pub fn sync_popup(&mut self, id: u64, config: PopupWindowConfig) -> Option<PopupSyncAction> {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            if entry.config == config {
                return None;
            }
            entry.owner = config.owner;
            entry.config = config;
            return Some(PopupSyncAction::Reposition {
                id,
                window_id: entry.window_id,
                config,
            });
        }

        let window_id = WindowId(self.next_window_id);
        self.next_window_id = self.next_window_id.saturating_add(1);
        self.entries.push(PopupHostEntry {
            id,
            window_id,
            owner: config.owner,
            config,
        });
        Some(PopupSyncAction::Create {
            id,
            window_id,
            config,
        })
    }

    pub fn sync_desired(&mut self, desired: &[(u64, PopupWindowConfig)]) -> Vec<PopupSyncAction> {
        let mut actions = Vec::new();

        let mut keep = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if desired.iter().any(|(id, _)| *id == entry.id) {
                keep.push(entry);
            } else {
                actions.push(PopupSyncAction::Close {
                    id: entry.id,
                    window_id: entry.window_id,
                });
            }
        }
        self.entries = keep;

        for &(id, config) in desired {
            if let Some(action) = self.sync_popup(id, config) {
                actions.push(action);
            }
        }

        actions
    }

    pub fn close_popup(&mut self, id: u64) -> Option<PopupSyncAction> {
        let pos = self.entries.iter().position(|entry| entry.id == id)?;
        let entry = self.entries.remove(pos);
        Some(PopupSyncAction::Close {
            id: entry.id,
            window_id: entry.window_id,
        })
    }

    pub fn close_for_owner(&mut self, owner: WindowId) -> Vec<PopupSyncAction> {
        let mut actions = Vec::new();
        let mut keep = Vec::with_capacity(self.entries.len());
        for entry in self.entries.drain(..) {
            if entry.owner == owner {
                actions.push(PopupSyncAction::Close {
                    id: entry.id,
                    window_id: entry.window_id,
                });
            } else {
                keep.push(entry);
            }
        }
        self.entries = keep;
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_popup_keeps_rect_inside_primary_work_area() {
        let work_area = ScreenRect::new(0, 0, 1920, 1040);

        let inside = ScreenRect::new(200, 150, 320, 240);
        assert_eq!(clamp_popup_to_work_area(inside, work_area), inside);

        let overflow_br = ScreenRect::new(1750, 920, 320, 240);
        assert_eq!(
            clamp_popup_to_work_area(overflow_br, work_area),
            ScreenRect::new(1600, 800, 320, 240)
        );

        let overflow_tl = ScreenRect::new(-40, -25, 320, 240);
        assert_eq!(
            clamp_popup_to_work_area(overflow_tl, work_area),
            ScreenRect::new(0, 0, 320, 240)
        );
    }

    #[test]
    fn clamp_popup_handles_negative_coordinate_secondary_monitor_and_oversized_popup() {
        let left_monitor = ScreenRect::new(-1920, 0, 1920, 1080);

        let off_left = ScreenRect::new(-2050, -30, 300, 220);
        assert_eq!(
            clamp_popup_to_work_area(off_left, left_monitor),
            ScreenRect::new(-1920, 0, 300, 220)
        );

        let off_right = ScreenRect::new(-120, 950, 300, 220);
        assert_eq!(
            clamp_popup_to_work_area(off_right, left_monitor),
            ScreenRect::new(-300, 860, 300, 220)
        );

        let huge = ScreenRect::new(-1500, 200, 3000, 2000);
        assert_eq!(
            clamp_popup_to_work_area(huge, left_monitor),
            ScreenRect::new(-1920, 0, 1920, 1080)
        );
    }

    #[test]
    fn popup_config_emits_noactivate_toolwindow_and_optional_topmost_bits() {
        let cfg = PopupWindowConfig::new(WindowId(1), ScreenRect::new(100, 100, 240, 180));
        assert_eq!(cfg.win32_style_bits(), popup_style_bits::WS_POPUP);
        let ex = cfg.win32_ex_style_bits();
        assert_ne!(ex & popup_style_bits::WS_EX_NOACTIVATE, 0);
        assert_ne!(ex & popup_style_bits::WS_EX_TOOLWINDOW, 0);
        assert_ne!(ex & popup_style_bits::WS_EX_TOPMOST, 0);

        let non_topmost = PopupWindowConfig {
            topmost: false,
            ..cfg
        };
        assert_eq!(
            non_topmost.win32_ex_style_bits() & popup_style_bits::WS_EX_TOPMOST,
            0
        );
    }

    #[test]
    fn popup_registry_computes_create_reposition_close_and_owner_cascade() {
        let mut reg = PopupHostRegistry::new();
        let owner_a = WindowId(10);
        let owner_b = WindowId(20);
        let cfg_1 = PopupWindowConfig::new(owner_a, ScreenRect::new(100, 100, 200, 160));
        let cfg_2 = PopupWindowConfig::new(owner_a, ScreenRect::new(300, 200, 220, 140));
        let cfg_b = PopupWindowConfig::new(owner_b, ScreenRect::new(500, 300, 180, 120));

        let created = reg.sync_popup(1, cfg_1).expect("create");
        let PopupSyncAction::Create {
            id: 1,
            window_id: win_1,
            config,
        } = created
        else {
            panic!("expected Create");
        };
        assert_eq!(config, cfg_1);
        assert_eq!(reg.len(), 1);
        assert_eq!(reg.get_by_window(win_1).map(|e| e.id), Some(1));

        assert!(reg.sync_popup(1, cfg_1).is_none());

        let moved_cfg_1 = PopupWindowConfig {
            screen_rect: ScreenRect::new(140, 180, 200, 160),
            ..cfg_1
        };
        assert_eq!(
            reg.sync_popup(1, moved_cfg_1),
            Some(PopupSyncAction::Reposition {
                id: 1,
                window_id: win_1,
                config: moved_cfg_1,
            })
        );

        let actions = reg.sync_desired(&[(1, moved_cfg_1), (2, cfg_2), (3, cfg_b)]);
        assert_eq!(actions.len(), 2);
        assert!(matches!(actions[0], PopupSyncAction::Create { id: 2, .. }));
        assert!(matches!(actions[1], PopupSyncAction::Create { id: 3, .. }));
        assert_eq!(reg.len(), 3);

        let closed = reg.close_for_owner(owner_a);
        assert_eq!(closed.len(), 2);
        assert!(matches!(closed[0], PopupSyncAction::Close { id: 1, .. }));
        assert!(matches!(closed[1], PopupSyncAction::Close { id: 2, .. }));
        assert_eq!(reg.len(), 1);
        assert!(reg.get(3).is_some());

        assert!(matches!(
            reg.close_popup(3),
            Some(PopupSyncAction::Close { id: 3, .. })
        ));
        assert!(reg.is_empty());
    }
}
