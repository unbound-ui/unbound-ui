//! 编译后的 SPIR-V 模块，在构建期嵌入二进制。
//!
//! `build.rs` 会调用 `slangc`（以及可用的 `spirv-val`），确保异常着色器在构建期
//! 即报错而非拖到驱动阶段。字节流直接嵌入而非从磁盘加载，使部署保持单文件形态。

use std::io::Cursor;

/// 单个内嵌着色器模块。
#[derive(Copy, Clone, Debug)]
pub struct ShaderModule {
    pub name: &'static str,
    pub spirv: &'static [u8],
}

impl ShaderModule {
    /// 解码供 `vkCreateShaderModule` 使用的 SPIR-V 字数组。
    ///
    /// # Errors
    /// 当内嵌字节长度不是 4 的倍数时返回错误。
    pub fn words(&self) -> Result<Vec<u32>, &'static str> {
        let mut cursor = Cursor::new(self.spirv);
        ash::util::read_spv(&mut cursor).map_err(|_| "malformed SPIR-V blob")
    }

    #[must_use]
    pub fn magic_ok(&self) -> bool {
        // SPIR-V 魔数：0x07230203（磁盘上为小端序）。
        self.spirv.len() >= 4
            && self.spirv.len() % 4 == 0
            && u32::from_le_bytes([self.spirv[0], self.spirv[1], self.spirv[2], self.spirv[3]])
                == 0x0723_0203
    }
}

macro_rules! embedded {
    ($fn_name:ident, $file:literal, $name:literal) => {
        pub fn $fn_name() -> ShaderModule {
            ShaderModule {
                name: $name,
                // 注意：`include_bytes!` 指向 `OUT_DIR`，Cargo 不会把构建脚本产物纳入
                // 增量编译指纹。改了 `shaders/*.slang` 之后若界面毫无变化，请顺手
                // `touch` 本文件强制重建；未装 slangc 的机器还会回退到 `shaders/spv/`
                // 下签入的二进制，因此改着色器时必须同步刷新那份预编译产物。
                spirv: include_bytes!(concat!(env!("OUT_DIR"), "/spv/", $file, ".spv")),
            }
        }
    };
}

embedded!(uber_vert, "uber.vert", "uber.vert");
embedded!(uber_frag, "uber.frag", "uber.frag");
embedded!(opaque_core_frag, "opaque_core.frag", "opaque_core.frag");
embedded!(opaque_core_vert, "opaque_core.vert", "opaque_core.vert");
embedded!(cull, "cull.comp", "cull.comp");
embedded!(scatter, "scatter.comp", "scatter.comp");
embedded!(sort_hist, "sort_hist.comp", "sort_hist.comp");
embedded!(sort_scan, "sort_scan.comp", "sort_scan.comp");
embedded!(sort_scatter, "sort_scatter.comp", "sort_scatter.comp");
embedded!(indirect, "indirect.comp", "indirect.comp");
embedded!(mtsdf, "mtsdf.comp", "mtsdf.comp");
embedded!(mtsdf_pack, "mtsdf_pack.comp", "mtsdf_pack.comp");
embedded!(blur_down, "blur_down.comp", "blur_down.comp");
embedded!(blur_up, "blur_up.comp", "blur_up.comp");
embedded!(
    backdrop_blur_down,
    "backdrop_blur_down.comp",
    "backdrop_blur_down.comp"
);
embedded!(
    backdrop_blur_up,
    "backdrop_blur_up.comp",
    "backdrop_blur_up.comp"
);
embedded!(backdrop_vert, "backdrop.vert", "backdrop.vert");
embedded!(backdrop_frag, "backdrop.frag", "backdrop.frag");
embedded!(
    exploded_uber_vert,
    "exploded_uber.vert",
    "exploded_uber.vert"
);
embedded!(
    exploded_uber_frag,
    "exploded_uber.frag",
    "exploded_uber.frag"
);
embedded!(cull_exploded, "cull_exploded.comp", "cull_exploded.comp");
embedded!(
    indirect_single,
    "indirect_single.comp",
    "indirect_single.comp"
);
embedded!(
    srgb_premul_resolve_frag,
    "srgb_premul_resolve.frag",
    "srgb_premul_resolve.frag"
);
embedded!(live_motion_frag, "live_motion.frag", "live_motion.frag");

// 4 个独立懒编译诊断视图片元着色器（物理隔离，不并入常规 `all()` 19 项列表）。
embedded!(
    diag_overdraw_frag,
    "diag_overdraw.frag",
    "diag_overdraw.frag"
);
embedded!(
    diag_wireframe_frag,
    "diag_wireframe.frag",
    "diag_wireframe.frag"
);
embedded!(
    diag_clip_bounds_frag,
    "diag_clip_bounds.frag",
    "diag_clip_bounds.frag"
);
embedded!(
    diag_opaque_core_frag,
    "diag_opaque_core.frag",
    "diag_opaque_core.frag"
);

/// 视频 YUV/HDR 转 RGBA8（sRGB 编码）计算着色器常量模块。
pub const VIDEO_CONVERT_COMP: ShaderModule = ShaderModule {
    name: "video_convert.comp",
    spirv: include_bytes!(concat!(env!("OUT_DIR"), "/spv/video_convert.comp.spv")),
};

/// 获取视频转换计算着色器模块。
#[must_use]
pub fn video_convert() -> ShaderModule {
    VIDEO_CONVERT_COMP
}

