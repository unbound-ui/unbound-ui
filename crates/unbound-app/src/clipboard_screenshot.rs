use std::fmt;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use unbound_abi::{NodeFlags, NodeTag};
use unbound_devtools::{DevToolsSnapshot, DevToolsStrings};
use unbound_gpu::capture::DualLayerEpoch;
use unbound_gpu::snapshot::clamp_roi_physical;
use unbound_gpu::vk::Format;
use unbound_math::{Rect, Vec2};
use unbound_platform::{MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_IMAGE_DIMENSION};
use unbound_world::{NodeId, UiWorld};

use crate::render_capture_store::{RenderCaptureError, RenderCaptureRequest, WindowRenderability};
use crate::{AppRuntime, Application, DirtyFlags, inspector};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContextMenuScreenshotPolicy {
    #[default]
    FollowDevTools,
    Always,
    Disabled,
}

impl ContextMenuScreenshotPolicy {
    #[must_use]
    pub const fn injects_context_menu_item(
        self,
        devtools_policy: unbound_devtools::DevToolsPolicy,
    ) -> bool {
        match self {
            Self::FollowDevTools => devtools_policy.injects_context_menu_item(),
            Self::Always => true,
            Self::Disabled => false,
        }
    }
}

const DEFAULT_CLIPBOARD_SCREENSHOT_TIMEOUT_MS: u64 = 3000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipboardScreenshotError {
    EmptyOrClippedOut,
    NodeNotFound(String),
    OutOfBounds {
        roi: [u32; 4],
        extent: (u32, u32),
    },
    DimensionExceeded {
        width: u32,
        height: u32,
        max_dimension: u32,
    },
    PayloadTooLarge {
        bytes: usize,
        limit: usize,
    },
    UnsupportedFormat(String),
    CaptureAbortedResize,
    CaptureAbortedDeviceLost,
    MissingFinalColor,
    EpochMismatch,
    CaptureFailed(String),
    ClipboardFailed(String),
}

impl fmt::Display for ClipboardScreenshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyOrClippedOut => {
                f.write_str("target region is empty or clipped out of viewport")
            }
            Self::NodeNotFound(node_id) => {
                write!(f, "node {node_id} not found in screen geometry")
            }
            Self::OutOfBounds { roi, extent } => {
                write!(
                    f,
                    "physical ROI [{}, {}, {}, {}] is out of bounds for {}x{}",
                    roi[0], roi[1], roi[2], roi[3], extent.0, extent.1
                )
            }
            Self::DimensionExceeded {
                width,
                height,
                max_dimension,
            } => write!(
                f,
                "image dimensions {width}x{height} exceed clipboard limit {max_dimension}px"
            ),
            Self::PayloadTooLarge { bytes, limit } => {
                write!(
                    f,
                    "image payload {bytes} bytes exceeds clipboard limit {limit} bytes"
                )
            }
            Self::UnsupportedFormat(desc) => {
                write!(f, "unsupported pixel format for screenshot copy: {desc}")
            }
            Self::CaptureAbortedResize => {
                f.write_str("screenshot aborted because the window was resized")
            }
            Self::CaptureAbortedDeviceLost => {
                f.write_str("screenshot aborted because the graphics device was lost")
            }
            Self::MissingFinalColor => {
                f.write_str("capture result does not contain a FinalColor texture")
            }
            Self::EpochMismatch => {
                f.write_str("capture epoch does not match armed screenshot request")
            }
            Self::CaptureFailed(err) => write!(f, "capture failed: {err}"),
            Self::ClipboardFailed(err) => write!(f, "clipboard write failed: {err}"),
        }
    }
}

impl std::error::Error for ClipboardScreenshotError {}

#[derive(Debug)]
pub enum ClipboardScreenshotStage {
    WaitingMenuDismiss,
    ReadyToArm,
    WaitingReadback {
        rx: Receiver<Result<u64, RenderCaptureError>>,
    },
}

#[derive(Debug)]
pub struct PendingClipboardScreenshot {
    pub logical_roi: Rect,
    pub raster_scale: f32,
    pub armed_epoch: DualLayerEpoch,
    pub stage: ClipboardScreenshotStage,
}

pub fn resolve_logical_screenshot_roi(
    screen_rect: Rect,
    visible_clip: Option<Rect>,
    clipped_out: bool,
) -> Result<Rect, ClipboardScreenshotError> {
    if clipped_out {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    let clipped = match visible_clip {
        Some(clip) => screen_rect.intersect(&clip),
        None => screen_rect,
    };
    let finite = clipped.origin.x.is_finite()
        && clipped.origin.y.is_finite()
        && clipped.size.x.is_finite()
        && clipped.size.y.is_finite();
    if !finite || clipped.is_empty() || clipped.size.x <= 0.0 || clipped.size.y <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    Ok(clipped)
}

pub fn compute_physical_screenshot_roi(
    logical_roi: Rect,
    raster_scale: f32,
    src_extent: (u32, u32),
) -> Result<[u32; 4], ClipboardScreenshotError> {
    let (src_w, src_h) = src_extent;
    if !raster_scale.is_finite() || raster_scale <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }
    let finite = logical_roi.origin.x.is_finite()
        && logical_roi.origin.y.is_finite()
        && logical_roi.size.x.is_finite()
        && logical_roi.size.y.is_finite();
    if !finite || logical_roi.size.x <= 0.0 || logical_roi.size.y <= 0.0 {
        return Err(ClipboardScreenshotError::EmptyOrClippedOut);
    }

    let x0_f = (logical_roi.origin.x * raster_scale).floor().max(0.0);
    let y0_f = (logical_roi.origin.y * raster_scale).floor().max(0.0);
    let x1_f = ((logical_roi.origin.x + logical_roi.size.x) * raster_scale)
        .ceil()
        .max(0.0);
    let y1_f = ((logical_roi.origin.y + logical_roi.size.y) * raster_scale)
        .ceil()
        .max(0.0);

    let x = float_to_u32_saturating(x0_f);
    let y = float_to_u32_saturating(y0_f);
    let x1 = float_to_u32_saturating(x1_f);
    let y1 = float_to_u32_saturating(y1_f);
    let w = x1.saturating_sub(x);
    let h = y1.saturating_sub(y);

    if src_w == 0 || src_h == 0 || x >= src_w || y >= src_h || w == 0 || h == 0 {
        return Err(ClipboardScreenshotError::OutOfBounds {
            roi: [x, y, w, h],
            extent: src_extent,
        });
    }

    let clamped = clamp_roi_physical([x, y, w, h], src_extent).ok_or(
        ClipboardScreenshotError::OutOfBounds {
            roi: [x, y, w, h],
            extent: src_extent,
        },
    )?;

    if clamped[2] > MAX_CLIPBOARD_IMAGE_DIMENSION || clamped[3] > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(ClipboardScreenshotError::DimensionExceeded {
            width: clamped[2],
            height: clamped[3],
            max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
        });
    }

    Ok(clamped)
}

