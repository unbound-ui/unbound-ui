//! GPU 时间戳查询与动态时间戳池（ADR-0116）。
//!
//! 机制采用按 `frames_in_flight` 隔离的 [`DynamicTimestampPool`]（单帧硬上限
//! `MAX_QUERIES_PER_FRAME = 128`）：
//! - 每帧精确记录实际写入的 `used_marks`，重置与无 `WAIT` 标志的 64 位读回仅覆盖
//!   `0..used_marks`，彻底规避 Lavapipe 固定 128 槽的线性读回劣化；
//! - 结合图形队列族 `timestamp_valid_bits` 执行位宽掩码与回绕差值换算；
//! - 超出 128 槽时严禁 panic 或越界写入，安全截断剩余 GPU 时间戳并置
//!   `timestamps_truncated = true`，同时完整保留逻辑事件树骨架；
//! - 从同一棵 [`PassEventNode`] 真实事件树同源派生 F9 [`FrameTiming`]。

use ash::vk;

use crate::capture::{PassEventKind, PassEventNode, derive_frame_timing_from_events};
use crate::device::{Gpu, GpuError};

/// 单个在飞帧槽位允许写入的最大 GPU 时间戳标记数（`frames_in_flight = 2` 时总池 256 槽）。
pub const MAX_QUERIES_PER_FRAME: u32 = 128;

/// 计算带队列族有效位宽（`timestamp_valid_bits`）掩码与回绕保护的原始滴答差值。
///
/// - `valid_bits == 0`：硬件不支持时间戳，返回 `None`；
/// - `valid_bits >= 64`：64 位计数器不会在常规帧间隔回绕，若 `end < start` 视为倒退异常返回 `None`；
/// - `1..64`：按 `(1 << valid_bits) - 1` 掩码计算无符号回绕差值。
#[must_use]
pub const fn timestamp_tick_delta(start: u64, end: u64, valid_bits: u32) -> Option<u64> {
    if valid_bits == 0 {
        return None;
    }
    if valid_bits >= 64 {
        return end.checked_sub(start);
    }
    let mask = (1u64 << valid_bits) - 1;
    Some((end & mask).wrapping_sub(start & mask) & mask)
}

/// 将两个原始时间戳滴答值换算为毫秒耗时。
#[must_use]
pub fn timestamp_elapsed_ms(start: u64, end: u64, valid_bits: u32, period_ns: f32) -> Option<f32> {
    if period_ns <= 0.0 || !period_ns.is_finite() {
        return None;
    }
    let delta = timestamp_tick_delta(start, end, valid_bits)?;
    Some((delta as f64 * f64::from(period_ns) / 1_000_000.0) as f32)
}

/// 单帧按阶段拆分的 GPU 耗时。
///
/// 每个数值均为*累计值*：即从帧开始到该阶段结束经过的毫秒数。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct FrameTiming {
    /// Scatter（增量上传）阶段结束时刻。
    pub scatter_ms: f32,
    /// 视口剔除阶段结束时刻。
    pub cull_ms: f32,
    /// 基数排序阶段结束时刻。
    pub sort_ms: f32,
    /// 间接绘制命令压缩阶段结束时刻。
    pub indirect_ms: f32,
    /// 图形渲染 Pass 结束时刻。
    pub graphics_ms: f32,
    /// 整帧结束时刻。
    pub total_ms: f32,
}

impl FrameTiming {
    /// 从原始 64 位时间戳切片与设备周期（纳秒/滴答）构建帧阶段耗时。
    ///
    /// 至少需要 6 个时间戳（起始 + 5 个阶段）；任一倒退时间戳会安全钳制为 `0.0`。
    #[must_use]
    pub fn from_ticks(raw: &[u64], period_ns: f32) -> Option<Self> {
        if raw.len() < 6 || period_ns <= 0.0 || !period_ns.is_finite() {
            return None;
        }
        let base = raw[0];
        let at = |index: usize| -> f32 {
            let tick = raw[index];
            if tick < base {
                0.0
            } else {
                (tick - base) as f32 * period_ns / 1_000_000.0
            }
        };
        let total = at(5);
        Some(Self {
            scatter_ms: at(1),
            cull_ms: at(2),
            sort_ms: at(3),
            indirect_ms: at(4),
            graphics_ms: total,
            total_ms: total,
        })
    }

