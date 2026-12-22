//! 设置系统交互契约测试套件（Dead-Click 检测与 Zero-Rebound 零回弹验证）。
//!
//! 本模块同时供 `unbound-settings` 内部测试与下游宿主应用集成测试直接复用，
//! 用于在 CI 阶段硬拦截两类反复复发的设置交互退化：
//!
//! 1. **Dead-Click（死点击）**：下拉框或静态内置控件的选项键发生槽位碰撞、越界或缺失解码分支，
//!    导致点击后无法产生有效 [`SettingsEvent`]；
//! 2. **Zero-Rebound（零回弹）**：宿主在收到 [`SettingsEvent::BackgroundChanged`] 或
//!    [`SettingsEvent::BackdropChanged`] 后若手工逐字段投影漏掉新增字段，再将配置回写到
//!    [`SettingsStore`] 时会把刚选中的值静默弹回默认值。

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

/// 动态长度下拉选择框的显式白名单（仅允许选项数随运行期状态变化的下拉框处于 `BuiltinSelect` 之外）。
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

/// 校验全部 [`BuiltinSelect`] 静态下拉键与动态白名单的槽位严格互斥、可逆映射，
/// 且每个选项索引均可通过 [`BuiltinSelect::decode_option_key`] 唯一无碰撞反解（防 Dead-Click）。
///
/// # Panics
/// 当出现槽位碰撞、越界、反查失败或选项键映射歧义时立即 panic 并给出冲突详情。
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
        // 越界索引必须返回 None，避免误吞其他控件键。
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

/// 校验背景页全部静态下拉框在点击任意合法选项时均不出现 Dead-Click，
/// 且经过 `decode -> apply_event -> store` 往返后不会发生静默回弹（Zero-Rebound）。
///
/// # Panics
/// 当任一选项点击未能解码为有效 [`SettingsEvent`]，或应用后状态未发生预期更新时 panic。
pub fn assert_builtin_background_selects_no_dead_click_and_zero_rebound() {
    let registry = SettingsRegistry::with_default_modules();
    let mut store = SettingsStore::default();
    let mut view_state = SettingsViewState::default();

    // 1. 切换背景模式到 LiveMotion，验证不死点击且不回弹。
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

    // 2. 逐项点击全部实时动效预设，验证每一项都产生事件并保持选中。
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

    // 3. 在支持 3D 的预设下切换 2D / 3D 渲染维度。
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

    // 4. 在 Picture / SolidColor / Slideshow 三个支持来源切换的模式下逐一验证 BgSource。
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

    // 5. 逐项切换 BackdropPreference（Mica / Tabbed / Acrylic / None）。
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

/// 供下游宿主应用直接调用的 **Zero-Rebound（零回弹）契约门禁**。
///
/// 模拟完整的 `click/event -> host apply -> host sync_to_store -> re-read` 闭环，
/// 验证宿主在处理 [`SettingsEvent::BackgroundChanged`] 与 [`SettingsEvent::BackdropChanged`] 后，
/// 将配置回写到 [`SettingsStore`] 时不会静默丢弃 `live_motion`、`*_source`、`opacity`、`blur_strength`、
/// `scrim_strength` 等任何托管背景字段。
///
/// # Panics
/// 当任一事件在经过 `apply` + `sync_to_store` 后从 [`SettingsStore`] 读回的值与目标值不一致（发生回弹或丢字段）时 panic。
pub fn assert_host_background_zero_rebound<Host, Apply, SyncStore>(
    host: &mut Host,
    mut apply: Apply,
    mut sync_to_store: SyncStore,
) where
    Apply: FnMut(&mut Host, &SettingsEvent),
    SyncStore: FnMut(&mut Host, &mut SettingsStore),
{
    let mut store = SettingsStore::default();

    // 1. LiveMotion 模式 + 非默认预设 + 2D 维度 + 非默认速率/密度/不透明度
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

    // 2. Picture 模式 + FollowDesktop 来源 + 自定义模糊与薄纱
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

    // 3. BackdropPreference 切换往返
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
