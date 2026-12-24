//! 确定性光标状态栈与方向性旋转光标量化原语。
//!
//! 光标解析是一个**优先级**问题，而非“后来者覆盖”问题：
//! 被滚动条滑块捕获的指针即使划过文本输入框，也必须保持 `grabbing` 状态；
//! 缩放手柄也必须优先于其后方的画布工具。文档规定了如下优先级顺序：
//!
//!
//! ```text
//! 指针捕获 > 浮层 > 缩放手柄 > 画布工具 > 文本 > 默认
//! ```
//!
//! 捕获槽位只决定**事件归属**，不决定形状：槽位里的光标继承被捕获区域声明的
//! 种类。因此文本区域从按下到拖选结束都保持工字，只有非文本捕获在拖拽中切换为
//! `grabbing`（见 ADR 0012）。
//!
//! 每个**来源（source）**最多贡献一条记录，因此每帧重复推入同一来源
//! 不会使栈无限增长；同一来源内部的平局由插入序号打破——
//! 这使得最终解析出的光标成为当前帧输入的纯函数。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use unbound_canvas::Handle;

/// 自定义旋转光标的 5° 角度量化步进（度）。
pub const CURSOR_ANGLE_STEP_DEG: f32 = 5.0;

/// 360° 按 5° 步进量化后的角度分桶总数（`0..72` 覆盖 `0°..355°`）。
pub const CURSOR_ANGLE_BUCKETS: usize = 72;

/// 方向性旋转自定义光标形态。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum RotatedCursorKind {
    /// 双向实心三角缩放光标（沿方向轴 180° 对称）。
    Resize,
    /// 弧形双箭头旋转光标（完整 360° 方位排布）。
    Rotate,
}

/// 将任意角度（度）量化到最近的 5° 步进角，返回 `(规范化度数, 0..72 桶索引)`。
///
/// 非有限输入（`NaN` / `±∞`）安全回退至 `(0.0, 0)`。
#[must_use]
pub fn quantize_cursor_angle_5deg(angle_deg: f32) -> (f32, usize) {
    if !angle_deg.is_finite() {
        return (0.0, 0);
    }
    let wrapped = angle_deg.rem_euclid(360.0);
    let bucket = ((wrapped / CURSOR_ANGLE_STEP_DEG).round() as usize) % CURSOR_ANGLE_BUCKETS;
    (bucket as f32 * CURSOR_ANGLE_STEP_DEG, bucket)
}

/// 将显示缩放比（DPR）量化为 0.25 步进的百分比整数（`50..=600`，对应 `0.5x..=6.0x`）。
///
/// 非有限或非正输入安全回退至 `100`（`1.0x`）。
#[must_use]
pub fn quantize_cursor_dpr(dpr: f32) -> u16 {
    if !dpr.is_finite() || dpr <= 0.0 {
        return 100;
    }
    let quarters = (dpr.clamp(0.5, 6.0) * 4.0).round() as u16;
    quarters.clamp(2, 24) * 25
}

/// 已注册的自定义位图光标唯一标识。
///
/// `0` 保留为无效占位句柄，传入平台层时会安全降级为 [`CursorKind::Default`]。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct CustomCursorId(pub u16);

impl CustomCursorId {
    /// 返回底层 `u16` 原始编号。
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

/// 操作系统指针应呈现的外观形态。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum CursorKind {
    #[default]
    Default,
    /// 悬停在可点击元素上时的手型光标。
    Pointer,
    /// 悬停在可选中文本上时的工字光标。
    Text,
    /// 张开的手掌：表示内容可平移。
    Grab,
    /// 握紧的手掌：表示正在平移内容。
    Grabbing,
    /// 十字准星，例如旋转控制柄。
    Crosshair,
    /// 四向移动光标。
    Move,
    ResizeNorthSouth,
    ResizeEastWest,
    ResizeNorthWestSouthEast,
    ResizeNorthEastSouthWest,
    NotAllowed,
    /// 隐藏光标（不绘制任何系统光标图形）。
    Hidden,
    /// 平台定义的光标 ID。
    Custom(u16),
}

impl CursorKind {
    /// 将变换手柄映射到对应的光标类型。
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

    /// 计算变换手柄在指定对象旋转角（度）下对应的方向性旋转光标类型与屏幕角度（`0°..360°`）。
    ///
    /// 非有限旋转角安全回退为 `0.0°`。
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

    /// 结合自定义旋转/缩放矢量光标句柄与角度（度），解析悬停变换手柄时的光标类型。
    ///
    /// 若调用方未提供自定义光标 ID，则安全回退至 [`Self::for_handle`]。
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

    /// 该光标所竞争的栈槽位。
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

/// 请求光标的来源方，其数值**即**为优先级。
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

/// 单帧内按优先级排序的光标请求集合（固定 6 槽位，零堆分配 O(1) 操作）。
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

    /// 开始新一帧：丢弃上一帧的所有请求。
    pub fn clear(&mut self) {
        self.slots = [None; CURSOR_SOURCE_COUNT];
        self.count = 0;
    }

    /// 为 `source` 请求光标，替换其此前的任意请求。
    pub fn push(&mut self, source: CursorSource, kind: CursorKind) {
        let idx = source as usize;
        if self.slots[idx].replace(kind).is_none() {
            self.count += 1;
        }
    }

    /// 移除来自 `source` 的光标请求。
    pub fn pop(&mut self, source: CursorSource) {
        let idx = source as usize;
        if self.slots[idx].take().is_some() {
            self.count -= 1;
        }
    }

    /// 最高优先级的光标请求，若无请求则返回 [`CursorKind::Default`]。
    #[must_use]
    pub fn resolve(&self) -> CursorKind {
        for slot in self.slots.iter().rev() {
            if let Some(kind) = *slot {
                return kind;
            }
        }
        CursorKind::Default
    }

    /// 当前正在请求光标的来源数量。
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

        // Popping an absent source must not underflow len.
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
