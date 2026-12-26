use std::io::Cursor;

#[derive(Copy, Clone, Debug)]
pub struct ShaderModule {
    pub name: &'static str,
    pub spirv: &'static [u8],
}

impl ShaderModule {
    pub fn words(&self) -> Result<Vec<u32>, &'static str> {
        let mut cursor = Cursor::new(self.spirv);
        ash::util::read_spv(&mut cursor).map_err(|_| "malformed SPIR-V blob")
    }

    #[must_use]
    pub fn magic_ok(&self) -> bool {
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

pub const VIDEO_CONVERT_COMP: ShaderModule = ShaderModule {
    name: "video_convert.comp",
    spirv: include_bytes!(concat!(env!("OUT_DIR"), "/spv/video_convert.comp.spv")),
};

#[must_use]
pub fn video_convert() -> ShaderModule {
    VIDEO_CONVERT_COMP
}

pub const TILE_ATLAS_BLIT_COMP: ShaderModule = ShaderModule {
    name: "tile_atlas_blit.comp",
    spirv: include_bytes!(concat!(env!("OUT_DIR"), "/spv/tile_atlas_blit.comp.spv")),
};

#[must_use]
pub fn tile_atlas_blit() -> ShaderModule {
    TILE_ATLAS_BLIT_COMP
}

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
