use unbound_input::RotatedCursorKind;
use unbound_platform::{
    CustomCursorRegistry, DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE, QuantizedRotatedCursorCache,
    ROTATED_CURSOR_ANGLE_BUCKETS,
};

fn solid_cursor_rgba(tag: u8) -> Vec<u8> {
    let mut rgba = vec![0u8; 4 * 4 * 4];
    for chunk in rgba.chunks_exact_mut(4) {
        chunk.copy_from_slice(&[tag, 128, 255 - tag, 255]);
    }
    rgba
}

#[test]
fn custom_cursor_registry_preserves_pinned_slots_and_evicts_oldest_unpinned() {
    let mut reg = CustomCursorRegistry::with_capacity(3);

    let id_a = reg
        .register_pinned(&solid_cursor_rgba(10), 4, 4, 2, 2)
        .expect("register pinned a");
    let id_b = reg
        .register(&solid_cursor_rgba(20), 4, 4, 2, 2)
        .expect("register unpinned b");
    let id_c = reg
        .register(&solid_cursor_rgba(30), 4, 4, 2, 2)
        .expect("register unpinned c");

    assert!(reg.is_pinned(id_a));
    assert!(!reg.is_pinned(id_b));
    assert_eq!(reg.pinned_len(), 1);
    assert_eq!(reg.len(), 3);

    let id_d = reg
        .register(&solid_cursor_rgba(40), 4, 4, 2, 2)
        .expect("register d evicts oldest unpinned b");
    assert!(
        reg.lookup_bitmap(id_a).is_some(),
        "pinned id_a must survive"
    );
    assert!(
        reg.lookup_bitmap(id_b).is_none(),
        "oldest unpinned id_b must be evicted"
    );
    assert!(reg.lookup_bitmap(id_c).is_some(), "id_c must survive");
    assert!(reg.lookup_bitmap(id_d).is_some(), "id_d must be present");

    assert!(reg.pin(id_c));
    assert!(reg.pin(id_d));
    assert_eq!(reg.pinned_len(), 3);
    assert_eq!(reg.register(&solid_cursor_rgba(50), 4, 4, 2, 2), None);
    assert!(reg.lookup_bitmap(id_a).is_some());
    assert!(reg.lookup_bitmap(id_c).is_some());
    assert!(reg.lookup_bitmap(id_d).is_some());

    assert!(reg.unpin(id_a));
    assert!(!reg.is_pinned(id_a));
    let id_e = reg
        .register(&solid_cursor_rgba(60), 4, 4, 2, 2)
        .expect("unpinned id_a can now be evicted");
    assert!(reg.lookup_bitmap(id_a).is_none());
    assert!(reg.lookup_bitmap(id_e).is_some());
}

#[test]
fn quantized_rotated_cursor_cache_buckets_hotspot_distinct_bitmaps_and_dpr_rebuild() {
    assert_eq!(ROTATED_CURSOR_ANGLE_BUCKETS, 72);

    let mut reg = CustomCursorRegistry::new();
    let mut cache = QuantizedRotatedCursorCache::new(1.0);
    assert_eq!(cache.logical_size(), DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE);
    assert_eq!(cache.dpr_percent(), 100);
    assert_eq!(cache.pixel_size(), DEFAULT_ROTATED_CURSOR_LOGICAL_SIZE);

    let rot_0 = cache
        .rotate_cursor_in(&mut reg, 0.0, 1.0)
        .expect("rotate cursor 0 deg");
    let rot_359 = cache
        .rotate_cursor_in(&mut reg, 359.0, 1.0)
        .expect("rotate cursor 359 deg");
    assert_eq!(rot_0, rot_359, "0° and 359° must share the 0° 5-deg bucket");

    let rot_13 = cache
        .rotate_cursor_in(&mut reg, 13.0, 1.0)
        .expect("rotate cursor 13 deg -> 15 deg bucket");
    let rot_15 = cache
        .rotate_cursor_in(&mut reg, 15.0, 1.0)
        .expect("rotate cursor 15 deg");
    assert_eq!(
        rot_13, rot_15,
        "13° and 15° must share the 15° 5-deg bucket"
    );

    let rot_45 = cache
        .rotate_cursor_in(&mut reg, 45.0, 1.0)
        .expect("rotate cursor 45 deg");
    let rot_90 = cache
        .rotate_cursor_in(&mut reg, 90.0, 1.0)
        .expect("rotate cursor 90 deg");

    let bmp_0 = reg.lookup_bitmap(rot_0).expect("bitmap 0");
    let bmp_45 = reg.lookup_bitmap(rot_45).expect("bitmap 45");
    let bmp_90 = reg.lookup_bitmap(rot_90).expect("bitmap 90");

    for (label, bmp) in [("0°", &bmp_0), ("45°", &bmp_45), ("90°", &bmp_90)] {
        assert_eq!(bmp.width, 40);
        assert_eq!(bmp.height, 40);
        assert_eq!(
            bmp.hotspot_x,
            bmp.width / 2,
            "{label} hotspot_x must be centered"
        );
        assert_eq!(
            bmp.hotspot_y,
            bmp.height / 2,
            "{label} hotspot_y must be centered"
        );
        assert!(
            bmp.rgba.iter().any(|&b| b != 0),
            "{label} bitmap must not be all-zero"
        );
    }
    assert_ne!(bmp_0.rgba, bmp_45.rgba, "0° and 45° bitmaps must differ");
    assert_ne!(bmp_45.rgba, bmp_90.rgba, "45° and 90° bitmaps must differ");

    let res_0 = cache
        .get_or_insert_in(&mut reg, RotatedCursorKind::Resize, 0.0, 1.0)
        .expect("resize 0 deg");
    let res_45 = cache
        .get_or_insert_in(&mut reg, RotatedCursorKind::Resize, 45.0, 1.0)
        .expect("resize 45 deg");
    let res_bmp_0 = reg.lookup_bitmap(res_0).expect("resize bitmap 0");
    let res_bmp_45 = reg.lookup_bitmap(res_45).expect("resize bitmap 45");
    assert!(res_bmp_0.rgba.iter().any(|&b| b != 0));
    assert_ne!(res_bmp_0.rgba, res_bmp_45.rgba);

    let rebuilt_rot_0 = cache
        .rotate_cursor_in(&mut reg, 0.0, 2.0)
        .expect("rebuild rotate 0 deg at 2.0x DPR");
    assert_eq!(cache.dpr_percent(), 200);
    assert_eq!(cache.pixel_size(), 80);
    assert!(
        reg.lookup_bitmap(rot_0).is_none(),
        "old 1.0x DPR cursor slot must be unregistered after DPR change"
    );
    assert!(
        reg.lookup_bitmap(rot_45).is_none(),
        "all old 1.0x DPR buckets must be invalidated after DPR change"
    );
    let rebuilt_bmp = reg
        .lookup_bitmap(rebuilt_rot_0)
        .expect("rebuilt 2.0x bitmap");
    assert_eq!(rebuilt_bmp.width, 80);
    assert_eq!(rebuilt_bmp.height, 80);
    assert_eq!(rebuilt_bmp.hotspot_x, 40);
    assert_eq!(rebuilt_bmp.hotspot_y, 40);
}
