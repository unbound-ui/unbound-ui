//! 五项布局检查器。
//!
//! 每条规则都是 [`Frame`] 的纯函数，因此仅凭二进制快照即可复现任何失败。
//! 诊断信息携带节点 ID、*构建节点的源码行*（`#[track_caller]`）、
//! 父节点链、实际矩形与语义路径——即文档中的“结构化 JSON 错误栈”——
//! 使 Agent 能直接定位到问题组件。
//!

#![forbid(unsafe_op_in_unsafe_fn)]

use core::fmt::Write as _;

use unbound_math::Rect;

use crate::frame::{Frame, NodeKind, SourceLoc};

/// 违反了哪项不变量。
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rule {
    /// `AssertNoNaNOrInf`
    NoNaNOrInf,
    /// `AssertTextNotClipped`
    TextNotClipped,
    /// `AssertInteractiveTargetSize`
    InteractiveTargetSize,
    /// `AssertNoUnintendedSiblingOverlap`
    NoSiblingOverlap,
    /// `AssertViewportContainment`
    ViewportContainment,
    /// `AssertTextNotOverflowParent`
    TextOverflow,
    /// `AssertTextContrast`
    TextContrast,
}

impl Rule {
    pub const ALL: [Self; 7] = [
        Self::NoNaNOrInf,
        Self::TextNotClipped,
        Self::InteractiveTargetSize,
        Self::NoSiblingOverlap,
        Self::ViewportContainment,
        Self::TextOverflow,
        Self::TextContrast,
    ];

    /// 文档中该断言的名称。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NoNaNOrInf => "AssertNoNaNOrInf",
            Self::TextNotClipped => "AssertTextNotClipped",
            Self::InteractiveTargetSize => "AssertInteractiveTargetSize",
            Self::NoSiblingOverlap => "AssertNoUnintendedSiblingOverlap",
            Self::ViewportContainment => "AssertViewportContainment",
            Self::TextOverflow => "AssertTextNotOverflowParent",
            Self::TextContrast => "AssertTextContrast",
        }
    }
}

/// 单条失败的断言。
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub rule: Rule,
    pub node: u64,
    pub loc: SourceLoc,
    pub path: String,
    pub rect: Rect,
    /// 从根节点到当前节点的链条，便于查看父级约束。
    pub chain: Vec<u64>,
    pub message: String,
}

impl Diagnostic {
    /// 结构化单行 JSON。手写序列化使测试框架无需额外序列化依赖，
    /// 且输出稳定便于 diff 比对。
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::with_capacity(256);
        self.write_json(&mut out);
        out
    }

    /// 直接写入现有字符串缓冲区，避免 [`crate::Report::to_json`] 热路径逐条分配临时 `String`。
    pub(crate) fn write_json(&self, out: &mut String) {
        out.push('{');
        let _ = write!(out, "\"rule\":\"{}\"", self.rule.name());
        let _ = write!(out, ",\"node\":{}", self.node);
        out.push_str(",\"source\":\"");
        write_escaped(out, self.loc.file);
        let _ = write!(out, ":{}:{}\"", self.loc.line, self.loc.column);
        out.push_str(",\"path\":\"");
        write_escaped(out, &self.path);
        out.push_str("\",\"rect\":[");
        write_json_f32(out, self.rect.origin.x);
        out.push(',');
        write_json_f32(out, self.rect.origin.y);
        out.push(',');
        write_json_f32(out, self.rect.size.x);
        out.push(',');
        write_json_f32(out, self.rect.size.y);
        out.push_str("],\"chain\":[");
        for (i, id) in self.chain.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{id}");
        }
        out.push_str("],\"message\":\"");
        write_escaped(out, &self.message);
        out.push_str("\"}");
    }
}

#[inline]
fn write_json_f32(out: &mut String, value: f32) {
    if value.is_finite() {
        let _ = write!(out, "{value}");
    } else {
        out.push_str("null");
    }
}

fn write_escaped(out: &mut String, input: &str) {
    for c in input.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
}

#[cfg(test)]
fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    write_escaped(&mut out, input);
    out
}

