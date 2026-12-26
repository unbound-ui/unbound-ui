use crate::ExternalTextureDesc;
use crate::ViewBuilder;
use crate::WidgetSpec;
use crate::assets::AssetHub;
use crate::assets::ExternalTextureHandle;
use unbound_abi::Dim;
use unbound_abi::RawNodeDesc;
use unbound_math::Rect;
use unbound_math::Vec2;
use unbound_widgets::ControlState;
use unbound_world::NodeId;

impl<'a> ViewBuilder<'a> {
    #[track_caller]
    pub fn image(&mut self, key: u64, desc: unbound_widgets::ImageDesc) -> NodeId {
        let mut node_desc = RawNodeDesc::container();
        if desc.rect.width() > 0.0 {
            node_desc = node_desc.width(Dim::px(desc.rect.width()));
        }
        if desc.rect.height() > 0.0 {
            node_desc = node_desc.height(Dim::px(desc.rect.height()));
        }
        self.widget(key, node_desc, WidgetSpec::Image(desc))
    }

    pub fn image_external(
        &mut self,
        key: u64,
        handle: ExternalTextureHandle,
        size: Vec2,
        fit: unbound_widgets::ObjectFit,
    ) -> NodeId {
        self.image_external_with(key, ExternalTextureDesc::new(handle, size, fit))
    }

    pub fn image_external_with(&mut self, key: u64, desc: ExternalTextureDesc) -> NodeId {
        let node_desc = RawNodeDesc::container().size(desc.size.x.max(0.0), desc.size.y.max(0.0));
        self.image_external_with_layout(key, node_desc, desc)
    }

    #[track_caller]
    pub fn image_external_with_layout(
        &mut self,
        key: u64,
        node_desc: RawNodeDesc,
        desc: ExternalTextureDesc,
    ) -> NodeId {
        self.widget(key, node_desc, WidgetSpec::ExternalImage(desc))
    }

    #[must_use]
    pub fn assets(&self) -> &AssetHub {
        self.assets
    }

    pub fn backdrop_image(&mut self, key: u64, asset: unbound_asset::AssetId) -> bool {
        self.backdrop_image_sampled_with_opacity(key, asset, None, 1.0)
    }

    pub fn backdrop_image_sampled_with_opacity(
        &mut self,
        key: u64,
        asset: unbound_asset::AssetId,
        sample_uv: Option<Rect>,
        opacity: f32,
    ) -> bool {
        use unbound_widgets::{ImageAssetResolver, ImageDesc, ObjectFit};
        if self.assets.resolve(asset).is_none() {
            return false;
        }
        let viewport = self.ctx.viewport;
        let mut desc = ImageDesc::new(Rect::new(0.0, 0.0, viewport.x, viewport.y), viewport, 0)
            .with_asset(asset)
            .with_fit(ObjectFit::Fill);
        if let Some(uv) = sample_uv {
            desc = desc.with_sample_uv(uv);
        }
        desc.z = 0;
        let mut output = unbound_widgets::emit_image_with_assets(
            key,
            &desc,
            ControlState::default(),
            self.assets,
        );
        let alpha = opacity.clamp(0.0, 1.0);
        if alpha < 1.0 {
            for primitive in &mut output.primitives {
                primitive.z_and_opacity = unbound_gpu::data::GpuPrimitiveInstance::pack_z_opacity(
                    primitive.depth_u16(),
                    alpha,
                );
            }
        }
        self.collector.push(key, output);
        true
    }
}