    /// 返回各阶段独立增量耗时（毫秒）：`(scatter, cull, sort, indirect, graphics)`。
    #[must_use]
    pub fn stage_durations_ms(&self) -> (f32, f32, f32, f32, f32) {
        let scatter = self.scatter_ms.max(0.0);
        let cull = (self.cull_ms - self.scatter_ms).max(0.0);
        let sort = (self.sort_ms - self.cull_ms).max(0.0);
        let indirect = (self.indirect_ms - self.sort_ms).max(0.0);
        let graphics = (self.graphics_ms - self.indirect_ms).max(0.0);
        (scatter, cull, sort, indirect, graphics)
    }
}

/// 退役帧槽位读回结果：同时携带解析后的真实事件树、截断状态与同源派生的 [`FrameTiming`]。
#[derive(Clone, Debug, PartialEq)]
pub struct RetiredTimingFrame {
    /// 本帧实际写入并读回的时间戳槽位数（`0..=128`）。
    pub used_marks: u32,
    /// 本帧是否因超 `128` 槽安全截断了部分 GPU 时间戳。
    pub timestamps_truncated: bool,
    /// 硬件是否支持时间戳查询。
    pub timestamp_supported: bool,
    /// 原始 64 位时间戳数组（长度等于实际读回的 `used_marks`）。
    pub raw_ticks: Vec<u64>,
    /// 已回填 `gpu_ms` 的真实 `PassScope` 事件树。
    pub events: Vec<PassEventNode>,
    /// 由 `events` 100% 同源派生的 F9 `FrameTiming`。
    pub frame_timing: Option<FrameTiming>,
}

/// 单个在飞帧槽位的纯状态记录（同时用于无 GPU 单元测试与真实池管理）。
#[derive(Clone, Debug, Default)]
struct DynamicSlotState {
    /// 上一次在该槽位实际写入的时间戳数（用于下一轮按需精准重置 `0..prev_used_marks`）。
    dirty_marks: u32,
    /// 本帧当前已写入的时间戳数（`0..=MAX_QUERIES_PER_FRAME`）。
    used_marks: u32,
    /// 是否发生过超 `MAX_QUERIES_PER_FRAME` 的安全截断。
    truncated: bool,
    /// 是否已完成至少一次全槽初始化重置（仅不支持 `hostQueryReset` 的回退路径需要）。
    initialized: bool,
    /// 是否存在已录制且尚未读回的退役查询。
    pending_readback: bool,
    /// 本帧录制的逻辑 `PassScope` 事件树骨架。
    events: Vec<PassEventNode>,
}

/// 按 `frames_in_flight` 隔离的动态时间戳查询池（彻底取代固定 6 槽 `TimestampRing`）。
#[derive(Debug)]
pub struct DynamicTimestampPool {
    pool: vk::QueryPool,
    max_queries_per_frame: u32,
    period_ns: f32,
    valid_bits: u32,
    timestamp_supported: bool,
    enabled: bool,
    slots: Vec<DynamicSlotState>,
    last_timing: Option<FrameTiming>,
    last_retired: Option<RetiredTimingFrame>,
}

impl DynamicTimestampPool {
    /// 创建按 `slot_count` 隔离、单帧上限 `MAX_QUERIES_PER_FRAME`（128）的动态时间戳池。
    ///
    /// 当设备支持 `hostQueryReset` 时，构造期一次性重置全池，此后每帧仅按 `0..prev_used_marks`
    /// 动态重置已脏槽位，避免无谓的 128 槽全量重置开销。
    ///
    /// # Errors
    /// 当底层 Vulkan 查询池创建失败时返回 [`GpuError::Vulkan`]。
    pub fn new(gpu: &Gpu, slot_count: usize) -> Result<Self, GpuError> {
        let count = slot_count.max(1);
        let max_queries_per_frame = MAX_QUERIES_PER_FRAME;
        let total = (count as u32).saturating_mul(max_queries_per_frame);
        let timestamp_supported = gpu.timestamp_supported();
        let pool = if timestamp_supported {
            let info = vk::QueryPoolCreateInfo::default()
                .query_type(vk::QueryType::TIMESTAMP)
                .query_count(total);
            let created =
                unsafe { gpu.device.create_query_pool(&info, None) }.map_err(GpuError::Vulkan)?;
            if gpu.features.host_query_reset {
                // SAFETY: 查询池刚创建且未被任何命令缓冲区引用，一次性清零所有槽位。
                unsafe {
                    gpu.device.reset_query_pool(created, 0, total);
                }
            }
            created
        } else {
            vk::QueryPool::null()
        };

        let mut slots = vec![DynamicSlotState::default(); count];
        if gpu.features.host_query_reset {
            for s in &mut slots {
                s.initialized = true;
            }
        }

        Ok(Self {
            pool,
            max_queries_per_frame,
            period_ns: gpu.properties.limits.timestamp_period,
            valid_bits: gpu.families.timestamp_valid_bits,
            timestamp_supported,
            enabled: false,
            slots,
            last_timing: None,
            last_retired: None,
        })
    }

