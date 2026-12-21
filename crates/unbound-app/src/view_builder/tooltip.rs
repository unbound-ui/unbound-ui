//! lang-allow: 中文注释与文档
//! `ViewBuilder` 的 `tooltip` 域方法实现。

use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::mix_key;
use unbound_abi::Edges;
use unbound_abi::RawNodeDesc;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    /// 声明式工具提示（Tooltip）快捷方式（支持窗口内自动翻转与安全边距钳制）。
    #[track_caller]
    pub fn tooltip(&mut self, key: u64, desc: unbound_widgets::TooltipDesc) -> NodeId {
        self.add(key, desc)
    }

    /// 声明式纯展示富内容工具提示浮层（ADR-0030）：
    ///
    /// 挂载于 [`unbound_widgets::overlay::OverlayEntry::tooltip`]（`OverlayKind::Tooltip`），
    /// 允许在闭包内自由组合图标、标题、正文、`Kbd` 快捷键徽章等任意展示型子组件树；
    /// 运行时强制保持鼠标穿透（不注册任何命中区域）且不抢占键盘焦点。
    pub fn tooltip_with(
        &mut self,
        key: u64,
        anchor_key: u64,
        mut desc: unbound_widgets::TooltipDesc,
        build: impl FnOnce(&mut Self),
    ) -> NodeId {
        let effective_key = self.scoped_key(key);
        let effective_anchor = self.scoped_key(anchor_key);
        if desc.anchor.width() <= 0.0 && desc.anchor.height() <= 0.0 {
            if let Some(r) = self.widget_rect(effective_anchor) {
                desc.anchor = r;
            }
        }
        if desc.viewport.width() <= 0.0 && desc.viewport.height() <= 0.0 {
            desc.viewport = self.viewport_rect();
        }
        let bounds = desc.rect();
        let padding = desc.padding;
        let entry = unbound_widgets::overlay::OverlayEntry::tooltip(
            effective_key,
            effective_anchor,
            bounds,
        );
        self.overlay_layer(key, entry, |ov| {
            let bg_key = mix_key(effective_key, 0x544F_4F4C);
            let bg_desc = RawNodeDesc::container().absolute().bounds(
                0.0,
                0.0,
                bounds.width().max(1.0),
                bounds.height().max(1.0),
            );
            ov.widget(
                bg_key,
                bg_desc,
                WidgetSpec::TooltipShell {
                    anchor_key: effective_anchor,
                    desc,
                    render_content: false,
                },
            );
            // 应用 WinUI 3 非对称内边距，使闭包内展示型子组件自动排布于 `content_rect` 中。
            let content_key = mix_key(effective_key, 0x544F_4F43);
            let content_desc = RawNodeDesc::container()
                .column()
                .size(bounds.width().max(1.0), bounds.height().max(1.0))
                .padding(unbound_abi::Edges::ltrb(
                    padding.left,
                    padding.top,
                    padding.right,
                    padding.bottom,
                ));
            let prev_z = ov.z_base;
            // 确保自定义富内容子节点始终位于工具提示背景外壳（`prev_z`）之上，即便子节点自身 `z = 0`。
            ov.z_base = prev_z.saturating_add(1);
            ov.container(content_key, content_desc, build);
            ov.z_base = prev_z;
        })
    }

    /// 声明式托管纯文本工具提示（ADR-0035）：
    ///
    /// 锚定到 `anchor_key`，由运行时自动托管悬停延迟（默认 `400ms`）、
    /// `300ms` 悬停预热窗口免延迟切换、键盘焦点（`focus_visible`）即时触发与自动隐藏。
    /// 未激活时仅登记锚点，不挂载浮层也不参与布局。
    pub fn tooltip_for(
        &mut self,
        anchor_key: u64,
        mut desc: unbound_widgets::TooltipDesc,
    ) -> Option<NodeId> {
        let effective_anchor = self.scoped_key(anchor_key);
        let delay_ms = desc.delay_ms.max(0.0).round() as u64;
        self.memo_cache
            .record_managed_tooltip_anchor(effective_anchor, delay_ms);
        self.managed_tooltip_anchors
            .insert(effective_anchor, delay_ms);
        if self.active_managed_tooltip_anchor != Some(effective_anchor) {
            return None;
        }
        if desc.anchor.width() <= 0.0 && desc.anchor.height() <= 0.0 {
            if let Some(r) = self.widget_rect(effective_anchor) {
                desc.anchor = r;
            }
        }
        if desc.viewport.width() <= 0.0 && desc.viewport.height() <= 0.0 {
            desc.viewport = self.viewport_rect();
        }
        let has_shortcut = desc.shortcut.as_ref().is_some_and(|s| !s.is_empty());
        {
            let mut text_ctx = unbound_widgets::TextCtx {
                engine: self.text_engine,
                cache: self.glyph_cache,
                atlas_clock: self.atlas_clock,
                raster_scale: self.ctx.effective_scale,
                caret_blink_visible: true,
            };
            desc = desc.measured_with_text_ctx(&mut text_ctx);
        }
        let tip_key = mix_key(anchor_key, 0x5454_4950);
        let effective_tip_key = self.scoped_key(tip_key);
        let bounds = desc.rect();
        let entry = unbound_widgets::overlay::OverlayEntry::tooltip(
            effective_tip_key,
            effective_anchor,
            bounds,
        );
        if has_shortcut {
            Some(self.overlay_layer(tip_key, entry, |ov| {
                let shell_key = mix_key(effective_tip_key, 0x544F_4F4C);
                let shell_desc = RawNodeDesc::container().absolute().bounds(
                    0.0,
                    0.0,
                    bounds.width().max(1.0),
                    bounds.height().max(1.0),
                );
                ov.widget(
                    shell_key,
                    shell_desc,
                    WidgetSpec::TooltipShell {
                        anchor_key: effective_anchor,
                        desc,
                        render_content: true,
                    },
                );
            }))
        } else {
            Some(self.overlay_layer(tip_key, entry, |ov| {
                ov.add(tip_key, desc);
            }))
        }
    }

    /// 声明式托管富内容工具提示（ADR-0035）：
    ///
    /// 与 [`Self::tooltip_for`] 共享同一运行时托管状态机；闭包 `build` 采用惰性求值，
    /// 仅当 `anchor_key` 当前处于激活显示态时才执行，未触发时零子树与布局开销。
    pub fn tooltip_for_with(
        &mut self,
        anchor_key: u64,
        desc: unbound_widgets::TooltipDesc,
        build: impl FnOnce(&mut Self),
    ) -> Option<NodeId> {
        let effective_anchor = self.scoped_key(anchor_key);
        let delay_ms = desc.delay_ms.max(0.0).round() as u64;
        self.memo_cache
            .record_managed_tooltip_anchor(effective_anchor, delay_ms);
        self.managed_tooltip_anchors
            .insert(effective_anchor, delay_ms);
        if self.active_managed_tooltip_anchor != Some(effective_anchor) {
            return None;
        }
        let tip_key = mix_key(anchor_key, 0x5454_5249);
        Some(self.tooltip_with(tip_key, anchor_key, desc, build))
    }
}