#[inline]
fn float_to_u32_saturating(v: f32) -> u32 {
    if !v.is_finite() || v <= 0.0 {
        0
    } else if v >= u32::MAX as f32 {
        u32::MAX
    } else {
        v as u32
    }
}

pub fn validate_supported_color_format(
    format: Format,
    is_depth: bool,
) -> Result<bool, ClipboardScreenshotError> {
    if is_depth {
        return Err(ClipboardScreenshotError::UnsupportedFormat(
            "depth attachment".to_owned(),
        ));
    }
    match format {
        Format::B8G8R8A8_SRGB | Format::B8G8R8A8_UNORM => Ok(true),
        Format::R8G8B8A8_SRGB | Format::R8G8B8A8_UNORM => Ok(false),
        other => Err(ClipboardScreenshotError::UnsupportedFormat(format!(
            "{other:?}"
        ))),
    }
}

pub fn swap_bgra_to_rgba(bytes: &mut [u8]) -> Result<(), ClipboardScreenshotError> {
    if bytes.len() % 4 != 0 {
        return Err(ClipboardScreenshotError::UnsupportedFormat(format!(
            "buffer length {} is not divisible by 4",
            bytes.len()
        )));
    }
    for px in bytes.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok(())
}

pub fn crop_rgba8_roi(
    full_rgba: &[u8],
    src_width: u32,
    src_height: u32,
    roi: [u32; 4],
) -> Result<Vec<u8>, ClipboardScreenshotError> {
    let [roi_x, roi_y, roi_w, roi_h] = roi;
    if src_width == 0
        || src_height == 0
        || roi_x >= src_width
        || roi_y >= src_height
        || roi_w == 0
        || roi_h == 0
        || roi_x.saturating_add(roi_w) > src_width
        || roi_y.saturating_add(roi_h) > src_height
    {
        return Err(ClipboardScreenshotError::OutOfBounds {
            roi,
            extent: (src_width, src_height),
        });
    }

    if roi_w > MAX_CLIPBOARD_IMAGE_DIMENSION || roi_h > MAX_CLIPBOARD_IMAGE_DIMENSION {
        return Err(ClipboardScreenshotError::DimensionExceeded {
            width: roi_w,
            height: roi_h,
            max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
        });
    }

    let expected_src_len = (src_width as usize)
        .checked_mul(src_height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or(ClipboardScreenshotError::PayloadTooLarge {
            bytes: usize::MAX,
            limit: MAX_CLIPBOARD_BYTES,
        })?;
    if full_rgba.len() != expected_src_len {
        return Err(ClipboardScreenshotError::CaptureFailed(format!(
            "source buffer length {} does not match {}x{}x4 ({})",
            full_rgba.len(),
            src_width,
            src_height,
            expected_src_len
        )));
    }

    let src_stride = (src_width as usize).saturating_mul(4);
    let dst_stride = (roi_w as usize).saturating_mul(4);
    let dst_len = dst_stride.checked_mul(roi_h as usize).ok_or(
        ClipboardScreenshotError::PayloadTooLarge {
            bytes: usize::MAX,
            limit: MAX_CLIPBOARD_BYTES,
        },
    )?;

    let mut cropped = Vec::with_capacity(dst_len);
    for row in 0..(roi_h as usize) {
        let start = (roi_y as usize + row)
            .saturating_mul(src_stride)
            .saturating_add((roi_x as usize).saturating_mul(4));
        let end = start.saturating_add(dst_stride);
        let slice = full_rgba
            .get(start..end)
            .ok_or(ClipboardScreenshotError::OutOfBounds {
                roi,
                extent: (src_width, src_height),
            })?;
        cropped.extend_from_slice(slice);
    }

    Ok(cropped)
}

fn map_capture_error(err: RenderCaptureError) -> ClipboardScreenshotError {
    match err {
        RenderCaptureError::CaptureAbortedResize => ClipboardScreenshotError::CaptureAbortedResize,
        RenderCaptureError::CaptureAbortedDeviceLost => {
            ClipboardScreenshotError::CaptureAbortedDeviceLost
        }
        other => ClipboardScreenshotError::CaptureFailed(other.to_string()),
    }
}

fn map_clipboard_error(err: String, payload_bytes: usize) -> ClipboardScreenshotError {
    let lower = err.to_ascii_lowercase();
    if lower.contains("too large") || lower.contains("exceeds") || lower.contains("limit") {
        ClipboardScreenshotError::PayloadTooLarge {
            bytes: payload_bytes,
            limit: MAX_CLIPBOARD_BYTES,
        }
    } else {
        ClipboardScreenshotError::ClipboardFailed(err)
    }
}

fn epoch_change_error(armed: DualLayerEpoch, current: DualLayerEpoch) -> ClipboardScreenshotError {
    if current.device_epoch != armed.device_epoch {
        ClipboardScreenshotError::CaptureAbortedDeviceLost
    } else {
        ClipboardScreenshotError::CaptureAbortedResize
    }
}

fn is_full_page_scroll_container(world: &UiWorld, id: NodeId, viewport: Vec2) -> bool {
    let data = world.node(id);
    let is_scroll = matches!(data.tag(), NodeTag::Scroll)
        || data.desc.has(NodeFlags::SCROLL_X)
        || data.desc.has(NodeFlags::SCROLL_Y);
    if !is_scroll {
        return false;
    }
    let rect = data.world_rect;
    let vp_area = (viewport.x * viewport.y).max(1.0);
    let node_area = (rect.size.x * rect.size.y).max(0.0);
    if node_area / vp_area >= 0.70
        || (viewport.x > 0.0
            && viewport.y > 0.0
            && rect.size.x >= viewport.x * 0.85
            && rect.size.y >= viewport.y * 0.85)
    {
        return true;
    }
    world.debug_meta(id).is_some_and(|meta| {
        let name = meta
            .role_name
            .as_deref()
            .or(meta.semantic_id.as_deref())
            .unwrap_or("");
        matches!(
            name,
            "PageScroll" | "MainScroll" | "ContentViewport" | "RootScroll"
        )
    })
}

fn is_semantic_or_control_container(world: &UiWorld, id: NodeId) -> bool {
    let Some(meta) = world.debug_meta(id) else {
        return false;
    };
    meta.role_name
        .as_deref()
        .is_some_and(is_semantic_boundary_label)
        || meta
            .semantic_id
            .as_deref()
            .is_some_and(is_semantic_boundary_label)
}

#[must_use]
pub(crate) fn resolve_screenshot_target_node(
    world: &UiWorld,
    start_id: NodeId,
    viewport: Vec2,
) -> NodeId {
    let root = world.root();
    if start_id == root {
        return start_id;
    }
    let mut cur = start_id;
    for _ in 0..128 {
        let data = world.node(cur);
        if cur == root || data.parent == cur {
            break;
        }
        if is_full_page_scroll_container(world, cur, viewport) {
            break;
        }
        if is_semantic_or_control_container(world, cur) {
            return cur;
        }
        let parent = data.parent;
        if parent == cur || parent == root {
            break;
        }
        cur = parent;
    }
    start_id
}

fn is_semantic_boundary_label(name: &str) -> bool {
    matches!(
        name,
        "Card"
            | "SettingsCard"
            | "SettingsExpander"
            | "Notice"
            | "InfoBar"
            | "Alert"
            | "Banner"
            | "Toast"
            | "Dialog"
            | "Panel"
            | "Section"
            | "Tile"
            | "ListItem"
            | "TreeItem"
            | "Toolbar"
            | "TabBar"
            | "TitleBar"
    )
}

fn is_full_page_semantics_rect(rect: Rect, viewport: Vec2) -> bool {
    let vp_area = (viewport.x * viewport.y).max(1.0);
    let node_area = (rect.size.x * rect.size.y).max(0.0);
    node_area / vp_area >= 0.70
        || (viewport.x > 0.0
            && viewport.y > 0.0
            && rect.size.x >= viewport.x * 0.85
            && rect.size.y >= viewport.y * 0.85)
}

fn is_rect_clipped_out(screen_rect: Rect, visible_clip: Option<Rect>) -> bool {
    visible_clip.is_some_and(|clip| clip.is_empty() || screen_rect.intersect(&clip).is_empty())
}

fn snapshot_clip_state_for_key(
    snapshot: Option<&DevToolsSnapshot>,
    key: u64,
    screen_rect: Rect,
) -> (Option<Rect>, bool) {
    let visible_clip = snapshot
        .and_then(|snap| {
            snap.selected
                .as_ref()
                .filter(|sel| sel.key == key)
                .map(|sel| sel.clip_rect)
                .or_else(|| {
                    snap.nodes
                        .iter()
                        .find(|item| item.key == key)
                        .map(|item| item.clip_rect)
                })
        })
        .flatten();
    (visible_clip, is_rect_clipped_out(screen_rect, visible_clip))
}

fn resolve_projected_node_geometry_from_sources(
    snapshot: Option<&DevToolsSnapshot>,
    semantics: &unbound_a11y::Semantics,
    key: u64,
) -> Option<(Rect, Option<Rect>, bool)> {
    if let Some(snap) = snapshot {
        if let Some(selected) = snap.selected.as_ref().filter(|sel| sel.key == key) {
            let screen_rect = selected.box_model.border_rect;
            let visible_clip = selected.clip_rect;
            if !screen_rect.is_empty() {
                return Some((
                    screen_rect,
                    visible_clip,
                    is_rect_clipped_out(screen_rect, visible_clip),
                ));
            }
        }
        if let Some(node) = snap.nodes.iter().find(|item| item.key == key) {
            let screen_rect = node.world_rect;
            let visible_clip = node.clip_rect;
            if !screen_rect.is_empty() {
                return Some((
                    screen_rect,
                    visible_clip,
                    is_rect_clipped_out(screen_rect, visible_clip),
                ));
            }
        }
    }
    let sem_node = semantics.get(key)?;
    if sem_node.bounds.is_empty() {
        return None;
    }
    Some((sem_node.bounds, None, false))
}

fn resolve_non_world_context_menu_screenshot_geometry(
    semantics: &unbound_a11y::Semantics,
    snapshot: Option<&DevToolsSnapshot>,
    node_key: u64,
    viewport: Vec2,
) -> Option<(Rect, Option<Rect>, bool)> {
    if semantics.get(node_key).is_some() {
        let (target_key, screen_rect) =
            resolve_semantics_screenshot_target(semantics, node_key, viewport)?;
        let (visible_clip, clipped_out) =
            snapshot_clip_state_for_key(snapshot, target_key, screen_rect);
        return Some((screen_rect, visible_clip, clipped_out));
    }
    let (screen_rect, visible_clip, clipped_out) =
        resolve_projected_node_geometry_from_sources(snapshot, semantics, node_key)?;
    if node_key == semantics.root() || is_full_page_semantics_rect(screen_rect, viewport) {
        return None;
    }
    Some((screen_rect, visible_clip, clipped_out))
}

fn resolve_semantics_screenshot_target(
    semantics: &unbound_a11y::Semantics,
    start_key: u64,
    viewport: Vec2,
) -> Option<(u64, Rect)> {
    let root = semantics.root();
    if start_key == root {
        return None;
    }
    let start_node = semantics.get(start_key)?;
    if start_node.bounds.is_empty() || is_full_page_semantics_rect(start_node.bounds, viewport) {
        return None;
    }
    let mut cur = Some(start_key);
    for _ in 0..128 {
        let Some(id) = cur else {
            break;
        };
        if id == root {
            break;
        }
        let Some(node) = semantics.get(id) else {
            break;
        };
        if node.bounds.is_empty() || is_full_page_semantics_rect(node.bounds, viewport) {
            break;
        }
        if is_semantic_boundary_label(&node.label)
            || node.tags.iter().any(|tag| is_semantic_boundary_label(tag))
        {
            return Some((id, node.bounds));
        }
        cur = semantics.parent_of(id);
    }
    Some((start_key, start_node.bounds))
}

fn resolve_semantics_screenshot_target_at(
    semantics: &unbound_a11y::Semantics,
    pos: Vec2,
    viewport: Vec2,
) -> Option<(u64, Rect)> {
    let root = semantics.root();
    let mut best: Option<(u64, i32, f32)> = None;
    for (id, node) in semantics.iter() {
        if id == root || node.bounds.is_empty() || !node.bounds.contains_point(pos) {
            continue;
        }
        if is_full_page_semantics_rect(node.bounds, viewport) {
            continue;
        }
        let area = node.bounds.size.x * node.bounds.size.y;
        let replace = match best {
            None => true,
            Some((_, prev_z, prev_area)) => {
                node.z_index > prev_z || (node.z_index == prev_z && area < prev_area)
            }
        };
        if replace {
            best = Some((id, node.z_index, area));
        }
    }
    best.and_then(|(id, _, _)| resolve_semantics_screenshot_target(semantics, id, viewport))
}

impl<A: Application> AppRuntime<A> {
    #[must_use]
    pub const fn context_menu_screenshot_policy(&self) -> ContextMenuScreenshotPolicy {
        self.context_menu_screenshot_policy
    }

    pub fn set_context_menu_screenshot_policy(&mut self, policy: ContextMenuScreenshotPolicy) {
        let changed = self.context_menu_screenshot_policy != policy;
        self.context_menu_screenshot_policy = policy;
        self.ctx.context_menu_screenshot_policy = policy;
        if changed {
            self.force_rebuild = true;
            self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        }
    }

    #[must_use]
    pub(crate) fn resolve_projected_node_screenshot_geometry(
        &self,
        key: u64,
    ) -> Option<(Rect, Option<Rect>, bool)> {
        resolve_projected_node_geometry_from_sources(
            self.inspector.last_snapshot(),
            self.semantics(),
            key,
        )
    }

    pub fn request_context_menu_screenshot_at(
        &mut self,
        pos: Vec2,
    ) -> Result<(), ClipboardScreenshotError> {
        let scroll_offsets = self.collect_scroll_offsets();
        let geometry = inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
        let picked_key = if self.active_context_menus.is_empty() {
            self.inspector.pick_page_node_key(
                &self.world,
                self.router.regions(),
                pos,
                self.last_host_offset,
                &geometry,
            )
        } else {
            let filtered_regions: Vec<unbound_input::HitRegion> = self
                .router
                .regions()
                .iter()
                .filter(|region| {
                    let node = region.node;
                    let is_menu_owner = self.overlay_hit_owners.get(&node).is_some_and(|owner| {
                        self.active_context_menus
                            .iter()
                            .any(|m| m.owner_key == *owner)
                    });
                    if is_menu_owner {
                        return false;
                    }
                    !self.active_context_menus.iter().any(|menu| {
                        node == menu.root_panel_key
                            || node == menu.owner_key
                            || menu.levels.iter().any(|lvl| {
                                node == lvl.panel_key
                                    || (0..lvl.items.len()).any(|idx| {
                                        node == unbound_widgets::menu_item_node(lvl.panel_key, idx)
                                    })
                            })
                    })
                })
                .cloned()
                .collect();
            self.inspector.pick_page_node_key(
                &self.world,
                &filtered_regions,
                pos,
                self.last_host_offset,
                &geometry,
            )
        };
        let Some(node_key) = picked_key else {
            if let Some((target_key, screen_rect)) =
                resolve_semantics_screenshot_target_at(self.semantics(), pos, self.ctx.viewport)
            {
                let (visible_clip, clipped_out) = snapshot_clip_state_for_key(
                    self.inspector.last_snapshot(),
                    target_key,
                    screen_rect,
                );
                return self.request_region_screenshot_with_clip_state(
                    screen_rect,
                    visible_clip,
                    clipped_out,
                );
            }
            let err =
                ClipboardScreenshotError::NodeNotFound(format!("({:.1}, {:.1})", pos.x, pos.y));
            self.record_clipboard_screenshot_feedback(Err(err.clone()));
            return Err(err);
        };
        if let Some(hit_id) = self.world.find_key(node_key) {
            let target_id = resolve_screenshot_target_node(&self.world, hit_id, self.ctx.viewport);
            return self.request_node_screenshot(target_id);
        }
        if let Some((screen_rect, visible_clip, clipped_out)) =
            resolve_non_world_context_menu_screenshot_geometry(
                self.semantics(),
                self.inspector.last_snapshot(),
                node_key,
                self.ctx.viewport,
            )
        {
            return self.request_region_screenshot_with_clip_state(
                screen_rect,
                visible_clip,
                clipped_out,
            );
        }
        let err = ClipboardScreenshotError::NodeNotFound(format!("{node_key:#x}"));
        self.record_clipboard_screenshot_feedback(Err(err.clone()));
        Err(err)
    }

    pub fn request_region_screenshot(
        &mut self,
        screen_rect: Rect,
        visible_clip: Option<Rect>,
    ) -> Result<(), ClipboardScreenshotError> {
        self.request_region_screenshot_with_clip_state(screen_rect, visible_clip, false)
    }

    pub fn request_region_screenshot_with_clip_state(
        &mut self,
        screen_rect: Rect,
        visible_clip: Option<Rect>,
        clipped_out: bool,
    ) -> Result<(), ClipboardScreenshotError> {
        let logical_roi =
            match resolve_logical_screenshot_roi(screen_rect, visible_clip, clipped_out) {
                Ok(roi) => roi,
                Err(err) => {
                    self.record_clipboard_screenshot_feedback(Err(err.clone()));
                    return Err(err);
                }
            };

        let raster_scale = self.ctx.effective_scale().max(0.0);
        let armed_epoch = self.render_captures.epoch();
        self.pending_clipboard_screenshot = Some(PendingClipboardScreenshot {
            logical_roi,
            raster_scale,
            armed_epoch,
            stage: ClipboardScreenshotStage::WaitingMenuDismiss,
        });
        self.dismiss_menus_for_screenshot();
        self.dirty |= DirtyFlags::LAYOUT | DirtyFlags::PAINT;
        self.force_rebuild = true;
        Ok(())
    }

    pub fn request_node_screenshot(
        &mut self,
        node_id: NodeId,
    ) -> Result<(), ClipboardScreenshotError> {
        let scroll_offsets = self.collect_scroll_offsets();
        let screen_geometry = inspector::NodeScreenGeometry::compute(&self.world, &scroll_offsets);
        let Some(entry) = screen_geometry.get(node_id) else {
            let err = ClipboardScreenshotError::NodeNotFound(format!("{node_id:?}"));
            self.record_clipboard_screenshot_feedback(Err(err.clone()));
            return Err(err);
        };
        self.request_region_screenshot_with_clip_state(
            entry.screen_rect,
            entry.visible_clip,
            entry.clipped_out,
        )
    }

    #[must_use]
    pub fn has_pending_clipboard_screenshot(&self) -> bool {
        self.pending_clipboard_screenshot.is_some()
    }

    #[must_use]
    pub fn pending_clipboard_screenshot(&self) -> Option<&PendingClipboardScreenshot> {
        self.pending_clipboard_screenshot.as_ref()
    }

    #[must_use]
    pub fn last_clipboard_screenshot_feedback(
        &self,
    ) -> Option<&Result<(u32, u32), ClipboardScreenshotError>> {
        self.last_clipboard_screenshot_feedback.as_ref()
    }

    pub fn cancel_pending_clipboard_screenshot(&mut self) {
        self.pending_clipboard_screenshot = None;
    }

    pub fn advance_clipboard_screenshot_state(
        &mut self,
        renderability: WindowRenderability,
        now: Instant,
    ) -> bool {
        let Some(mut pending) = self.pending_clipboard_screenshot.take() else {
            return false;
        };

        let current_epoch = self.render_captures.epoch();
        if current_epoch != pending.armed_epoch {
            let err = epoch_change_error(pending.armed_epoch, current_epoch);
            self.record_clipboard_screenshot_feedback(Err(err));
            return true;
        }

        match pending.stage {
            ClipboardScreenshotStage::WaitingMenuDismiss => {
                pending.stage = ClipboardScreenshotStage::ReadyToArm;
                self.pending_clipboard_screenshot = Some(pending);
                self.dirty |= DirtyFlags::PAINT;
                self.force_rebuild = true;
                true
            }
            ClipboardScreenshotStage::ReadyToArm => {
                if self.render_captures.is_armed_with_devtools() {
                    self.pending_clipboard_screenshot = Some(pending);
                    self.dirty |= DirtyFlags::PAINT;
                    return false;
                }
                let (tx, rx) = std::sync::mpsc::channel();
                let req = RenderCaptureRequest {
                    mode: unbound_gpu::CaptureMode::Inspect,
                    include_devtools: false,
                    timeout_ms: DEFAULT_CLIPBOARD_SCREENSHOT_TIMEOUT_MS,
                };
                match self
                    .render_captures
                    .request_capture(req, renderability, false, now, Some(tx))
                {
                    Ok(outcome) => {
                        pending.armed_epoch = self.render_captures.epoch();
                        pending.stage = ClipboardScreenshotStage::WaitingReadback { rx };
                        self.pending_clipboard_screenshot = Some(pending);
                        if outcome.needs_redraw {
                            self.dirty |= DirtyFlags::PAINT;
                            self.force_rebuild = true;
                        }
                        true
                    }
                    Err(err) => {
                        self.record_clipboard_screenshot_feedback(Err(map_capture_error(err)));
                        true
                    }
                }
            }
            ClipboardScreenshotStage::WaitingReadback { .. } => {
                self.pending_clipboard_screenshot = Some(pending);
                false
            }
        }
    }

    pub fn poll_pending_clipboard_screenshot(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
    ) -> bool {
        if self.pending_clipboard_screenshot.is_none() {
            return false;
        }
        let scale = self.ctx.effective_scale().max(0.0);
        let phys_w = float_to_u32_saturating((self.ctx.viewport.x * scale).round());
        let phys_h = float_to_u32_saturating((self.ctx.viewport.y * scale).round());
        let renderability = WindowRenderability::renderable(phys_w, phys_h);

        let advanced = self.advance_clipboard_screenshot_state(renderability, Instant::now());
        let Some(pending) = self.pending_clipboard_screenshot.take() else {
            return advanced;
        };

        let ClipboardScreenshotStage::WaitingReadback { rx } = pending.stage else {
            self.pending_clipboard_screenshot = Some(pending);
            return advanced;
        };

        match rx.try_recv() {
            Ok(Ok(capture_id)) => {
                let res = self.finalize_clipboard_screenshot(
                    renderer,
                    capture_id,
                    pending.logical_roi,
                    pending.raster_scale,
                    pending.armed_epoch,
                );
                self.record_clipboard_screenshot_feedback(res);
                true
            }
            Ok(Err(err)) => {
                self.record_clipboard_screenshot_feedback(Err(map_capture_error(err)));
                true
            }
            Err(TryRecvError::Empty) => {
                self.pending_clipboard_screenshot = Some(PendingClipboardScreenshot {
                    logical_roi: pending.logical_roi,
                    raster_scale: pending.raster_scale,
                    armed_epoch: pending.armed_epoch,
                    stage: ClipboardScreenshotStage::WaitingReadback { rx },
                });
                advanced
            }
            Err(TryRecvError::Disconnected) => {
                let current_epoch = self.render_captures.epoch();
                let err = if current_epoch != pending.armed_epoch {
                    epoch_change_error(pending.armed_epoch, current_epoch)
                } else {
                    ClipboardScreenshotError::CaptureFailed(
                        "capture channel disconnected".to_owned(),
                    )
                };
                self.record_clipboard_screenshot_feedback(Err(err));
                true
            }
        }
    }

    fn finalize_clipboard_screenshot(
        &mut self,
        renderer: &mut unbound_gpu::Renderer,
        capture_id: u64,
        logical_roi: Rect,
        raster_scale: f32,
        armed_epoch: DualLayerEpoch,
    ) -> Result<(u32, u32), ClipboardScreenshotError> {
        let Some(stored) = self.render_captures.peek(capture_id) else {
            return Err(ClipboardScreenshotError::CaptureFailed(format!(
                "capture {capture_id} is no longer available"
            )));
        };
        if stored.result.capture.epoch != armed_epoch {
            return Err(ClipboardScreenshotError::EpochMismatch);
        }
        let Some(tex) = stored.result.rt_textures.first() else {
            return Err(ClipboardScreenshotError::MissingFinalColor);
        };
        validate_supported_color_format(tex.meta.format, tex.meta.is_depth)?;
        let roi = compute_physical_screenshot_roi(
            logical_roi,
            raster_scale,
            (tex.meta.width, tex.meta.height),
        )?;
        let (src_w, src_h, full_rgba) =
            crate::devtools_host::readback_captured_texture_to_rgba8(&renderer.gpu, tex)
                .map_err(ClipboardScreenshotError::CaptureFailed)?;
        let cropped = crop_rgba8_roi(&full_rgba, src_w, src_h, roi)?;
        let width = roi[2];
        let height = roi[3];
        let payload_bytes = cropped.len();
        self.try_clipboard_set_image_rgba(width, height, &cropped)
            .map_err(|err| map_clipboard_error(err, payload_bytes))?;
        Ok((width, height))
    }

    fn dismiss_menus_for_screenshot(&mut self) {
        self.builtin_text_context_menu = None;
        self.active_context_menus.clear();
        self.inspector.devtools_mut().close_context_menu();
    }

    pub(crate) fn record_clipboard_screenshot_feedback(
        &mut self,
        result: Result<(u32, u32), ClipboardScreenshotError>,
    ) {
        let strings = DevToolsStrings::for_locale(self.inspector.devtools().locale);
        let msg = match &result {
            Ok((w, h)) => format!("{}: {w}x{h}", strings.copy_screenshot),
            Err(err) => format!("{}: {err}", strings.copy_screenshot),
        };
        self.inspector.devtools_mut().frame.toast = Some((msg, 240));
        let _ = self.mark_devtools_paint();
        self.last_clipboard_screenshot_feedback = Some(result);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppContext, AppEvent, Application, EventOutcome};
    use unbound_math::Vec2;
    use unbound_platform::{ClipboardError, MemoryClipboard};

    struct DummyApp;

    impl Application for DummyApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, _view: &mut crate::ViewBuilder<'_>) {}
    }

    fn make_runtime() -> AppRuntime<DummyApp> {
        let mut rt = AppRuntime::new(DummyApp, Vec2::new(640.0, 480.0));
        rt.set_clipboard(Box::new(MemoryClipboard::new()));
        rt
    }

    #[test]
    fn context_and_runtime_image_clipboard_round_trip() {
        let rt = make_runtime();
        let rgba: Vec<u8> = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128,
        ];

        assert_eq!(rt.try_clipboard_get_image_rgba(), Ok(None));
        assert_eq!(rt.try_clipboard_set_image_rgba(2, 2, &rgba), Ok(()));
        assert_eq!(
            rt.context().try_clipboard_get_image_rgba(),
            Ok(Some((2, 2, rgba.clone())))
        );
        assert_eq!(rt.try_clipboard_get_image_rgba(), Ok(Some((2, 2, rgba))));

        assert!(rt.try_clipboard_set_image_rgba(2, 2, &[1, 2, 3]).is_err());
        assert!(
            rt.context()
                .try_clipboard_set_image_rgba(0, 1, &[])
                .is_err()
        );
    }

    #[test]
    fn context_and_runtime_image_clipboard_propagates_unavailable_error() {
        struct UnavailableClipboard;

        impl unbound_platform::ClipboardProvider for UnavailableClipboard {
            fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
            fn write_text(&mut self, _text: &str) -> Result<(), ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
            fn clear(&mut self) -> Result<(), ClipboardError> {
                Err(ClipboardError::Unavailable)
            }
        }

        let mut rt = make_runtime();
        rt.set_clipboard(Box::new(UnavailableClipboard));
        assert!(rt.try_clipboard_get_image_rgba().is_err());
        assert!(
            rt.try_clipboard_set_image_rgba(1, 1, &[0, 0, 0, 255])
                .is_err()
        );
    }

    #[test]
    fn resolve_logical_roi_fast_fails_when_clipped_out_or_empty() {
        let mut rt = make_runtime();
        let rect = Rect::new(10.0, 20.0, 100.0, 50.0);
        let disjoint_clip = Rect::new(200.0, 200.0, 50.0, 50.0);

        assert_eq!(
            rt.request_region_screenshot_with_clip_state(rect, None, true),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());

        assert_eq!(
            rt.request_region_screenshot(rect, Some(disjoint_clip)),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());

        let zero_rect = Rect::new(10.0, 20.0, 0.0, 50.0);
        assert_eq!(
            rt.request_region_screenshot(zero_rect, None),
            Err(ClipboardScreenshotError::EmptyOrClippedOut)
        );
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::EmptyOrClippedOut))
        );
    }

    #[test]
    fn compute_physical_roi_intercepts_out_of_bounds_before_clamping() {
        let out_rect = Rect::new(200.0, 10.0, 40.0, 30.0);
        let err = compute_physical_screenshot_roi(out_rect, 2.0, (320, 240));
        assert_eq!(
            err,
            Err(ClipboardScreenshotError::OutOfBounds {
                roi: [400, 20, 80, 60],
                extent: (320, 240),
            })
        );

        let partial = Rect::new(10.25, 20.5, 50.0, 40.0);
        let ok = compute_physical_screenshot_roi(partial, 2.0, (320, 240));
        assert_eq!(ok, Ok([20, 41, 101, 80]));

        let huge = Rect::new(0.0, 0.0, 4200.0, 100.0);
        let err_dim = compute_physical_screenshot_roi(huge, 2.0, (10000, 10000));
        assert_eq!(
            err_dim,
            Err(ClipboardScreenshotError::DimensionExceeded {
                width: 8400,
                height: 200,
                max_dimension: MAX_CLIPBOARD_IMAGE_DIMENSION,
            })
        );
    }

    #[test]
    fn format_validation_and_bgra_crop() {
        assert_eq!(
            validate_supported_color_format(Format::B8G8R8A8_SRGB, false),
            Ok(true)
        );
        assert_eq!(
            validate_supported_color_format(Format::B8G8R8A8_UNORM, false),
            Ok(true)
        );
        assert_eq!(
            validate_supported_color_format(Format::R8G8B8A8_SRGB, false),
            Ok(false)
        );
        assert_eq!(
            validate_supported_color_format(Format::R8G8B8A8_UNORM, false),
            Ok(false)
        );
        assert!(matches!(
            validate_supported_color_format(Format::R16G16B16A16_SFLOAT, false),
            Err(ClipboardScreenshotError::UnsupportedFormat(_))
        ));
        assert!(matches!(
            validate_supported_color_format(Format::R8G8B8A8_UNORM, true),
            Err(ClipboardScreenshotError::UnsupportedFormat(_))
        ));

        let mut src = vec![
            0, 0, 0, 255, 1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 20, 30, 200, 40, 50, 60,
            255,
        ];
        assert_eq!(swap_bgra_to_rgba(&mut src), Ok(()));
        let cropped = crop_rgba8_roi(&src, 3, 2, [1, 1, 2, 1]);
        assert_eq!(cropped, Ok(vec![30, 20, 10, 200, 60, 50, 40, 255]));
    }

    #[test]
    fn two_frame_state_machine_and_devtools_deferral() {
        let mut rt = make_runtime();
        let rect = Rect::new(10.0, 10.0, 80.0, 40.0);
        let renderability = WindowRenderability::renderable(640, 480);
        let now = Instant::now();

        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        assert!(rt.has_pending_clipboard_screenshot());
        assert!(!rt.render_captures().is_armed());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::WaitingMenuDismiss)
        ));

        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.render_captures().is_armed());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::ReadyToArm)
        ));

        let dt_req = RenderCaptureRequest {
            mode: unbound_gpu::CaptureMode::Inspect,
            include_devtools: true,
            timeout_ms: 3000,
        };
        assert!(
            rt.render_captures_mut()
                .request_capture(dt_req, renderability, true, now, None)
                .is_ok()
        );
        assert!(rt.render_captures().is_armed_with_devtools());
        assert!(!rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::ReadyToArm)
        ));

        let _ = rt.render_captures_mut().on_surface_resized();
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::CaptureAbortedResize))
        );

        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(rt.render_captures().is_armed());
        assert!(!rt.render_captures().is_armed_with_devtools());
        assert!(matches!(
            rt.pending_clipboard_screenshot().map(|p| &p.stage),
            Some(ClipboardScreenshotStage::WaitingReadback { .. })
        ));
    }

    #[test]
    fn device_lost_aborts_pending_screenshot() {
        let mut rt = make_runtime();
        let rect = Rect::new(5.0, 5.0, 40.0, 40.0);
        let renderability = WindowRenderability::renderable(640, 480);
        let now = Instant::now();

        assert_eq!(rt.request_region_screenshot(rect, None), Ok(()));
        let _ = rt.render_captures_mut().on_device_lost(None);
        assert!(rt.advance_clipboard_screenshot_state(renderability, now));
        assert!(!rt.has_pending_clipboard_screenshot());
        assert_eq!(
            rt.last_clipboard_screenshot_feedback(),
            Some(&Err(ClipboardScreenshotError::CaptureAbortedDeviceLost))
        );
    }

    #[test]
    fn payload_too_large_error_is_mapped_explicitly() {
        let payload_bytes = MAX_CLIPBOARD_BYTES + 1;
        let mapped = map_clipboard_error(
            ClipboardError::TooLarge {
                bytes: payload_bytes,
                limit: MAX_CLIPBOARD_BYTES,
            }
            .to_string(),
            payload_bytes,
        );
        assert_eq!(
            mapped,
            ClipboardScreenshotError::PayloadTooLarge {
                bytes: payload_bytes,
                limit: MAX_CLIPBOARD_BYTES,
            }
        );
    }

    #[test]
    fn context_menu_screenshot_policy_matrix_matches_devtools_policy() {
        use unbound_devtools::DevToolsPolicy;

        assert_eq!(
            ContextMenuScreenshotPolicy::default(),
            ContextMenuScreenshotPolicy::FollowDevTools
        );
        assert!(
            ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::Enabled)
        );
        assert!(
            !ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::HotkeyOnly)
        );
        assert!(
            !ContextMenuScreenshotPolicy::FollowDevTools
                .injects_context_menu_item(DevToolsPolicy::Disabled)
        );

        for policy in [
            DevToolsPolicy::Enabled,
            DevToolsPolicy::HotkeyOnly,
            DevToolsPolicy::Disabled,
        ] {
            assert!(ContextMenuScreenshotPolicy::Always.injects_context_menu_item(policy));
            assert!(!ContextMenuScreenshotPolicy::Disabled.injects_context_menu_item(policy));
        }
    }

    #[test]
    fn resolve_screenshot_target_stops_at_first_semantic_card_boundary() {
        let mut world = UiWorld::new();
        let root = world.root();
        let loc = core::panic::Location::caller();
        let viewport = Vec2::new(1280.0, 720.0);

        let page_scroll = world.insert(
            root,
            unbound_abi::RawNodeDesc::container()
                .size(1280.0, 720.0)
                .flags(NodeFlags::SCROLL_Y | NodeFlags::CLIP),
            loc,
        );
        world.node_mut(page_scroll).world_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let card = world.insert(
            page_scroll,
            unbound_abi::RawNodeDesc::container().size(320.0, 120.0),
            loc,
        );
        world.node_mut(card).world_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        world.set_debug_meta(card, unbound_world::NodeDebugMeta::new("SettingsCard"));

        let label = world.insert(
            card,
            unbound_abi::RawNodeDesc::text().size(180.0, 20.0),
            loc,
        );
        world.node_mut(label).world_rect = Rect::new(56.0, 60.0, 180.0, 20.0);

        assert_eq!(
            resolve_screenshot_target_node(&world, label, viewport),
            card
        );
        assert_eq!(resolve_screenshot_target_node(&world, card, viewport), card);
    }

    #[test]
    fn resolve_screenshot_target_never_escalates_to_root_or_full_page_scroll() {
        let mut world = UiWorld::new();
        let root = world.root();
        let loc = core::panic::Location::caller();
        let viewport = Vec2::new(1280.0, 720.0);

        let page_scroll = world.insert(
            root,
            unbound_abi::RawNodeDesc::container()
                .size(1280.0, 720.0)
                .flags(NodeFlags::SCROLL_Y | NodeFlags::CLIP),
            loc,
        );
        world.node_mut(page_scroll).world_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);

        let plain_wrapper = world.insert(
            page_scroll,
            unbound_abi::RawNodeDesc::container().size(400.0, 60.0),
            loc,
        );
        world.node_mut(plain_wrapper).world_rect = Rect::new(20.0, 20.0, 400.0, 60.0);

        let leaf_text = world.insert(
            plain_wrapper,
            unbound_abi::RawNodeDesc::text().size(120.0, 20.0),
            loc,
        );
        world.node_mut(leaf_text).world_rect = Rect::new(32.0, 32.0, 120.0, 20.0);

        let resolved = resolve_screenshot_target_node(&world, leaf_text, viewport);
        assert_ne!(resolved, root);
        assert_ne!(resolved, page_scroll);
        assert_eq!(resolved, leaf_text);
    }

    #[test]
    fn semantics_screenshot_fallback_resolves_boundary_and_blocks_root_or_full_page() {
        let mut sem = unbound_a11y::Semantics::new(1);
        let viewport = Vec2::new(1280.0, 720.0);
        let page_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let card_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        let label_rect = Rect::new(56.0, 60.0, 180.0, 20.0);

        sem.upsert(
            1,
            unbound_a11y::A11yNode::new(accesskit::Role::Window, "Root", page_rect),
        );
        sem.upsert(
            10,
            unbound_a11y::A11yNode::new(accesskit::Role::Group, "SettingsCard", card_rect),
        );
        sem.upsert(
            11,
            unbound_a11y::A11yNode::static_text("Projected label", label_rect),
        );
        sem.set_children(1, &[10]);
        sem.set_children(10, &[11]);

        assert_eq!(
            resolve_semantics_screenshot_target(&sem, 11, viewport),
            Some((10, card_rect))
        );
        assert_eq!(
            resolve_semantics_screenshot_target_at(&sem, Vec2::new(64.0, 70.0), viewport),
            Some((10, card_rect))
        );
        assert_eq!(resolve_semantics_screenshot_target(&sem, 1, viewport), None);
    }

    #[test]
    fn non_world_context_menu_screenshot_blocks_full_page_and_preserves_snapshot_clip() {
        let mut sem = unbound_a11y::Semantics::new(1);
        let viewport = Vec2::new(1280.0, 720.0);
        let page_rect = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let scroll_rect = Rect::new(0.0, 0.0, 1260.0, 700.0);
        let card_rect = Rect::new(40.0, 40.0, 320.0, 120.0);
        let label_rect = Rect::new(56.0, 60.0, 180.0, 20.0);
        let partial_clip = Rect::new(40.0, 40.0, 200.0, 80.0);
        let offscreen_clip = Rect::new(900.0, 500.0, 100.0, 60.0);

        sem.upsert(
            1,
            unbound_a11y::A11yNode::new(accesskit::Role::Window, "Root", page_rect),
        );
        sem.upsert(
            2,
            unbound_a11y::A11yNode::new(accesskit::Role::ScrollView, "PageScroll", scroll_rect),
        );
        sem.upsert(
            10,
            unbound_a11y::A11yNode::new(accesskit::Role::Group, "SettingsCard", card_rect),
        );
        sem.upsert(
            11,
            unbound_a11y::A11yNode::static_text("Projected label", label_rect),
        );
        sem.set_children(1, &[2]);
        sem.set_children(2, &[10]);
        sem.set_children(10, &[11]);

        let make_node =
            |key: u64, rect: Rect, clip_rect: Option<Rect>| unbound_devtools::DevToolsNodeItem {
                key,
                parent_key: None,
                depth: 0,
                has_children: false,
                tag: "Box".to_string(),
                label: String::new(),
                semantic_id: None,
                display_name: None,
                tree_path: String::new(),
                world_rect: rect,
                clip_rect,
                primitive_count: 0,
                has_violation: false,
                is_hidden: false,
                is_portal: false,
                exploded_layer: 0,
                z_band: unbound_devtools::ExplodedZBand::Flow,
            };

        let snapshot = DevToolsSnapshot {
            viewport,
            nodes: vec![
                make_node(1, page_rect, None),
                make_node(2, scroll_rect, None),
                make_node(10, card_rect, Some(partial_clip)),
            ],
            ..DevToolsSnapshot::default()
        };

        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 1, viewport),
            None
        );
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 2, viewport),
            None
        );

        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, Some(&snapshot), 11, viewport),
            Some((card_rect, Some(partial_clip), false))
        );

        let clipped_snapshot = DevToolsSnapshot {
            viewport,
            nodes: vec![make_node(10, card_rect, Some(offscreen_clip))],
            ..DevToolsSnapshot::default()
        };
        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(
                &sem,
                Some(&clipped_snapshot),
                11,
                viewport
            ),
            Some((card_rect, Some(offscreen_clip), true))
        );

        assert_eq!(
            resolve_non_world_context_menu_screenshot_geometry(&sem, None, 11, viewport),
            Some((card_rect, None, false))
        );
    }
}
