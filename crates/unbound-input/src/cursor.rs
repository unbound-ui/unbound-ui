#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_canvas::Handle;

pub const CURSOR_ANGLE_STEP_DEG: f32 = 5.0;

pub const CURSOR_ANGLE_BUCKETS: usize = 72;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RotatedCursorKind {
    Resize,
    Rotate,
}

#[must_use]
pub fn quantize_cursor_angle_5deg(angle_deg: f32) -> (f32, usize) {
    if !angle_deg.is_finite() {
        return (0.0, 0);
    }
    let wrapped = angle_deg.rem_euclid(360.0);
    let bucket = ((wrapped / CURSOR_ANGLE_STEP_DEG).round() as usize) % CURSOR_ANGLE_BUCKETS;
    (bucket as f32 * CURSOR_ANGLE_STEP_DEG, bucket)
}

#[must_use]
pub fn quantize_cursor_dpr(dpr: f32) -> u16 {
    if !dpr.is_finite() || dpr <= 0.0 {
        return 100;
    }
    let quarters = (dpr.clamp(0.5, 6.0) * 4.0).round() as u16;
    quarters.clamp(2, 24) * 25
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomCursorId(pub u16);

impl CustomCursorId {
    #[must_use]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl From<CustomCursorId> for CursorKind {
    fn from(id: CustomCursorId) -> Self {
        Self::Custom(id.0)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum CursorKind {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Crosshair,
    Move,
    ResizeNorthSouth,
    ResizeEastWest,
    ResizeNorthWestSouthEast,
    ResizeNorthEastSouthWest,
    NotAllowed,
    Hidden,
    Custom(u16),
}

impl CursorKind {
    #[must_use]
    pub fn for_handle(handle: Handle) -> Self {
        match handle {
            Handle::North | Handle::South => Self::ResizeNorthSouth,
            Handle::East | Handle::West => Self::ResizeEastWest,
            Handle::NorthWest | Handle::SouthEast => Self::ResizeNorthWestSouthEast,
            Handle::NorthEast | Handle::SouthWest => Self::ResizeNorthEastSouthWest,
            Handle::Rotate => Self::Crosshair,
        }
    }

    #[must_use]
    pub fn rotated_handle_spec(
        handle: Handle,
        object_rotation_deg: f32,
    ) -> (RotatedCursorKind, f32) {
        let rot = if object_rotation_deg.is_finite() {
            object_rotation_deg
        } else {
            0.0
        };
        match handle {
            Handle::East | Handle::West => (RotatedCursorKind::Resize, rot.rem_euclid(360.0)),
            Handle::NorthWest | Handle::SouthEast => {
                (RotatedCursorKind::Resize, (45.0 + rot).rem_euclid(360.0))
            }
            Handle::North | Handle::South => {
                (RotatedCursorKind::Resize, (90.0 + rot).rem_euclid(360.0))
            }
            Handle::NorthEast | Handle::SouthWest => {
                (RotatedCursorKind::Resize, (135.0 + rot).rem_euclid(360.0))
            }
            Handle::Rotate => (RotatedCursorKind::Rotate, rot.rem_euclid(360.0)),
        }
    }

    #[must_use]
    pub fn for_handle_with_custom(
        handle: Handle,
        custom_rotate: Option<CustomCursorId>,
        custom_scale: Option<CustomCursorId>,
    ) -> Self {
        match handle {
            Handle::Rotate => custom_rotate.map_or(Self::Crosshair, Self::from),
            _ => custom_scale.map_or_else(|| Self::for_handle(handle), Self::from),
        }
    }

    #[must_use]
    pub fn source(self) -> CursorSource {
        match self {
            Self::ResizeNorthSouth
            | Self::ResizeEastWest
            | Self::ResizeNorthWestSouthEast
            | Self::ResizeNorthEastSouthWest => CursorSource::Handle,
            Self::Text => CursorSource::Text,
            Self::Grab | Self::Grabbing | Self::Crosshair | Self::Move => CursorSource::CanvasTool,
            _ => CursorSource::Default,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CursorSource {
    Default = 0,
    Text = 1,
    CanvasTool = 2,
    Handle = 3,
    Overlay = 4,
    Capture = 5,
}

const CURSOR_SOURCE_COUNT: usize = 6;

#[derive(Copy, Clone, Debug, Default)]
pub struct CursorStack {
    slots: [Option<CursorKind>; CURSOR_SOURCE_COUNT],
    count: usize,
}

impl CursorStack {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: [None; CURSOR_SOURCE_COUNT],
            count: 0,
        }
    }

    pub fn clear(&mut self) {
        self.slots = [None; CURSOR_SOURCE_COUNT];
        self.count = 0;
    }

    pub fn push(&mut self, source: CursorSource, kind: CursorKind) {
        let idx = source as usize;
        if self.slots[idx].replace(kind).is_none() {
            self.count += 1;
        }
    }

    pub fn pop(&mut self, source: CursorSource) {
        let idx = source as usize;
        if self.slots[idx].take().is_some() {
            self.count -= 1;
        }
    }

    #[must_use]
    pub fn resolve(&self) -> CursorKind {
        for slot in self.slots.iter().rev() {
            if let Some(kind) = *slot {
                return kind;
            }
        }
        CursorKind::Default
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.count
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_beats_everything() {
        let mut stack = CursorStack::new();
        stack.push(CursorSource::Text, CursorKind::Text);
        stack.push(CursorSource::Handle, CursorKind::ResizeEastWest);
        stack.push(CursorSource::Overlay, CursorKind::Pointer);
        stack.push(CursorSource::Capture, CursorKind::Grabbing);
        assert_eq!(stack.resolve(), CursorKind::Grabbing);
    }

    #[test]
    fn releasing_the_capture_falls_back_in_priority_order() {
        let mut stack = CursorStack::new();
        stack.push(CursorSource::Text, CursorKind::Text);
        stack.push(CursorSource::Handle, CursorKind::ResizeNorthSouth);
        stack.push(CursorSource::Capture, CursorKind::Grabbing);
        stack.pop(CursorSource::Capture);
        assert_eq!(stack.resolve(), CursorKind::ResizeNorthSouth);
        stack.pop(CursorSource::Handle);
        assert_eq!(stack.resolve(), CursorKind::Text);
    }

    #[test]
    fn one_slot_per_source() {
        let mut stack = CursorStack::new();
        for _ in 0..10 {
            stack.push(CursorSource::CanvasTool, CursorKind::Grab);
        }
        assert_eq!(stack.len(), 1);
    }

    #[test]
    fn clears_between_frames() {
        let mut stack = CursorStack::new();
        stack.push(CursorSource::Handle, CursorKind::ResizeEastWest);
        stack.clear();
        assert_eq!(stack.resolve(), CursorKind::Default);
        assert!(stack.is_empty());
    }

    #[test]
    fn handles_map_to_the_right_resize_cursors() {
        assert_eq!(
            CursorKind::for_handle(Handle::North),
            CursorKind::ResizeNorthSouth
        );
        assert_eq!(
            CursorKind::for_handle(Handle::West),
            CursorKind::ResizeEastWest
        );
        assert_eq!(
            CursorKind::for_handle(Handle::NorthWest),
            CursorKind::ResizeNorthWestSouthEast
        );
        assert_eq!(
            CursorKind::for_handle(Handle::SouthWest),
            CursorKind::ResizeNorthEastSouthWest
        );
    }

    #[test]
    fn custom_cursor_id_converts_to_cursor_kind() {
        let id = CustomCursorId(42);
        assert_eq!(id.raw(), 42);
        assert_eq!(CursorKind::from(id), CursorKind::Custom(42));
    }

    #[test]
    fn quantize_angle_and_dpr_handle_bounds_and_non_finite() {
        assert_eq!(quantize_cursor_angle_5deg(0.0), (0.0, 0));
        assert_eq!(quantize_cursor_angle_5deg(2.4), (0.0, 0));
        assert_eq!(quantize_cursor_angle_5deg(2.6), (5.0, 1));
        assert_eq!(quantize_cursor_angle_5deg(358.0), (0.0, 0));
        assert_eq!(quantize_cursor_angle_5deg(-5.0), (355.0, 71));
        assert_eq!(quantize_cursor_angle_5deg(f32::NAN), (0.0, 0));
        assert_eq!(quantize_cursor_angle_5deg(f32::INFINITY), (0.0, 0));

        assert_eq!(quantize_cursor_dpr(1.0), 100);
        assert_eq!(quantize_cursor_dpr(1.24), 125);
        assert_eq!(quantize_cursor_dpr(1.5), 150);
        assert_eq!(quantize_cursor_dpr(2.0), 200);
        assert_eq!(quantize_cursor_dpr(0.1), 50);
        assert_eq!(quantize_cursor_dpr(5.0), 500);
        assert_eq!(quantize_cursor_dpr(6.0), 600);
        assert_eq!(quantize_cursor_dpr(8.0), 600);
        assert_eq!(quantize_cursor_dpr(0.0), 100);
        assert_eq!(quantize_cursor_dpr(-1.5), 100);
        assert_eq!(quantize_cursor_dpr(f32::NAN), 100);
    }

    #[test]
    fn rotated_handle_spec_combines_handle_base_and_object_rotation() {
        assert_eq!(
            CursorKind::rotated_handle_spec(Handle::East, 30.0),
            (RotatedCursorKind::Resize, 30.0)
        );
        assert_eq!(
            CursorKind::rotated_handle_spec(Handle::North, 30.0),
            (RotatedCursorKind::Resize, 120.0)
        );
        assert_eq!(
            CursorKind::rotated_handle_spec(Handle::NorthWest, 350.0),
            (RotatedCursorKind::Resize, 35.0)
        );
        assert_eq!(
            CursorKind::rotated_handle_spec(Handle::Rotate, -15.0),
            (RotatedCursorKind::Rotate, 345.0)
        );
        assert_eq!(
            CursorKind::rotated_handle_spec(Handle::Rotate, f32::NAN),
            (RotatedCursorKind::Rotate, 0.0)
        );
    }

    #[test]
    fn cursor_stack_fixed_slots_track_len_replace_pop_and_clear() {
        let mut stack = CursorStack::new();
        assert!(stack.is_empty());
        assert_eq!(stack.len(), 0);
        assert_eq!(stack.resolve(), CursorKind::Default);

        stack.push(CursorSource::Text, CursorKind::Pointer);
        stack.push(CursorSource::Text, CursorKind::Text);
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.resolve(), CursorKind::Text);

        stack.push(CursorSource::Overlay, CursorKind::Move);
        assert_eq!(stack.len(), 2);
        assert_eq!(stack.resolve(), CursorKind::Move);

        stack.pop(CursorSource::Capture);
        assert_eq!(stack.len(), 2);

        stack.pop(CursorSource::Overlay);
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.resolve(), CursorKind::Text);

        stack.clear();
        assert!(stack.is_empty());
        assert_eq!(stack.resolve(), CursorKind::Default);
    }
}