    /// 启停动态时间戳与事件树采集；关闭时清空缓存并确保零查询/零重置。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            for s in &mut self.slots {
                s.pending_readback = false;
                s.events.clear();
                s.truncated = false;
            }
            self.last_timing = None;
            self.last_retired = None;
        }
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    #[must_use]
    pub const fn is_timestamp_supported(&self) -> bool {
        self.timestamp_supported
    }

    #[must_use]
    pub const fn max_queries_per_frame(&self) -> u32 {
        self.max_queries_per_frame
    }

    #[must_use]
    pub const fn valid_bits(&self) -> u32 {
        self.valid_bits
    }

    #[must_use]
    pub const fn last_timing(&self) -> Option<FrameTiming> {
        self.last_timing
    }

    #[must_use]
    pub fn last_retired(&self) -> Option<&RetiredTimingFrame> {
        self.last_retired.as_ref()
    }

    /// 开始录制目标帧槽位：仅对上一轮实际写脏的 `0..dirty_marks` 执行按需重置。
    ///
    /// # Safety
    /// 调用方须保证 `cmd` 处于录制状态、属于 `gpu`，且 `slot` 对应前序帧围栏已退役。
    pub unsafe fn begin_slot(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        slot: usize,
    ) -> Result<(), GpuError> {
        if !self.enabled {
            return Ok(());
        }
        let slot_idx = slot % self.slots.len();
        let state = &mut self.slots[slot_idx];
        let first = (slot_idx as u32).saturating_mul(self.max_queries_per_frame);

        if self.timestamp_supported && self.pool != vk::QueryPool::null() {
            let reset_count = if !state.initialized {
                state.initialized = true;
                self.max_queries_per_frame
            } else {
                state.dirty_marks
            };
            if reset_count > 0 {
                if gpu.features.host_query_reset {
                    // SAFETY: 目标槽位前序帧已退役，仅重置上一轮实际写入的 `0..reset_count` 槽位。
                    unsafe {
                        gpu.device.reset_query_pool(self.pool, first, reset_count);
                    }
                } else {
                    // SAFETY: 命令缓冲区处于录制状态且在后续时间戳写入之前执行重置。
                    unsafe {
                        gpu.device
                            .cmd_reset_query_pool(cmd, self.pool, first, reset_count);
                    }
                }
            }
        }

        state.dirty_marks = 0;
        state.used_marks = 0;
        state.truncated = false;
        state.pending_readback = true;
        state.events.clear();
        Ok(())
    }

    /// 尝试向当前槽位写入一个 GPU 时间戳标记；若已达 `MAX_QUERIES_PER_FRAME`（128）则安全截断。
    ///
    /// 返回槽位内局部标记索引（`0..128`）；关闭、硬件不支持或超限时返回 `None`，严禁 panic。
    ///
    /// # Safety
    /// 调用方须保证 `cmd` 处于录制状态且属于 `gpu`。
    pub unsafe fn write_mark(
        &mut self,
        gpu: &Gpu,
        cmd: vk::CommandBuffer,
        slot: usize,
        stage: vk::PipelineStageFlags,
    ) -> Option<u32> {
        if !self.enabled || !self.timestamp_supported || self.pool == vk::QueryPool::null() {
            return None;
        }
        let slot_idx = slot % self.slots.len();
        let state = &mut self.slots[slot_idx];
        if state.used_marks >= self.max_queries_per_frame {
            state.truncated = true;
            return None;
        }
        let local_mark = state.used_marks;
        state.used_marks += 1;
        state.dirty_marks = state.dirty_marks.max(state.used_marks);
        let query = (slot_idx as u32)
            .saturating_mul(self.max_queries_per_frame)
            .saturating_add(local_mark);
        // SAFETY: `query` 严格在 `[first, first + max_queries_per_frame)` 范围内且已重置。
        unsafe {
            gpu.device.cmd_write_timestamp(cmd, stage, self.pool, query);
        }
        Some(local_mark)
    }

    /// 向指定帧槽位的逻辑事件树追加节点（即使时间戳已超 128 槽截断，仍完整保留事件树骨架）。
    #[expect(
        clippy::too_many_arguments,
        reason = "Vulkan command recording and capture context forward multiple borrowed handles and metadata"
    )]
    pub(crate) fn push_event(
        &mut self,
        slot: usize,
        parent_id: Option<u32>,
        name: String,
        kind: PassEventKind,
        start_mark: Option<u32>,
        primitive_start: u32,
        primitive_count: u32,
    ) -> u32 {
        let slot_idx = slot % self.slots.len();
        let state = &mut self.slots[slot_idx];
        let event_id = state.events.len() as u32;
        state.events.push(PassEventNode {
            event_id,
            parent_id,
            name,
            kind,
            start_mark,
            end_mark: None,
            gpu_ms: None,
            primitive_start,
            primitive_count,
            indirect: None,
            rt_snapshot_indices: Vec::new(),
        });
        event_id
    }

    /// 为已入栈事件补填结束时间戳槽位。
    pub(crate) fn finish_event(&mut self, slot: usize, event_id: u32, end_mark: Option<u32>) {
        let slot_idx = slot % self.slots.len();
        if let Some(ev) = self.slots[slot_idx].events.get_mut(event_id as usize) {
            ev.end_mark = end_mark;
        }
    }

    /// 将截存锚点 RT 索引关联至指定事件节点。
    pub(crate) fn attach_rt_snapshot(&mut self, slot: usize, event_id: u32, snapshot_index: usize) {
        let slot_idx = slot % self.slots.len();
        if let Some(ev) = self.slots[slot_idx].events.get_mut(event_id as usize) {
            ev.rt_snapshot_indices.push(snapshot_index);
        }
    }

    /// 查询指定槽位当前已写入的 `used_marks` 数量。
    #[must_use]
    pub fn slot_used_marks(&self, slot: usize) -> u32 {
        self.slots
            .get(slot % self.slots.len())
            .map_or(0, |s| s.used_marks)
    }

    /// 查询指定槽位是否发生过超限截断。
    #[must_use]
    pub fn slot_truncated(&self, slot: usize) -> bool {
        self.slots
            .get(slot % self.slots.len())
            .is_some_and(|s| s.truncated)
    }

    /// 在目标槽位围栏已完成（帧已退役）的前提下，零阻塞按 `0..used_marks` 读回时间戳与事件树。
    ///
    /// 严格不传入 `VK_QUERY_RESULT_WAIT_BIT`；若驱动返回 `VK_NOT_READY` 则保持缓存值不阻塞。
    pub fn try_read_retired(&mut self, gpu: &Gpu, slot: usize) -> Option<RetiredTimingFrame> {
        self.read_slot_internal(gpu, slot, false).ok().flatten()
    }

    /// 阻塞按 `0..used_marks` 读回指定槽位（供离屏测试与 `read_frame_timing` / `read_gpu_ms` 复用）。
    ///
    /// # Errors
    /// 当底层 Vulkan 查询池读取失败时返回 [`GpuError::Vulkan`]。
    pub fn read_slot_blocking(
        &mut self,
        gpu: &Gpu,
        slot: usize,
    ) -> Result<Option<RetiredTimingFrame>, GpuError> {
        self.read_slot_internal(gpu, slot, true)
    }

    fn read_slot_internal(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        blocking: bool,
    ) -> Result<Option<RetiredTimingFrame>, GpuError> {
        if !self.enabled {
            return Ok(None);
        }
        let slot_idx = slot % self.slots.len();
        if !self.slots[slot_idx].pending_readback {
            return Ok(self.last_retired.clone());
        }

        let used_marks = self.slots[slot_idx].used_marks;
        let truncated = self.slots[slot_idx].truncated;
        let first = (slot_idx as u32).saturating_mul(self.max_queries_per_frame);

        let raw_ticks =
            if self.timestamp_supported && self.pool != vk::QueryPool::null() && used_marks > 0 {
                let mut raw = vec![0u64; used_marks as usize];
                let flags = if blocking {
                    vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT
                } else {
                    vk::QueryResultFlags::TYPE_64
                };
                // SAFETY: 仅请求实际写入的 `0..used_marks`，规避固定 128 槽线性读回开销。
                let res = unsafe {
                    gpu.device
                        .get_query_pool_results(self.pool, first, &mut raw, flags)
                };
                match res {
                    Ok(()) => raw,
                    Err(vk::Result::NOT_READY) if !blocking => {
                        return Ok(self.last_retired.clone());
                    }
                    Err(err) if blocking => {
                        self.slots[slot_idx].pending_readback = false;
                        return Err(GpuError::Vulkan(err));
                    }
                    Err(_) => {
                        self.slots[slot_idx].pending_readback = false;
                        return Ok(self.last_retired.clone());
                    }
                }
            } else {
                Vec::new()
            };

        let mut events = self.slots[slot_idx].events.clone();
        resolve_event_gpu_ms(&mut events, &raw_ticks, self.valid_bits, self.period_ns);
        let frame_timing = derive_frame_timing_from_events(&events);

        self.slots[slot_idx].pending_readback = false;
        if let Some(t) = frame_timing {
            self.last_timing = Some(t);
        }
        let retired = RetiredTimingFrame {
            used_marks,
            timestamps_truncated: truncated,
            timestamp_supported: self.timestamp_supported,
            raw_ticks,
            events,
            frame_timing,
        };
        self.last_retired = Some(retired.clone());
        Ok(Some(retired))
    }

    /// 销毁底层查询池。
    pub fn destroy(&self, gpu: &Gpu) {
        if self.pool != vk::QueryPool::null() {
            // SAFETY: 调用方保证设备已无在飞命令缓冲区引用该查询池。
            unsafe { gpu.device.destroy_query_pool(self.pool, None) };
        }
    }
}

