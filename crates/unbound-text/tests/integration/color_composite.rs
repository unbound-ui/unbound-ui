use unbound_text::composite::{CompositePlacement, composite_layers_into};
use unbound_text::{
    BitmapLayer, ColorLayer, CompositeLayer, CompositeOutcome, LayerColor, PositionedGlyph,
    bgra_premul_to_rgba, cluster_hash, cluster_ranges, composite, composite_layers,
};

fn solid(w: u32, h: u32) -> Vec<u8> {
    vec![255u8; (w * h) as usize]
}

fn glyph(cluster: u32) -> PositionedGlyph {
    PositionedGlyph {
        glyph_id: 1,
        face_index: 0,
        x: 0.0,
        y: 0.0,
        w: 10.0,
        font_size: 16.0,
        cluster,
        level: 0,
        _pad: [0; 3],
    }
}

fn px(bitmap: &unbound_text::CompositeBitmap, row: usize, col: usize) -> [u8; 4] {
    let i = (row * bitmap.width as usize + col) * 4;
    let mut out = [0u8; 4];
    out.copy_from_slice(&bitmap.data[i..i + 4]);
    out
}

#[test]
fn opaque_layer_over_opaque_layer_keeps_top_color() {
    let top_cov = solid(1, 1);
    let bottom_cov = solid(1, 1);
    let layers = [
        ColorLayer {
            color: LayerColor {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            coverage: &bottom_cov,
            width: 1,
            height: 1,
            left: 0,
            top: 0,
        },
        ColorLayer {
            color: LayerColor {
                r: 0.0,
                g: 0.0,
                b: 1.0,
                a: 1.0,
            },
            coverage: &top_cov,
            width: 1,
            height: 1,
            left: 0,
            top: 0,
        },
    ];
    let CompositeOutcome::Color(bitmap) = composite(&layers) else {
        panic!("expected a color composite");
    };
    assert_eq!((bitmap.width, bitmap.height), (1, 1));
    assert_eq!(bitmap.data, vec![0, 0, 255, 255]);
}

#[test]
fn half_transparent_layer_over_opaque_layer_is_straight_alpha() {
    let cov = solid(1, 1);
    let layers = [
        ColorLayer {
            color: LayerColor {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            coverage: &cov,
            width: 1,
            height: 1,
            left: 0,
            top: 0,
        },
        ColorLayer {
            color: LayerColor {
                r: 0.0,
                g: 0.0,
                b: 1.0,
                a: 0.5,
            },
            coverage: &cov,
            width: 1,
            height: 1,
            left: 0,
            top: 0,
        },
    ];
    let CompositeOutcome::Color(bitmap) = composite(&layers) else {
        panic!("expected a color composite");
    };
    assert_eq!(bitmap.data, vec![128, 0, 128, 255]);
}

#[test]
fn coverage_scales_alpha_but_not_hue() {
    let cov = vec![128u8];
    let layers = [ColorLayer {
        color: LayerColor {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        },
        coverage: &cov,
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    }];
    let CompositeOutcome::Color(bitmap) = composite(&layers) else {
        panic!("expected a color composite");
    };
    assert_eq!(bitmap.data, vec![255, 0, 0, 128]);
}

#[test]
fn fully_transparent_layers_report_not_color() {
    let cov = solid(2, 2);
    let zero = ColorLayer {
        color: LayerColor {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        },
        coverage: &cov,
        width: 2,
        height: 2,
        left: 0,
        top: 0,
    };
    assert!(matches!(composite(&[zero]), CompositeOutcome::NotColor));
}

#[test]
fn bounding_box_is_the_union_of_layer_rects() {
    let a = solid(2, 2);
    let b = solid(1, 1);
    let layers = [
        ColorLayer {
            color: LayerColor {
                r: 1.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
            coverage: &a,
            width: 2,
            height: 2,
            left: 0,
            top: 0,
        },
        ColorLayer {
            color: LayerColor {
                r: 0.0,
                g: 1.0,
                b: 0.0,
                a: 1.0,
            },
            coverage: &b,
            width: 1,
            height: 1,
            left: 2,
            top: 1,
        },
    ];
    let CompositeOutcome::Color(bitmap) = composite(&layers) else {
        panic!("expected a color composite");
    };
    assert_eq!((bitmap.width, bitmap.height), (3, 2));
    assert_eq!((bitmap.left, bitmap.top), (0, 0));
    assert_eq!(px(&bitmap, 1, 2), [0, 255, 0, 255]);
    assert_eq!(px(&bitmap, 1, 0), [255, 0, 0, 255]);
    assert_eq!(px(&bitmap, 0, 2)[3], 0);
}

#[test]
fn negative_offsets_shift_the_bounding_box_origin() {
    let cov = solid(1, 1);
    let layers = [ColorLayer {
        color: LayerColor {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        },
        coverage: &cov,
        width: 1,
        height: 1,
        left: -3,
        top: -4,
    }];
    let CompositeOutcome::Color(bitmap) = composite(&layers) else {
        panic!("expected a color composite");
    };
    assert_eq!((bitmap.left, bitmap.top), (-3, -4));
    assert_eq!((bitmap.width, bitmap.height), (1, 1));
}

#[test]
fn cluster_hash_is_zero_for_single_glyph_and_stable_otherwise() {
    assert_eq!(cluster_hash(&[42]), 0);
    assert_eq!(cluster_hash(&[]), 0);

    let a = cluster_hash(&[1284, 389, 1464]);
    let b = cluster_hash(&[1284, 389, 1464]);
    let c = cluster_hash(&[1284, 389, 1272]);
    assert_eq!(a, b, "the same cluster must hash to the same id");
    assert_ne!(a, c, "clusters sharing a prefix must not collide");
    assert_ne!(
        a, 0,
        "a multi-glyph cluster must not hash to the single-glyph path"
    );
}

#[test]
fn cluster_ranges_group_consecutive_equal_clusters() {
    let glyphs = [
        glyph(0),
        glyph(0),
        glyph(4),
        glyph(10),
        glyph(10),
        glyph(10),
    ];
    let ranges = cluster_ranges(&glyphs);
    let spans: Vec<(usize, usize)> = ranges.iter().map(|r| (r.start, r.end)).collect();
    assert_eq!(spans, vec![(0, 2), (2, 3), (3, 6)]);
}

#[test]
fn cluster_ranges_of_empty_slice_is_empty() {
    assert!(cluster_ranges(&[]).is_empty());
}

#[test]
fn opaque_bitmap_layer_passes_through_unchanged() {
    let rgba = [
        255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255,
    ];
    let outcome = composite_layers(&[CompositeLayer::Bitmap(BitmapLayer {
        rgba: &rgba,
        width: 2,
        height: 2,
        left: 0,
        top: 0,
    })]);
    let CompositeOutcome::Color(bitmap) = outcome else {
        panic!("an opaque bitmap layer must composite");
    };
    assert_eq!(bitmap.width, 2);
    assert_eq!(bitmap.height, 2);
    assert_eq!(bitmap.data, rgba.to_vec());
}

#[test]
fn translucent_bitmap_over_solid_matches_manual_blend() {
    let solid_layer = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(0.0, 0.0, 1.0, 1.0),
        coverage: &[255],
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    });
    let rgba = [255u8, 0, 0, 128];
    let bitmap_layer = CompositeLayer::Bitmap(BitmapLayer {
        rgba: &rgba,
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    });
    let CompositeOutcome::Color(bitmap) = composite_layers(&[solid_layer, bitmap_layer]) else {
        panic!("the stack must composite");
    };
    assert_eq!(bitmap.data[0], 128, "red is scaled by the source alpha");
    assert_eq!(bitmap.data[1], 0);
    assert_eq!(bitmap.data[2], 127, "blue is scaled by 1 - source alpha");
    assert_eq!(bitmap.data[3], 255, "the opaque base keeps alpha at full");
}

#[test]
fn premultiplied_bgra_is_expanded_to_straight_rgba() {
    let bgra = [128u8, 0, 0, 128];
    let rgba = bgra_premul_to_rgba(&bgra, 1, 1);
    assert_eq!(rgba, vec![0, 0, 255, 128]);

    let bgra = [10u8, 20, 30, 255];
    assert_eq!(bgra_premul_to_rgba(&bgra, 1, 1), vec![30, 20, 10, 255]);

    assert_eq!(bgra_premul_to_rgba(&[0, 0, 0, 0], 1, 1), vec![0, 0, 0, 0]);

    assert!(bgra_premul_to_rgba(&[1, 2, 3, 4], 2, 2).is_empty());
}

#[test]
fn bitmap_and_vector_layers_share_one_bounding_box() {
    let vector = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(1.0, 0.0, 0.0, 1.0),
        coverage: &[255],
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    });
    let rgba = [0u8, 0, 255, 255];
    let bitmap = CompositeLayer::Bitmap(BitmapLayer {
        rgba: &rgba,
        width: 1,
        height: 1,
        left: 3,
        top: 2,
    });
    let CompositeOutcome::Color(out) = composite_layers(&[vector, bitmap]) else {
        panic!("mixed layers must composite");
    };
    assert_eq!((out.width, out.height), (4, 3));
    assert_eq!((out.left, out.top), (0, 0));
    let at = |row: usize, col: usize| (row * 4 + col) * 4;
    assert_eq!(&out.data[at(0, 0)..at(0, 0) + 4], &[255, 0, 0, 255]);
    let idx = at(2, 3);
    assert_eq!(&out.data[idx..idx + 4], &[0, 0, 255, 255]);
    let idx = at(0, 3);
    assert_eq!(out.data[idx + 3], 0, "the gap must stay transparent");
}