/// 运行全部检查器。诊断结果按 `(rule, node)` 排序以确保输出确定性。
///
#[must_use]
pub fn check(frame: &Frame) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    check_finite(frame, &mut diagnostics);
    check_text(frame, &mut diagnostics);
    check_targets(frame, &mut diagnostics);
    check_siblings(frame, &mut diagnostics);
    check_portals(frame, &mut diagnostics);
    check_text_overflow(frame, &mut diagnostics);
    check_text_contrast(frame, &mut diagnostics);
    diagnostics.sort_by_key(|d| (d.rule, d.node));
    diagnostics
}

fn push(frame: &Frame, diagnostics: &mut Vec<Diagnostic>, rule: Rule, node: u64, message: String) {
    let Some(snapshot) = frame.get(node) else {
        return;
    };
    diagnostics.push(Diagnostic {
        rule,
        node,
        loc: snapshot.loc,
        path: snapshot.path.clone(),
        rect: snapshot.rect,
        chain: frame.chain(node),
        message,
    });
}

/// 1. 禁止 `NaN`、`inf` 与负尺寸。
fn check_finite(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        if !node.rect.is_finite() || !node.rect.origin.is_finite() {
            push(
                frame,
                diagnostics,
                Rule::NoNaNOrInf,
                node.id,
                format!("non-finite geometry {:?}", node.rect),
            );
        } else if node.rect.size.x < 0.0 || node.rect.size.y < 0.0 {
            push(
                frame,
                diagnostics,
                Rule::NoNaNOrInf,
                node.id,
                format!("negative extent {:?}", node.rect.size),
            );
        } else if let Some(clip) = node.clip
            && (!clip.is_finite() || clip.size.x < 0.0 || clip.size.y < 0.0)
        {
            push(
                frame,
                diagnostics,
                Rule::NoNaNOrInf,
                node.id,
                format!("invalid clip {clip:?}"),
            );
        } else {
            match &node.kind {
                NodeKind::Text { ink, .. }
                    if !ink.is_finite() || ink.size.x < 0.0 || ink.size.y < 0.0 =>
                {
                    push(
                        frame,
                        diagnostics,
                        Rule::NoNaNOrInf,
                        node.id,
                        format!("invalid text ink {ink:?}"),
                    );
                }
                NodeKind::Interactive { min_size, .. }
                    if !min_size.x.is_finite()
                        || !min_size.y.is_finite()
                        || min_size.x < 0.0
                        || min_size.y < 0.0 =>
                {
                    push(
                        frame,
                        diagnostics,
                        Rule::NoNaNOrInf,
                        node.id,
                        format!("invalid interactive min_size {min_size:?}"),
                    );
                }
                _ => {}
            }
        }
    }
}

/// 2. 除非启用省略号或位于滚动容器内，否则文本墨迹不得被有效裁剪区截断。
///
fn check_text(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        let NodeKind::Text { ink, ellipsis } = &node.kind else {
            continue;
        };
        if *ellipsis || node.scrollable {
            continue;
        }
        let Some(clip) = node.clip else { continue };
        if !clip.contains_rect(ink) {
            push(
                frame,
                diagnostics,
                Rule::TextNotClipped,
                node.id,
                format!("ink {ink:?} escapes clip {clip:?}"),
            );
        }
    }
}

/// 3. 交互目标必须保留至少 `24 × 24` 可见像素，且中心点不得被兄弟节点遮挡。
///
/// 位于滚动容器内的交互节点允许因滚动裁剪而滚出可视区或仅露出局部边缘，
/// 此时改按其自身布局矩形检查最小尺寸；若已完全滚出可视区则跳过遮挡判定。
///
fn check_targets(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        let NodeKind::Interactive { min_size, occluded } = &node.kind else {
            continue;
        };
        let visible = node.visible_rect();
        let in_scroll = node.in_scroll_container();
        let measured = if in_scroll { node.rect } else { visible };
        if measured.size.x + 0.01 < min_size.x || measured.size.y + 0.01 < min_size.y {
            let subject = if in_scroll {
                "target"
            } else {
                "visible target"
            };
            push(
                frame,
                diagnostics,
                Rule::InteractiveTargetSize,
                node.id,
                format!(
                    "{subject} {}×{} is under the {}×{} minimum",
                    measured.size.x, measured.size.y, min_size.x, min_size.y
                ),
            );
        }
        let scrolled_out = in_scroll && visible.is_empty();
        if *occluded && !scrolled_out {
            push(
                frame,
                diagnostics,
                Rule::InteractiveTargetSize,
                node.id,
                "centre is fully covered by a sibling".to_owned(),
            );
        }
    }
}