/// 根据读回的原始 64 位时间戳切片，为事件树中每个节点的 `gpu_ms` 回填实测毫秒数。
pub fn resolve_event_gpu_ms(
    events: &mut [PassEventNode],
    raw_ticks: &[u64],
    valid_bits: u32,
    period_ns: f32,
) {
    for ev in events {
        ev.gpu_ms = match (ev.start_mark, ev.end_mark) {
            (Some(s), Some(e)) => {
                let start = raw_ticks.get(s as usize).copied();
                let end = raw_ticks.get(e as usize).copied();
                match (start, end) {
                    (Some(sv), Some(ev_tick)) => {
                        timestamp_elapsed_ms(sv, ev_tick, valid_bits, period_ns)
                    }
                    _ => None,
                }
            }
            _ => None,
        };
    }
}

/// 轻量级单次 GPU 时间戳作用域（供独立基准工具与 SDF 管线测试复用）。
#[derive(Debug)]
pub struct TimestampScope {
    pool: vk::QueryPool,
    /// 查询池中的时间戳数量。
    pub count: u32,
    /// 每个时间戳滴答对应的纳秒数。
    period: f32,
    /// 最近一次读回的原始 GPU 滴答值。
    raw: Vec<u64>,
}

impl TimestampScope {
    /// 创建包含 `count` 个时间戳的作用域。
    ///
    /// # Errors
    /// 当查询池创建失败时返回 [`GpuError::Vulkan`]。
    pub fn new(gpu: &Gpu, count: u32) -> Result<Self, GpuError> {
        let count = count.max(1);
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(count);
        let pool =
            unsafe { gpu.device.create_query_pool(&info, None) }.map_err(GpuError::Vulkan)?;
        Ok(Self {
            pool,
            count,
            period: gpu.properties.limits.timestamp_period,
            raw: Vec::new(),
        })
    }