#[test]
fn invisible_bitmap_layers_are_ignored() {
    let empty = CompositeLayer::Bitmap(BitmapLayer {
        rgba: &[],
        width: 0,
        height: 0,
        left: 0,
        top: 0,
    });
    assert_eq!(composite_layers(&[empty]), CompositeOutcome::NotColor);

    let transparent = [0u8, 0, 0, 0];
    let solid = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(0.0, 1.0, 0.0, 1.0),
        coverage: &[255],
        width: 1,
        height: 1,
        left: 5,
        top: 5,
    });
    let layer = CompositeLayer::Bitmap(BitmapLayer {
        rgba: &transparent,
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    });
    let CompositeOutcome::Color(out) = composite_layers(&[layer, solid]) else {
        panic!("the solid layer must still composite");
    };
    assert_eq!((out.width, out.height), (1, 1));
    assert_eq!((out.left, out.top), (5, 5));
}

#[test]
fn composite_layers_into_reuses_buffer_and_clears_on_none() {
    let mut out = Vec::with_capacity(64);
    let initial_ptr = out.as_ptr();
    let initial_cap = out.capacity();

    let rgba = [
        255u8, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 64, 12, 34, 56, 255,
    ];
    let placement = composite_layers_into(
        &[CompositeLayer::Bitmap(BitmapLayer {
            rgba: &rgba,
            width: 2,
            height: 2,
            left: -2,
            top: 3,
        })],
        &mut out,
    );
    assert_eq!(
        placement,
        Some(CompositePlacement {
            width: 2,
            height: 2,
            left: -2,
            top: 3,
        })
    );
    assert_eq!(out, rgba);
    assert_eq!(out.as_ptr(), initial_ptr, "buffer must be reused in place");
    assert!(out.capacity() >= initial_cap);

    assert_eq!(composite_layers_into(&[], &mut out), None);
    assert!(out.is_empty());
    assert_eq!(out.as_ptr(), initial_ptr);
    assert!(out.capacity() >= initial_cap);
}

