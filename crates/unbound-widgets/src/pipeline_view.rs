
use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_input::{CursorKind, HitRegion};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;

use crate::primitive::{glyphs as emit_glyphs, outlined, surface};
use crate::{ControlState, PointerPhase, WidgetOutput};

const LAYER: unbound_input::HitLayer = unbound_input::HitLayer::Flow;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PipelineStageStatus {
    #[default]
    Pending,
    Running,
    Succeeded,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PipelineSubStep {
    pub name: String,
    pub duration_ms: f32,
    pub status: PipelineStageStatus,
}

impl PipelineSubStep {
    #[must_use]
    pub fn new(name: impl Into<String>, duration_ms: f32, status: PipelineStageStatus) -> Self {
        Self {
            name: name.into(),
            duration_ms: duration_ms.max(0.0),
            status,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PipelineStageItem {
    pub name: String,
    pub duration_ms: f32,
    pub active: bool,
    pub has_error: bool,
    pub status: PipelineStageStatus,
    pub progress: Option<f32>,
    pub substeps: Vec<PipelineSubStep>,
    pub logs: Vec<String>,
}

impl PipelineStageItem {
    #[must_use]
    pub fn new(name: impl Into<String>, duration_ms: f32, active: bool) -> Self {
        Self {
            name: name.into(),
            duration_ms,
            active,
            has_error: false,
            status: if active {
                PipelineStageStatus::Running
            } else {
                PipelineStageStatus::Pending
            },
            progress: None,
            substeps: Vec::new(),
            logs: Vec::new(),
        }
    }

    #[must_use]
    pub const fn with_status(mut self, status: PipelineStageStatus) -> Self {
        self.status = status;
        self.active = matches!(status, PipelineStageStatus::Running);
        self.has_error = matches!(status, PipelineStageStatus::Failed);
        self
    }

    #[must_use]
    pub fn with_progress(mut self, progress: f32) -> Self {
        self.progress = Some(progress.clamp(0.0, 1.0));
        self
    }

    #[must_use]
    pub fn with_substeps(mut self, substeps: Vec<PipelineSubStep>) -> Self {
        self.substeps = substeps;
        self
    }

    #[must_use]
    pub fn with_logs(mut self, logs: Vec<String>) -> Self {
        self.logs = logs;
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PipelineViewState {
    pub stages: Vec<PipelineStageItem>,
    pub selected_stage: Option<usize>,
    pub expanded_stages: Vec<usize>,
    pub logs_expanded: bool,
}

impl PipelineViewState {
    #[must_use]
    pub fn new(stages: Vec<PipelineStageItem>) -> Self {
        Self {
            stages,
            selected_stage: None,
            expanded_stages: Vec::new(),
            logs_expanded: false,
        }
    }

    pub fn select_stage(&mut self, index: usize) -> bool {
        if index >= self.stages.len() {
            return false;
        }
        self.selected_stage = Some(index);
        true
    }

    pub fn clear_selection(&mut self) {
        self.selected_stage = None;
    }

    pub fn toggle_stage_expanded(&mut self, index: usize) -> bool {
        if index >= self.stages.len() {
            return false;
        }
        if let Some(pos) = self.expanded_stages.iter().position(|&i| i == index) {
            self.expanded_stages.remove(pos);
            false
        } else {
            self.expanded_stages.push(index);
            true
        }
    }

    #[must_use]
    pub fn is_stage_expanded(&self, index: usize) -> bool {
        self.expanded_stages.contains(&index)
    }

    pub fn toggle_logs(&mut self) -> bool {
        self.logs_expanded = !self.logs_expanded;
        self.logs_expanded
    }

    pub fn set_stage_progress(
        &mut self,
        index: usize,
        progress: f32,
        status: PipelineStageStatus,
    ) -> bool {
        let Some(stage) = self.stages.get_mut(index) else {
            return false;
        };
        stage.progress = Some(progress.clamp(0.0, 1.0));
        stage.status = status;
        stage.active = matches!(status, PipelineStageStatus::Running);
        stage.has_error = matches!(status, PipelineStageStatus::Failed);
        true
    }

    #[must_use]
    pub fn active_logs(&self) -> &[String] {
        self.selected_stage
            .and_then(|idx| self.stages.get(idx))
            .map_or(&[], |s| s.logs.as_slice())
    }

    pub fn handle_click(&mut self, point: Vec2, desc: &PipelineViewDesc) -> Option<usize> {
        for idx in 0..desc.stages.len().min(self.stages.len()) {
            if let Some(card_r) = desc.stage_rect(idx) {
                if card_r.contains_point(point) {
                    self.selected_stage = Some(idx);
                    return Some(idx);
                }
            }
        }
        None
    }

    #[must_use]
    pub fn to_desc(&self, rect: Rect) -> PipelineViewDesc {
        PipelineViewDesc {
            rect,
            stages: self.stages.clone(),
            selected_stage: self.selected_stage,
            expanded_stages: self.expanded_stages.clone(),
            logs_expanded: self.logs_expanded,
            z: 14,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PipelineViewDesc {
    pub rect: Rect,
    pub stages: Vec<PipelineStageItem>,
    pub selected_stage: Option<usize>,
    pub expanded_stages: Vec<usize>,
    pub logs_expanded: bool,
    pub z: u16,
}

impl PipelineViewDesc {
    #[must_use]
    pub fn new(rect: Rect, stages: Vec<PipelineStageItem>) -> Self {
        Self {
            rect,
            stages,
            selected_stage: None,
            expanded_stages: Vec::new(),
            logs_expanded: false,
            z: 14,
        }
    }

    #[must_use]
    pub const fn with_selected_stage(mut self, selected: Option<usize>) -> Self {
        self.selected_stage = selected;
        self
    }

    #[must_use]
    pub fn stage_rect(&self, idx: usize) -> Option<Rect> {
        if idx >= self.stages.len() {
            return None;
        }
        let r = self.rect;
        let count = self.stages.len().max(1) as f32;
        let gap = 8.0;
        let stage_w = ((r.size.x - 24.0 - (count - 1.0) * gap) / count).max(32.0);
        let sx = r.origin.x + 12.0 + idx as f32 * (stage_w + gap);
        Some(Rect::new(
            sx,
            r.origin.y + 12.0,
            stage_w,
            (r.size.y - 24.0).max(28.0),
        ))
    }
}

#[must_use]
pub fn emit_pipeline_view(
    node: u64,
    desc: &PipelineViewDesc,
    control: ControlState,
    glyphs: &[GlyphQuad],
) -> WidgetOutput {
    let mut primitives = Vec::with_capacity(2 + desc.stages.len() * 2 + glyphs.len());
    let mut payloads = Vec::with_capacity(glyphs.len());
    let r = desc.rect;
    let z = desc.z;

    let outer_border = if !control.disabled && control.phase == PointerPhase::Hovered {
        Token::OUTLINE_STRONG
    } else {
        Token::CARD_BORDER
    };
    primitives.push(outlined(r, 8.0, Token::SURFACE, outer_border, 1.0, 0.0, z));

    for (idx, stage) in desc.stages.iter().enumerate() {
        let card_r = desc.stage_rect(idx).unwrap_or(r);
        let is_selected = desc.selected_stage == Some(idx);
        let (fill, border) = if stage.has_error || stage.status == PipelineStageStatus::Failed {
            (Token::ERROR_SOFT, Token::ERROR)
        } else if is_selected {
            (Token::SELECTION, Token::PRIMARY)
        } else if stage.active || stage.status == PipelineStageStatus::Running {
            (Token::PRIMARY_SOFT, Token::PRIMARY)
        } else if stage.status == PipelineStageStatus::Succeeded {
            (Token::SUCCESS_SOFT, Token::SUCCESS)
        } else {
            (Token::SURFACE_RAISED, Token::OUTLINE)
        };
        primitives.push(outlined(card_r, 4.0, fill, border, 1.0, 0.0, z + 1));

        let ratio = stage
            .progress
            .map_or_else(|| (stage.duration_ms / 4.0).clamp(0.08, 1.0), |p| p.clamp(0.04, 1.0));
        let bar_r = Rect::new(
            card_r.origin.x + 6.0,
            card_r.max().y - 10.0,
            (card_r.size.x - 12.0) * ratio,
            4.0,
        );
        let bar_tok = if stage.has_error || stage.status == PipelineStageStatus::Failed {
            Token::ERROR
        } else if stage.status == PipelineStageStatus::Succeeded {
            Token::SUCCESS
        } else {
            Token::PRIMARY
        };
        primitives.push(surface(bar_r, 2.0, bar_tok, z + 2));
    }

    emit_glyphs(
        glyphs,
        Token::TEXT_PRIMARY,
        z + 3,
        &mut primitives,
        &mut payloads,
    );
    let focus_visual = (control.focus_visible && !control.disabled)
        .then(|| crate::FocusVisualSpec::standard(r, 8.0));

    WidgetOutput {
        primitives,
        payloads,
        hit: (!control.disabled)
            .then(|| HitRegion::new(node, LAYER, u32::from(z), r).with_cursor(CursorKind::Pointer)),
        a11y: Some(
            A11yNode::new(Role::List, "Pipeline View", r).clickable()
                .expanded(desc.logs_expanded || !desc.expanded_stages.is_empty())
                .disabled(control.disabled),
        ),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_headless::{FrameBuilder, Harness, NodeKind};

    #[test]
    fn pipeline_view_state_selection_expand_logs_and_progress() {
        let stages = vec![
            PipelineStageItem::new("Geometry", 1.8, false)
                .with_status(PipelineStageStatus::Succeeded)
                .with_substeps(vec![PipelineSubStep::new(
                    "Meshlet Cull",
                    0.6,
                    PipelineStageStatus::Succeeded,
                )])
                .with_logs(vec!["culled 4096 meshlets".to_owned()]),
            PipelineStageItem::new("Lighting", 2.4, true)
                .with_progress(0.5)
                .with_logs(vec!["tile light binning".to_owned()]),
        ];
        let mut st = PipelineViewState::new(stages);
        let rect = Rect::new(20.0, 20.0, 480.0, 120.0);
        let desc = st.to_desc(rect);

        let second_center = desc.stage_rect(1).unwrap().center();
        assert_eq!(st.handle_click(second_center, &desc), Some(1));
        assert_eq!(st.selected_stage, Some(1));
        assert_eq!(st.active_logs(), &["tile light binning"]);

        assert!(st.toggle_stage_expanded(0));
        assert!(st.is_stage_expanded(0));
        assert!(!st.toggle_stage_expanded(0));
        assert!(st.toggle_logs());
        assert!(st.logs_expanded);

        assert!(st.set_stage_progress(1, 1.0, PipelineStageStatus::Failed));
        assert!(st.stages[1].has_error);
        assert!(!st.stages[1].active);
    }

    #[test]
    fn pipeline_view_empty_stages_and_headless_geometry() {
        let rect = Rect::new(20.0, 20.0, 400.0, 96.0);
        let mut st = PipelineViewState::new(Vec::new());
        assert!(!st.select_stage(0));
        assert!(st.active_logs().is_empty());

        let desc = st.to_desc(rect);
        let out = emit_pipeline_view(1, &desc, ControlState::default(), &[]);
        assert_eq!(out.primitives.len(), 1);

        let viewport = Rect::new(0.0, 0.0, 1280.0, 720.0);
        let mut frame = FrameBuilder::new(viewport);
        frame.open(NodeKind::Container, viewport, "Root");
        frame.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect,
            "PipelineView",
        );
        frame.close();
        frame.close();
        assert!(Harness::assert_clean(&frame.build()).is_clean());
    }
}