    /// 原始时钟周期（每滴答对应的纳秒数）。
    #[must_use]
    pub const fn period(&self) -> f32 {
        self.period
    }

    /// 重置查询池中的所有时间戳。
    ///
    /// # Errors
    /// 当宿主端无法重置查询池时返回 [`GpuError::UnsupportedFeatures`]。
    pub fn reset(&self, gpu: &Gpu) -> Result<(), GpuError> {
        if gpu.features.host_query_reset {
            // SAFETY: 查询池当前未被使用：使用过它的帧已退役。
            unsafe { gpu.device.reset_query_pool(self.pool, 0, self.count) };
            Ok(())
        } else {
            Err(GpuError::UnsupportedFeatures(vec!["hostQueryReset"]))
        }
    }

    /// 在命令缓冲区内录制查询池重置命令。
    ///
    /// # Safety
    /// 命令缓冲区必须处于录制状态、属于 `gpu`，且尚未包含针对本查询池的时间戳。
    pub unsafe fn reset_in_command_buffer(&self, gpu: &Gpu, cmd: vk::CommandBuffer) {
        // SAFETY: 调用方保证命令缓冲区处于录制状态且属于 `gpu`。
        unsafe {
            gpu.device
                .cmd_reset_query_pool(cmd, self.pool, 0, self.count);
        }
    }