#[test]
fn single_solid_fast_path_matches_coverage_and_alpha() {
    let cov = [0u8, 128, 255, 64];
    let layer = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(1.0, 0.5, 0.0, 0.5),
        coverage: &cov,
        width: 2,
        height: 2,
        left: 1,
        top: -1,
    });
    let mut out = vec![99u8; 32];
    let placement = composite_layers_into(&[layer], &mut out);
    assert_eq!(
        placement,
        Some(CompositePlacement {
            width: 2,
            height: 2,
            left: 1,
            top: -1,
        })
    );
    assert_eq!(&out[0..4], &[0, 0, 0, 0]);
    assert_eq!(&out[4..8], &[255, 128, 0, 64]);
    assert_eq!(&out[8..12], &[255, 128, 0, 128]);
    assert_eq!(&out[12..16], &[255, 128, 0, 32]);
}

#[test]
fn mismatched_solid_coverage_does_not_inflate_bounding_box() {
    let bad = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(1.0, 0.0, 0.0, 1.0),
        coverage: &[255, 255],
        width: 2,
        height: 2,
        left: -50,
        top: -50,
    });
    let good = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(0.0, 1.0, 0.0, 1.0),
        coverage: &[255],
        width: 1,
        height: 1,
        left: 7,
        top: 9,
    });
    let mut out = Vec::new();
    let placement = composite_layers_into(&[bad, good], &mut out);
    assert_eq!(
        placement,
        Some(CompositePlacement {
            width: 1,
            height: 1,
            left: 7,
            top: 9,
        })
    );
    assert_eq!(out, [0, 255, 0, 255]);
}

