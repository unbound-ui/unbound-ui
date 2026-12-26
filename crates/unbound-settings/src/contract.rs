use std::collections::BTreeMap;

use unbound_app::settings::select_option_key;
use unbound_settings_core::SettingsStore;
use unbound_theme::{
    BackgroundMode, BackgroundSettings, BackgroundSource, LIVE_MOTION_PRESET_IDS,
    LiveMotionDimension,
};

use crate::event::{SettingsEvent, SettingsViewState, apply_event};
use crate::module::SettingsRegistry;
use crate::state::{
    BackdropPreference, store_backdrop_preference, store_background_settings,
    store_set_background_settings,
};
use crate::view::{
    BuiltinSelect, SETTINGS_SELECT_DOWNLOAD_THREADS_KEY, SETTINGS_SELECT_LOCALE_KEY,
    SETTINGS_SELECT_MIRROR_PRESET_KEY, SettingsActionDecoder,
};

pub const DYNAMIC_SELECT_WHITELIST: [(&str, u64); 3] = [
    ("SETTINGS_SELECT_LOCALE_KEY", SETTINGS_SELECT_LOCALE_KEY),
    (
        "SETTINGS_SELECT_MIRROR_PRESET_KEY",
        SETTINGS_SELECT_MIRROR_PRESET_KEY,
    ),
    (
        "SETTINGS_SELECT_DOWNLOAD_THREADS_KEY",
        SETTINGS_SELECT_DOWNLOAD_THREADS_KEY,
    ),
];

pub fn assert_builtin_selects_unique_and_decodable() {
    let mut seen_keys: BTreeMap<u64, String> = BTreeMap::new();
    for &select in BuiltinSelect::ALL {
        let key = select.action_key();
        let name = format!("BuiltinSelect::{select:?}");
        if let Some(prev) = seen_keys.insert(key, name.clone()) {
            panic!("BuiltinSelect action key collision: {prev} vs {name} (key={key:#x})");
        }
        assert_eq!(
            BuiltinSelect::from_action_key(key),
            Some(select),
            "BuiltinSelect::from_action_key failed roundtrip for {name}"
        );
        let count = select.option_count();
        assert!(
            count > 0,
            "BuiltinSelect::{select:?} must declare at least 1 option"
        );
        for idx in 0..count {
            let opt_key = select_option_key(key, idx);
            let decoded = BuiltinSelect::decode_option_key(opt_key);
            assert_eq!(
                decoded,
                Some((select, idx)),
                "Dead-Click risk: option {idx} of {name} decoded to {decoded:?} instead of Some(({select:?}, {idx}))"
            );
        }
        let oob_key = select_option_key(key, count);
        assert_eq!(
            select.decode_option_index(oob_key),
            None,
            "BuiltinSelect::{select:?} out-of-bounds option {count} must not decode"
        );
    }

    for (name, key) in DYNAMIC_SELECT_WHITELIST {
        if let Some(prev) = seen_keys.insert(key, name.to_owned()) {
            panic!("Dynamic select whitelist collides with {prev}: {name} (key={key:#x})");
        }
        assert_eq!(
            BuiltinSelect::from_action_key(key),
            None,
            "Dynamic select {name} must not collide with BuiltinSelect::from_action_key"
        );
    }
}