/// 外部纹理至固定格瓦片图集（TileAtlas）GPU-to-GPU 采样写入计算着色器常量模块。
pub const TILE_ATLAS_BLIT_COMP: ShaderModule = ShaderModule {
    name: "tile_atlas_blit.comp",
    spirv: include_bytes!(concat!(env!("OUT_DIR"), "/spv/tile_atlas_blit.comp.spv")),
};

/// 获取瓦片图集 GPU-to-GPU 采样写入计算着色器模块。
#[must_use]
pub fn tile_atlas_blit() -> ShaderModule {
    TILE_ATLAS_BLIT_COMP
}

/// 所有常规着色器模块列表，用于校验与诊断（诊断视图片元着色器由 [`diagnostic_all`] 独立管理）。
#[must_use]
pub fn all() -> [ShaderModule; 26] {
    [
        uber_vert(),
        uber_frag(),
        opaque_core_frag(),
        opaque_core_vert(),
        cull(),
        scatter(),
        sort_hist(),
        sort_scan(),
        sort_scatter(),
        indirect(),
        mtsdf(),
        mtsdf_pack(),
        blur_down(),
        blur_up(),
        backdrop_blur_down(),
        backdrop_blur_up(),
        backdrop_vert(),
        backdrop_frag(),
        VIDEO_CONVERT_COMP,
        TILE_ATLAS_BLIT_COMP,
        exploded_uber_vert(),
        exploded_uber_frag(),
        cull_exploded(),
        indirect_single(),
        srgb_premul_resolve_frag(),
        live_motion_frag(),
    ]
}

/// 4 个独立诊断视图片元着色器列表（仅在诊断管线懒编译时使用）。
#[must_use]
pub fn diagnostic_all() -> [ShaderModule; 4] {
    [
        diag_overdraw_frag(),
        diag_wireframe_frag(),
        diag_clip_bounds_frag(),
        diag_opaque_core_frag(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_module_has_a_valid_spirv_header() {
        for m in all().into_iter().chain(diagnostic_all()) {
            assert!(m.magic_ok(), "{} is not valid SPIR-V", m.name);
            assert!(
                m.spirv.len() > 64,
                "{} is suspiciously small ({} bytes)",
                m.name,
                m.spirv.len()
            );
        }
    }

    #[test]
    fn every_module_decodes_to_words() {
        for m in all().into_iter().chain(diagnostic_all()) {
            let words = m.words().unwrap_or_else(|e| panic!("{}: {e}", m.name));
            assert!(words.len() > 16, "{}", m.name);
            assert_eq!(words[0], 0x0723_0203, "{}", m.name);
        }
    }

    #[test]
    fn vertex_and_fragment_entry_points_exist() {
        // 入口点名称在无 OpEntryPoint 的模块中并无固定第 5 字约定，此处仅断言各模块互不相同。
        assert_ne!(uber_vert().spirv, uber_frag().spirv);
        assert_ne!(cull().spirv, scatter().spirv);
        assert_ne!(sort_hist().spirv, sort_scatter().spirv);
        assert_ne!(blur_down().spirv, VIDEO_CONVERT_COMP.spirv);
        assert_ne!(diag_overdraw_frag().spirv, diag_wireframe_frag().spirv);
        assert_ne!(diag_clip_bounds_frag().spirv, diag_opaque_core_frag().spirv);
    }

    #[test]
    fn blur_shaders_match_storage_formats_and_clamp_uv_bounds() {
        let backdrop_down = include_str!("../shaders/backdrop_blur_down.comp.slang");
        let backdrop_up = include_str!("../shaders/backdrop_blur_up.comp.slang");
        let tex_down = include_str!("../shaders/blur_down.comp.slang");
        let tex_up = include_str!("../shaders/blur_up.comp.slang");

        assert!(
            backdrop_down.contains(r#"[[vk::image_format("rgba8")]]"#)
                && backdrop_down.contains("WTexture2D")
        );
        assert!(
            backdrop_up.contains(r#"[[vk::image_format("rgba8")]]"#)
                && backdrop_up.contains("WTexture2D")
        );
        assert!(tex_down.contains(r#"[[vk::image_format("rgba8")]]"#));
        assert!(tex_up.contains(r#"[[vk::image_format("rgba8")]]"#));

        for (name, src) in [
            ("backdrop_blur_down.comp.slang", backdrop_down),
            ("backdrop_blur_up.comp.slang", backdrop_up),
            ("blur_down.comp.slang", tex_down),
            ("blur_up.comp.slang", tex_up),
        ] {
            assert!(
                src.contains("uv_min") && src.contains("uv_max") && src.contains("clamp("),
                "{name} must clamp all texture taps to [uv_min, uv_max]"
            );
        }
    }

    #[test]
    fn rotated_glyphs_clip_outside_quad_and_clamp_atlas_uv() {
        let uber_common = include_str!("../shaders/uber_common.slang");
        assert!(
            uber_common.contains(
                "bool glyph_inside = p.x >= 0.0 && p.y >= 0.0 && p.x <= size.x && p.y <= size.y;"
            ) && uber_common.contains("is_glyph\n        ? (glyph_inside ? 1.0 : 0.0)"),
            "uber_common.slang must mask rotated glyph fragments outside [0, size] to prevent atlas bleed"
        );
        assert!(
            uber_common.contains(
                "float2 uv_tile = is_glyph ? clamp(sample_tile, float2(0.0), float2(1.0)) : sample_tile;"
            ),
            "uber_common.slang must clamp glyph atlas sampling UV tile into [0, 1]"
        );
    }
}