    /// 向命令缓冲区写入一个时间戳。
    ///
    /// # Safety
    /// 命令缓冲区必须处于录制状态且属于 `gpu`。
    pub unsafe fn write_at(
        &self,
        gpu: &Gpu,
        command_buffer: vk::CommandBuffer,
        index: u32,
        stage: vk::PipelineStageFlags,
    ) {
        // SAFETY: 调用方保证命令缓冲区处于录制状态且属于 `gpu`。
        unsafe {
            gpu.device
                .cmd_write_timestamp(command_buffer, stage, self.pool, index);
        }
    }

    /// 向命令缓冲区写入一个时间戳。
    ///
    /// # Safety
    /// 命令缓冲区必须处于录制状态且属于 `gpu`。
    pub unsafe fn write(&self, gpu: &Gpu, command_buffer: vk::CommandBuffer, index: u32) {
        // SAFETY: 调用方保证命令缓冲区处于录制状态。
        unsafe {
            self.write_at(
                gpu,
                command_buffer,
                index,
                vk::PipelineStageFlags::ALL_COMMANDS,
            )
        };
    }

    /// 读回所有时间戳。
    ///
    /// # Errors
    /// 当无法获取查询结果时返回 [`GpuError::Vulkan`]。
    pub fn read(&mut self, gpu: &Gpu) -> Result<Vec<f32>, GpuError> {
        let mut raw = vec![0u64; self.count as usize];
        let result = unsafe {
            gpu.device.get_query_pool_results(
                self.pool,
                0,
                &mut raw,
                vk::QueryResultFlags::TYPE_64 | vk::QueryResultFlags::WAIT,
            )
        };
        result.map_err(GpuError::Vulkan)?;
        self.raw = raw;
        Ok(self.values())
    }

    /// 计算两个时间戳之间经过的毫秒数。
    #[must_use]
    pub fn elapsed_ms(&self, from: usize, to: usize) -> Option<f32> {
        let start = self.raw.get(from).copied()?;
        let end = self.raw.get(to).copied()?;
        if end < start {
            return None;
        }
        Some((end - start) as f32 * self.period / 1_000_000.0)
    }

    /// 实际读回的时间戳数量。
    #[must_use]
    pub fn raw_len(&self) -> usize {
        self.raw.len()
    }

    /// 帧耗时明细（累计毫秒数）。
    #[must_use]
    pub fn frame_timing(&self) -> FrameTiming {
        let at = |index: usize| self.elapsed_ms(0, index).unwrap_or(0.0);
        FrameTiming {
            scatter_ms: at(1),
            cull_ms: at(2),
            sort_ms: at(3),
            indirect_ms: at(4),
            graphics_ms: at(5),
            total_ms: at(5),
        }
    }

    /// 最近一次读回的时间戳值（毫秒）。
    #[must_use]
    pub fn values(&self) -> Vec<f32> {
        self.raw
            .iter()
            .map(|value| *value as f32 * self.period / 1_000_000.0)
            .collect()
    }