pub fn assert_builtin_background_selects_no_dead_click_and_zero_rebound() {
    let registry = SettingsRegistry::with_default_modules();
    let mut store = SettingsStore::default();
    let mut view_state = SettingsViewState::default();

    let ev_mode = SettingsActionDecoder::decode(
        select_option_key(BuiltinSelect::BgMode.action_key(), 4),
        &store,
        &mut view_state,
        &registry,
    )
    .expect("Dead-Click: BgMode::LiveMotion option must produce SettingsEvent");
    apply_event(&mut store, &mut view_state, &ev_mode);
    assert_eq!(
        store_background_settings(&store).mode,
        BackgroundMode::LiveMotion,
        "Zero-Rebound violated for BgMode::LiveMotion"
    );

    for (idx, &expected_preset) in LIVE_MOTION_PRESET_IDS.iter().enumerate() {
        let ev = SettingsActionDecoder::decode(
            select_option_key(BuiltinSelect::BgLiveMotionPreset.action_key(), idx),
            &store,
            &mut view_state,
            &registry,
        )
        .unwrap_or_else(|| {
            panic!("Dead-Click: BgLiveMotionPreset idx={idx} ({expected_preset}) returned None")
        });
        apply_event(&mut store, &mut view_state, &ev);
        assert_eq!(
            store_background_settings(&store).live_motion.preset_id,
            expected_preset,
            "Zero-Rebound violated for BgLiveMotionPreset idx={idx}"
        );
    }

    let ev_preset_3d = SettingsActionDecoder::decode(
        select_option_key(BuiltinSelect::BgLiveMotionPreset.action_key(), 0),
        &store,
        &mut view_state,
        &registry,
    )
    .expect("Dead-Click: vector_field preset");
    apply_event(&mut store, &mut view_state, &ev_preset_3d);

    let ev_2d = SettingsActionDecoder::decode(
        select_option_key(BuiltinSelect::BgLiveMotionDimension.action_key(), 0),
        &store,
        &mut view_state,
        &registry,
    )
    .expect("Dead-Click: BgLiveMotionDimension Dim2D");
    apply_event(&mut store, &mut view_state, &ev_2d);
    assert_eq!(
        store_background_settings(&store).live_motion.dimension,
        LiveMotionDimension::Dim2D,
        "Zero-Rebound violated for BgLiveMotionDimension::Dim2D"
    );

    let ev_3d = SettingsActionDecoder::decode(
        select_option_key(BuiltinSelect::BgLiveMotionDimension.action_key(), 1),
        &store,
        &mut view_state,
        &registry,
    )
    .expect("Dead-Click: BgLiveMotionDimension Dim3D");
    apply_event(&mut store, &mut view_state, &ev_3d);
    assert_eq!(
        store_background_settings(&store).live_motion.dimension,
        LiveMotionDimension::Dim3D,
        "Zero-Rebound violated for BgLiveMotionDimension::Dim3D"
    );

    for mode in [
        BackgroundMode::Picture,
        BackgroundMode::SolidColor,
        BackgroundMode::Slideshow,
    ] {
        let mut bg = store_background_settings(&store);
        bg.mode = mode;
        bg.picture_source = BackgroundSource::Custom;
        bg.solid_color_source = BackgroundSource::Custom;
        bg.slideshow_source = BackgroundSource::Custom;
        store_set_background_settings(&mut store, &bg);

        for (idx, expected_source) in [
            (0, BackgroundSource::FollowDesktop),
            (1, BackgroundSource::Custom),
        ] {
            let ev = SettingsActionDecoder::decode(
                select_option_key(BuiltinSelect::BgSource.action_key(), idx),
                &store,
                &mut view_state,
                &registry,
            )
            .unwrap_or_else(|| {
                panic!("Dead-Click: BgSource mode={mode:?} idx={idx} returned None")
            });
            apply_event(&mut store, &mut view_state, &ev);
            assert_eq!(
                store_background_settings(&store).effective_source(),
                Some(expected_source),
                "Zero-Rebound violated for BgSource mode={mode:?} idx={idx}"
            );
        }
    }

    for (idx, expected_pref) in [
        (0, BackdropPreference::Mica),
        (1, BackdropPreference::Tabbed),
        (2, BackdropPreference::Acrylic),
        (3, BackdropPreference::None),
    ] {
        let ev = SettingsActionDecoder::decode(
            select_option_key(BuiltinSelect::Backdrop.action_key(), idx),
            &store,
            &mut view_state,
            &registry,
        )
        .unwrap_or_else(|| panic!("Dead-Click: Backdrop idx={idx} returned None"));
        apply_event(&mut store, &mut view_state, &ev);
        assert_eq!(
            store_backdrop_preference(&store),
            expected_pref,
            "Zero-Rebound violated for Backdrop idx={idx}"
        );
    }
}