#[test]
fn more_than_64_layers_fallback_preserves_order_and_bounds() {
    let cov = [255u8];
    let mut layers: Vec<CompositeLayer<'_>> = (0..66)
        .map(|i| {
            CompositeLayer::Solid(ColorLayer {
                color: LayerColor::new(1.0, 0.0, 0.0, 1.0),
                coverage: &cov,
                width: 1,
                height: 1,
                left: i,
                top: 0,
            })
        })
        .collect();
    layers.push(CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(0.0, 0.0, 1.0, 1.0),
        coverage: &cov,
        width: 1,
        height: 1,
        left: 0,
        top: 0,
    }));

    let mut out = Vec::new();
    let placement = composite_layers_into(&layers, &mut out);
    assert_eq!(
        placement,
        Some(CompositePlacement {
            width: 66,
            height: 1,
            left: 0,
            top: 0,
        })
    );
    assert_eq!(&out[0..4], &[0, 0, 255, 255]);
    assert_eq!(&out[65 * 4..66 * 4], &[255, 0, 0, 255]);
}

#[test]
fn composite_layers_into_handles_opaque_bitmap_over_translucent_base() {
    let base_cov = solid(2, 1);
    let base = CompositeLayer::Solid(ColorLayer {
        color: LayerColor::new(1.0, 0.0, 0.0, 0.5),
        coverage: &base_cov,
        width: 2,
        height: 1,
        left: 0,
        top: 0,
    });
    let top_rgba = [0u8, 255, 0, 255];
    let top = CompositeLayer::Bitmap(BitmapLayer {
        rgba: &top_rgba,
        width: 1,
        height: 1,
        left: 1,
        top: 0,
    });

    let mut out = Vec::new();
    let placement = composite_layers_into(&[base, top], &mut out);
    assert_eq!(
        placement,
        Some(CompositePlacement {
            width: 2,
            height: 1,
            left: 0,
            top: 0,
        })
    );
    assert_eq!(&out[0..4], &[255, 0, 0, 128]);
    assert_eq!(&out[4..8], &[0, 255, 0, 255]);
}