/// 4. 常规流中的兄弟节点不得重叠；覆盖层允许重叠。
///
/// 成对扫描采用 X 轴扫描线：子节点按左边缘排序，一旦后续兄弟节点的左边缘
/// 超过当前节点的右边缘，内层循环即提前终止。因此 5 000 格的网格仅需
/// 一次排序外加少量比较，而非 1 200 万次两两检测。
///
fn check_siblings(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    let mut flow: Vec<&crate::frame::NodeSnapshot> = Vec::new();
    for parent in &frame.nodes {
        if parent.children.len() < 2 {
            continue;
        }
        flow.clear();
        flow.extend(
            parent
                .children
                .iter()
                .filter_map(|id| frame.get(*id))
                .filter(|node| !node.overlays_siblings && node.rect.is_finite()),
        );
        flow.sort_by(|a, b| a.rect.min().x.total_cmp(&b.rect.min().x));
        for (i, a) in flow.iter().enumerate() {
            for b in &flow[i + 1..] {
                if b.rect.min().x >= a.rect.max().x {
                    break;
                }
                let overlap = a.rect.intersect(&b.rect);
                // 亚像素级接触属于舍入误差，并非布局缺陷。
                if overlap.size.x > 0.5 && overlap.size.y > 0.5 {
                    push(
                        frame,
                        diagnostics,
                        Rule::NoSiblingOverlap,
                        b.id,
                        format!(
                            "overlaps sibling {} by {}×{}",
                            a.id, overlap.size.x, overlap.size.y
                        ),
                    );
                }
            }
        }
    }
}

/// 5. Portal 必须完全保持在物理视口内。
fn check_portals(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        if !node.kind.is_portal() {
            continue;
        }
        if !frame.viewport.contains_rect(&node.rect) {
            push(
                frame,
                diagnostics,
                Rule::ViewportContainment,
                node.id,
                format!(
                    "portal {:?} escapes viewport {:?}",
                    node.rect, frame.viewport
                ),
            );
        }
    }
}

/// 6. 文本墨迹在水平方向上必须保持在父节点内容盒之内。
///
/// 标签宽于胶囊容器的 pill，或文字跑到自身控件下方的旋钮标签，即便未被
/// 滚动视口裁剪，也属于真实的视觉缺陷。垂直溢出交由滚动容器契约处理
/// （`AssertTextNotClipped`）；本规则仅检查排版后的文本行是否宽于其
/// 所属盒子。启用省略号的文本豁免。
///
fn check_text_overflow(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        let NodeKind::Text { ink, ellipsis } = &node.kind else {
            continue;
        };
        if *ellipsis {
            continue;
        }
        let Some(parent) = node.parent.and_then(|id| frame.get(id)) else {
            continue;
        };
        let bounds = parent.rect;
        if ink.min().x < bounds.min().x - 0.5 || ink.max().x > bounds.max().x + 0.5 {
            push(
                frame,
                diagnostics,
                Rule::TextOverflow,
                node.id,
                format!(
                    "ink {ink:?} is wider than parent {} content box {bounds:?}",
                    parent.id
                ),
            );
        }
    }
}