pub fn assert_host_background_zero_rebound<Host, Apply, SyncStore>(
    host: &mut Host,
    mut apply: Apply,
    mut sync_to_store: SyncStore,
) where
    Apply: FnMut(&mut Host, &SettingsEvent),
    SyncStore: FnMut(&mut Host, &mut SettingsStore),
{
    let mut store = SettingsStore::default();

    let lm_bg = BackgroundSettings {
        mode: BackgroundMode::LiveMotion,
        opacity: 0.68,
        live_motion: unbound_theme::LiveMotionSettings {
            preset_id: LIVE_MOTION_PRESET_IDS[1].to_owned(),
            dimension: LiveMotionDimension::Dim2D,
            rotate_3d: false,
            sync_accent_color: false,
            custom_color_rgb: Some(0x33_88FF),
            speed: 1.75,
            density: 2.0,
            slow_when_unfocused: false,
        },
        ..BackgroundSettings::default()
    };

    apply(host, &SettingsEvent::BackgroundChanged(lm_bg.clone()));
    sync_to_store(host, &mut store);
    let synced_lm = store_background_settings(&store);
    assert_eq!(
        synced_lm.mode,
        BackgroundMode::LiveMotion,
        "Zero-Rebound violated: BackgroundMode::LiveMotion rebounded after host sync"
    );
    assert_eq!(
        synced_lm.live_motion, lm_bg.live_motion,
        "Zero-Rebound violated: live_motion fields were silently dropped or reset during host sync"
    );
    assert!(
        (synced_lm.opacity - lm_bg.opacity).abs() < 1e-4,
        "Zero-Rebound violated: opacity rebounded from {} to {}",
        lm_bg.opacity,
        synced_lm.opacity
    );

    let mut pic_bg = lm_bg.clone();
    pic_bg.mode = BackgroundMode::Picture;
    pic_bg.picture_source = BackgroundSource::FollowDesktop;
    pic_bg.solid_color_source = BackgroundSource::FollowDesktop;
    pic_bg.slideshow_source = BackgroundSource::FollowDesktop;
    pic_bg.blur_strength = 0.35;
    pic_bg.scrim_strength = 0.42;

    apply(host, &SettingsEvent::BackgroundChanged(pic_bg.clone()));
    sync_to_store(host, &mut store);
    let synced_pic = store_background_settings(&store);
    assert_eq!(
        synced_pic.picture_source,
        BackgroundSource::FollowDesktop,
        "Zero-Rebound violated: picture_source rebounded after host sync"
    );
    assert_eq!(
        synced_pic.solid_color_source,
        BackgroundSource::FollowDesktop,
        "Zero-Rebound violated: solid_color_source rebounded after host sync"
    );
    assert_eq!(
        synced_pic.slideshow_source,
        BackgroundSource::FollowDesktop,
        "Zero-Rebound violated: slideshow_source rebounded after host sync"
    );
    assert!(
        (synced_pic.blur_strength - pic_bg.blur_strength).abs() < 1e-4,
        "Zero-Rebound violated: blur_strength rebounded from {} to {}",
        pic_bg.blur_strength,
        synced_pic.blur_strength
    );
    assert!(
        (synced_pic.scrim_strength - pic_bg.scrim_strength).abs() < 1e-4,
        "Zero-Rebound violated: scrim_strength rebounded from {} to {}",
        pic_bg.scrim_strength,
        synced_pic.scrim_strength
    );
    assert_eq!(
        synced_pic.live_motion, lm_bg.live_motion,
        "Zero-Rebound violated: switching to Picture must not erase persisted live_motion settings"
    );

    for expected in [
        BackdropPreference::Mica,
        BackdropPreference::Tabbed,
        BackdropPreference::Acrylic,
        BackdropPreference::None,
    ] {
        apply(host, &SettingsEvent::BackdropChanged(expected));
        sync_to_store(host, &mut store);
        assert_eq!(
            store_backdrop_preference(&store),
            expected,
            "Zero-Rebound violated: BackdropPreference::{expected:?} rebounded after host sync"
        );
    }
}
