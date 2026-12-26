use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::mix_key;
use unbound_abi::RawNodeDesc;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    #[track_caller]
    pub fn tooltip(&mut self, key: u64, desc: unbound_widgets::TooltipDesc) -> NodeId {
        self.add(key, desc)
    }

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
            ov.z_base = prev_z.saturating_add(1);
            ov.container(content_key, content_desc, build);
            ov.z_base = prev_z;
        })
    }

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