/// 7. 声明的文本颜色必须具备可读对比度。
///
/// 帧仅记录通过 `set_text_colors` 显式声明颜色的组件，因此规则无法臆测
/// 图元的填充色。这正是捕获亮色主题下误用暗色 HUD 配色问题的机制。
///
fn check_text_contrast(frame: &Frame, diagnostics: &mut Vec<Diagnostic>) {
    for node in &frame.nodes {
        let Some(colors) = node.text_colors else {
            continue;
        };
        let foreground = relative_luminance(colors.foreground);
        let background = relative_luminance(colors.background);
        let ratio = (foreground.max(background) + 0.05) / (foreground.min(background) + 0.05);
        if ratio < 4.5 {
            push(
                frame,
                diagnostics,
                Rule::TextContrast,
                node.id,
                format!(
                    "contrast {ratio:.2}:1 is below 4.5:1 ({:?} on {:?})",
                    colors.foreground, colors.background
                ),
            );
        }
    }
}

/// 不透明 sRGB 颜色的 WCAG 2.1 相对亮度。
fn relative_luminance(color: [u8; 3]) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::FrameBuilder;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::new(x, y, w, h)
    }

    fn viewport() -> Rect {
        rect(0.0, 0.0, 800.0, 600.0)
    }

    fn root() -> FrameBuilder {
        let mut b = FrameBuilder::new(viewport());
        b.open(NodeKind::Container, viewport(), "Root");
        b
    }

    #[test]
    fn a_clean_frame_produces_no_diagnostics() {
        let mut b = root();
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(10.0, 10.0, 80.0, 30.0),
            "Button",
        );
        b.close();
        b.open(
            NodeKind::Text {
                ink: rect(120.0, 10.0, 100.0, 20.0),
                ellipsis: false,
            },
            rect(120.0, 10.0, 100.0, 20.0),
            "Label",
        );
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn nan_is_caught_with_its_source_line() {
        let mut b = root();
        b.open(
            NodeKind::Container,
            rect(f32::NAN, 0.0, 10.0, 10.0),
            "Broken",
        );
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::NoNaNOrInf);
        assert!(diagnostics[0].loc.file.ends_with("rules.rs"));
        assert!(diagnostics[0].loc.line > 0);
    }

    #[test]
    fn negative_extent_is_caught() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, -5.0, 10.0), "Broken");
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics[0].rule, Rule::NoNaNOrInf);
        assert!(diagnostics[0].message.contains("negative"));
    }

    #[test]
    fn clipped_text_is_caught_unless_ellipsised() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Box");
        b.set_clip(rect(0.0, 0.0, 100.0, 20.0));
        b.open(
            NodeKind::Text {
                ink: rect(0.0, 0.0, 100.0, 60.0),
                ellipsis: false,
            },
            rect(0.0, 0.0, 100.0, 60.0),
            "Long",
        );
        b.close();
        b.close();
        b.close();
        let frame = b.build();
        let diagnostics = check(&frame);
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::TextNotClipped);
    }

    #[test]
    fn ellipsis_makes_the_clip_intentional() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Box");
        b.set_clip(rect(0.0, 0.0, 100.0, 20.0));
        b.open(
            NodeKind::Text {
                ink: rect(0.0, 0.0, 100.0, 60.0),
                ellipsis: true,
            },
            rect(0.0, 0.0, 100.0, 60.0),
            "Long",
        );
        b.close();
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn a_scroll_container_may_clip_its_text() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Scroll");
        b.set_scrollable(true);
        b.set_clip(rect(0.0, 0.0, 100.0, 20.0));
        b.open(
            NodeKind::Text {
                ink: rect(0.0, 0.0, 100.0, 500.0),
                ellipsis: false,
            },
            rect(0.0, 0.0, 100.0, 500.0),
            "Row",
        );
        b.close();
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn undersized_targets_are_caught() {
        let mut b = root();
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(0.0, 0.0, 20.0, 20.0),
            "Tiny",
        );
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::InteractiveTargetSize);
        assert!(diagnostics[0].message.contains("under"));
    }

    #[test]
    fn a_clipped_target_is_measured_after_the_clip() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Box");
        b.set_clip(rect(0.0, 0.0, 40.0, 40.0));
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(0.0, 0.0, 100.0, 100.0),
            "Giant",
        );
        b.close();
        b.close();
        b.close();
        let frame = b.build();
        // 100×100 被裁剪至 40×40 后仍大于 24×24。
        assert!(check(&frame).is_empty());
    }

    #[test]
    fn an_occluded_target_is_caught() {
        let mut b = root();
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: true,
            },
            rect(0.0, 0.0, 100.0, 30.0),
            "Covered",
        );
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics[0].rule, Rule::InteractiveTargetSize);
        assert!(diagnostics[0].message.contains("covered"));
    }

    #[test]
    fn scroll_clipped_targets_with_valid_layout_size_are_allowed() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 400.0, 200.0), "Scroll");
        b.set_scrollable(true);
        b.set_clip(rect(0.0, 0.0, 400.0, 200.0));
        // 完全滚出可视区（visible = 0×0），即使标记 occluded 也不应误报。
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: true,
            },
            rect(0.0, 300.0, 200.0, 40.0),
            "OffscreenRow",
        );
        b.close();
        // 底部局部露边（visible = 200×7），但自身布局尺寸 200×40 达标，不应误报。
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(0.0, 193.0, 200.0, 40.0),
            "EdgeRow",
        );
        b.close();
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
    }

    #[test]
    fn undersized_target_inside_scroll_container_is_still_caught() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 400.0, 200.0), "Scroll");
        b.set_scrollable(true);
        b.set_clip(rect(0.0, 0.0, 400.0, 200.0));
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(10.0, 10.0, 16.0, 16.0),
            "TinyScrollButton",
        );
        b.close();
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].rule, Rule::InteractiveTargetSize);
        assert!(diagnostics[0].message.contains("under"));
    }

    #[test]
    fn non_scroll_clip_below_min_size_is_caught() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 200.0, 100.0), "Box");
        b.set_clip(rect(0.0, 0.0, 200.0, 16.0));
        b.open(
            NodeKind::Interactive {
                min_size: NodeKind::DEFAULT_MIN_SIZE,
                occluded: false,
            },
            rect(0.0, 0.0, 200.0, 40.0),
            "ClippedButton",
        );
        b.close();
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].rule, Rule::InteractiveTargetSize);
        assert!(diagnostics[0].message.contains("under"));
    }

    #[test]
    fn overlapping_siblings_are_caught() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Row");
        b.open(NodeKind::Container, rect(0.0, 0.0, 60.0, 30.0), "A");
        b.close();
        b.open(NodeKind::Container, rect(40.0, 0.0, 60.0, 30.0), "B");
        b.close();
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::NoSiblingOverlap);
        assert!(diagnostics[0].message.contains("overlaps sibling"));
    }

    #[test]
    fn overlays_may_overlap() {
        let mut b = root();
        b.open(NodeKind::Container, rect(0.0, 0.0, 100.0, 100.0), "Stack");
        b.open(NodeKind::Container, rect(0.0, 0.0, 60.0, 30.0), "A");
        b.close();
        b.open(NodeKind::Container, rect(40.0, 0.0, 60.0, 30.0), "B");
        b.set_overlays_siblings(true);
        b.close();
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn a_portal_outside_the_viewport_is_caught() {
        let mut b = root();
        b.open(NodeKind::Portal, rect(700.0, 500.0, 300.0, 200.0), "Menu");
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::ViewportContainment);
    }

    #[test]
    fn an_inside_portal_is_fine() {
        let mut b = root();
        b.open(NodeKind::Portal, rect(10.0, 10.0, 200.0, 100.0), "Menu");
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn text_that_escapes_its_parent_is_caught() {
        let mut b = root();
        b.open(NodeKind::Container, rect(10.0, 10.0, 60.0, 20.0), "Pill");
        b.open(
            NodeKind::Text {
                ink: rect(10.0, 10.0, 120.0, 20.0),
                ellipsis: false,
            },
            rect(10.0, 10.0, 120.0, 20.0),
            "Label",
        );
        b.close();
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::TextOverflow);
        assert!(diagnostics[0].message.contains("content box"));
    }

    #[test]
    fn ellipsised_text_may_paint_past_its_parent() {
        let mut b = root();
        b.open(NodeKind::Container, rect(10.0, 10.0, 60.0, 20.0), "Pill");
        b.open(
            NodeKind::Text {
                ink: rect(10.0, 10.0, 120.0, 20.0),
                ellipsis: true,
            },
            rect(10.0, 10.0, 120.0, 20.0),
            "Label",
        );
        b.close();
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn low_contrast_text_is_caught() {
        let mut b = root();
        b.open(
            NodeKind::Text {
                ink: rect(10.0, 10.0, 100.0, 20.0),
                ellipsis: false,
            },
            rect(10.0, 10.0, 100.0, 20.0),
            "Hud",
        );
        b.set_text_colors([220, 227, 242], [233, 237, 247]);
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].rule, Rule::TextContrast);
        assert!(diagnostics[0].message.contains("below 4.5:1"));
    }

    #[test]
    fn a_dark_hud_has_readable_contrast() {
        let mut b = root();
        b.open(
            NodeKind::Text {
                ink: rect(10.0, 10.0, 100.0, 20.0),
                ellipsis: false,
            },
            rect(10.0, 10.0, 100.0, 20.0),
            "Hud",
        );
        b.set_text_colors([28, 30, 38], [255, 255, 255]);
        b.close();
        b.close();
        assert!(check(&b.build()).is_empty());
    }

    #[test]
    fn diagnostics_serialise_to_structured_json() {
        let mut b = root();
        b.open(NodeKind::Portal, rect(900.0, 0.0, 10.0, 10.0), "Menu");
        b.close();
        b.close();
        let diagnostics = check(&b.build());
        let json = diagnostics[0].to_json();
        assert!(json.starts_with('{') && json.ends_with('}'));
        assert!(json.contains("\"rule\":\"AssertViewportContainment\""));
        assert!(json.contains("\"node\":2"));
        assert!(json.contains("\"source\":\"crates"));
        assert!(json.contains("\"path\":\"Root/Menu\""));
        assert!(json.contains("\"chain\":[1,2]"));
        assert!(!json.contains('\n'));
    }

    #[test]
    fn json_escaping_handles_quotes() {
        assert_eq!(escape("a\"b"), "a\\\"b");
        assert_eq!(escape("a\\b"), "a\\\\b");
        assert_eq!(escape("a\nb"), "a\\nb");
    }

    #[test]
    fn every_rule_has_a_doc_name() {
        for rule in Rule::ALL {
            assert!(rule.name().starts_with("Assert"));
        }
    }

    #[test]
    fn non_finite_text_ink_and_min_size_are_caught() {
        let mut b = root();
        b.open(
            NodeKind::Text {
                ink: rect(f32::NAN, 0.0, 20.0, 10.0),
                ellipsis: false,
            },
            rect(0.0, 0.0, 20.0, 10.0),
            "BadInk",
        );
        b.close();
        b.open(
            NodeKind::Interactive {
                min_size: unbound_math::Vec2::new(f32::INFINITY, 24.0),
                occluded: false,
            },
            rect(30.0, 0.0, 40.0, 40.0),
            "BadMinSize",
        );
        b.close();
        b.close();

        let diagnostics = check(&b.build());
        let non_finite: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.rule == Rule::NoNaNOrInf)
            .collect();
        assert_eq!(non_finite.len(), 2, "{diagnostics:?}");
    }

    #[test]
    fn diagnostic_json_serializes_non_finite_coords_as_null() {
        let mut b = root();
        b.open(
            NodeKind::Container,
            rect(f32::NAN, f32::INFINITY, 10.0, f32::NEG_INFINITY),
            "Bad",
        );
        b.close();
        b.close();

        let diagnostics = check(&b.build());
        let json = diagnostics[0].to_json();
        assert!(json.contains("\"rect\":[null,null,10,null]"), "{json}");
        assert!(
            !json.contains("[NaN")
                && !json.contains(",NaN")
                && !json.contains(",inf")
                && !json.contains(",-inf"),
            "{json}"
        );
    }
}