    /// 销毁查询池。
    pub fn destroy(&self, gpu: &Gpu) {
        unsafe { gpu.device.destroy_query_pool(self.pool, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scope(raw: Vec<u64>) -> TimestampScope {
        TimestampScope {
            pool: vk::QueryPool::null(),
            count: 4,
            period: 1.0,
            raw,
        }
    }

    #[test]
    fn an_unmeasured_pair_has_no_duration() {
        assert_eq!(scope(Vec::new()).elapsed_ms(0, 1), None);
    }

    #[test]
    fn the_duration_is_the_difference_between_two_ticks() {
        let scope = scope(vec![10, 2_500_010, 10_000_010, 10_000_010]);
        assert_eq!(scope.elapsed_ms(0, 1), Some(2.5));
        assert_eq!(scope.elapsed_ms(1, 2), Some(7.5));
        assert_eq!(scope.elapsed_ms(2, 3), Some(0.0));
    }

    #[test]
    fn a_backwards_pair_is_rejected() {
        assert_eq!(scope(vec![12, 10]).elapsed_ms(0, 1), None);
    }

    #[test]
    fn a_large_absolute_timestamp_does_not_swallow_the_difference() {
        let base = 1_794_370_484_994_390_592u64;
        let scope = scope(vec![base, base + 2_000_000, base + 4_000_000]);
        assert_eq!(scope.elapsed_ms(0, 1), Some(2.0));
        assert_eq!(scope.elapsed_ms(0, 2), Some(4.0));
    }

    #[test]
    fn frame_timing_from_ticks_and_stage_deltas() {
        let ticks = [
            1_000u64, 1_500_000, 2_500_000, 4_000_000, 4_500_000, 8_000_000,
        ];
        let timing = FrameTiming::from_ticks(&ticks, 1.0).expect("valid ticks");
        assert!((timing.total_ms - 7.999).abs() < 0.01);
        let (scatter, cull, sort, indirect, graphics) = timing.stage_durations_ms();
        assert!((scatter - 1.499).abs() < 0.01);
        assert!((cull - 1.0).abs() < 0.01);
        assert!((sort - 1.5).abs() < 0.01);
        assert!((indirect - 0.5).abs() < 0.01);
        assert!((graphics - 3.5).abs() < 0.01);
        assert!(FrameTiming::from_ticks(&[0, 1], 1.0).is_none());
        assert!(FrameTiming::from_ticks(&ticks, 0.0).is_none());
    }

    #[test]
    fn timestamp_tick_delta_masks_and_wraps_for_sub_64bit_counters() {
        // valid_bits == 0 表示硬件不支持时间戳。
        assert_eq!(timestamp_tick_delta(10, 20, 0), None);
        // 32 位计数器回绕：从 0xFFFF_FF00 走到 0x0000_0100 应为 0x200 滴答。
        assert_eq!(
            timestamp_tick_delta(0xFFFF_FF00, 0x0000_0100, 32),
            Some(0x200)
        );
        // 高位噪声被 valid_bits 掩码剥离。
        assert_eq!(
            timestamp_tick_delta(0xDEAD_0000_0000_0010, 0xBEEF_0000_0000_0030, 36),
            Some(0x20)
        );
        // 64 位倒退应安全返回 None。
        assert_eq!(timestamp_tick_delta(100, 90, 64), None);
        assert_eq!(timestamp_elapsed_ms(1000, 3_001_000, 64, 1.0), Some(3.0));
        assert_eq!(timestamp_elapsed_ms(1000, 3_001_000, 64, 0.0), None);
    }

    #[test]
    fn resolve_event_gpu_ms_handles_truncated_marks_without_dropping_skeleton() {
        let mut events = vec![
            PassEventNode {
                event_id: 0,
                parent_id: None,
                name: "FrameRoot".to_string(),
                kind: PassEventKind::FrameRoot,
                start_mark: Some(0),
                end_mark: Some(1),
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 10,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
            PassEventNode {
                event_id: 1,
                parent_id: Some(0),
                name: "TruncatedPass".to_string(),
                kind: PassEventKind::UiPass {
                    pass_index: 0,
                    min_z: 0,
                    max_z: 0,
                },
                start_mark: Some(127),
                end_mark: None,
                gpu_ms: None,
                primitive_start: 0,
                primitive_count: 10,
                indirect: None,
                rt_snapshot_indices: Vec::new(),
            },
        ];
        let raw = vec![100u64, 2_100_100u64];
        resolve_event_gpu_ms(&mut events, &raw, 64, 1.0);
        assert!((events[0].gpu_ms.expect("root ms") - 2.1).abs() < 1e-4);
        assert_eq!(events[1].gpu_ms, None);
    }
}
