//! Win32 OLE 拖拽效果协商、全真值表策略回归、单轨入站上下文与 Windows STA COM `NativeOleDropTarget` 集成测试。
//!
//! 严格围绕公开导出验证外部可观测契约：
//! - [`unbound_platform::negotiate_ole_effect_mask`] 与 [`unbound_platform::modifiers_from_ole_key_state`]；
//! - [`unbound_platform::negotiate_drop_effect`] 与 [`unbound_platform::effective_allowed_drop_effects`] 全真值表；
//! - `%TEMP%` 词法安全护栏、单轨 [`unbound_platform::InboundDragEvent`] 上下文保真与去重；
//! - Windows 真实 STA COM 进程内 `IDataObject` 直驱 `NativeOleDropTarget::{DragEnter, DragOver, DragLeave, Drop}`。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use unbound_platform::ole_drag::{
    DROPEFFECT_COPY_MASK, DROPEFFECT_LINK_MASK, DROPEFFECT_MOVE_MASK, DROPEFFECT_NONE_MASK,
};
use unbound_platform::{
    DropEffect, DropEffectMask, ExternalDragContext, ExternalDropPolicy, InboundDragEvent,
    InboundDragPhase, MK_RBUTTON_BIT, Modifiers, PlatformDragPayload,
    PlatformVirtualFileDescriptor, TargetDropCapabilities, clear_inbound_drop_negotiator,
    effective_allowed_drop_effects, is_any_path_in_temp_dir, is_path_in_temp_dir,
    is_path_under_dir_lexical, lookup_inbound_drop_negotiator, modifiers_from_ole_key_state,
    negotiate_drop_effect, negotiate_ole_effect_mask, register_inbound_drop_negotiator,
    should_dedup_drag_hover,
};

const MK_LBUTTON_BIT: u32 = 0x0001;
const MK_SHIFT_BIT: u32 = 0x0004;
const MK_CONTROL_BIT: u32 = 0x0008;
const MK_MBUTTON_BIT: u32 = 0x0010;
const MK_ALT_BIT: u32 = 0x0020;
const DROPEFFECT_SCROLL_BIT: u32 = 0x8000_0000;

/// 根据独立外部规格表计算预期协商结果（不复用被测实现逻辑）。
fn expected_effect_from_spec(allowed_subset: u32, key_state: u32) -> u32 {
    let has_copy = (allowed_subset & DROPEFFECT_COPY_MASK) != 0;
    let has_move = (allowed_subset & DROPEFFECT_MOVE_MASK) != 0;
    let has_link = (allowed_subset & DROPEFFECT_LINK_MASK) != 0;

    let ctrl = (key_state & MK_CONTROL_BIT) != 0;
    let shift = (key_state & MK_SHIFT_BIT) != 0;
    let alt = (key_state & MK_ALT_BIT) != 0;

    let preference: [u32; 3] = match (ctrl, shift, alt) {
        // Alt 或 Ctrl+Shift 优先 Link；若同时按 Ctrl+Alt（无 Shift）且不支持 Link，次选 Copy。
        (true, false, true) => [
            DROPEFFECT_LINK_MASK,
            DROPEFFECT_COPY_MASK,
            DROPEFFECT_MOVE_MASK,
        ],
        (_, _, true) | (true, true, false) => [
            DROPEFFECT_LINK_MASK,
            DROPEFFECT_MOVE_MASK,
            DROPEFFECT_COPY_MASK,
        ],
        // 仅 Ctrl 优先 Copy，不支持时回退 Move -> Link。
        (true, false, false) => [
            DROPEFFECT_COPY_MASK,
            DROPEFFECT_MOVE_MASK,
            DROPEFFECT_LINK_MASK,
        ],
        // 无修饰键或仅 Shift：尊重默认 Move -> Copy -> Link。
        (false, _, false) => [
            DROPEFFECT_MOVE_MASK,
            DROPEFFECT_COPY_MASK,
            DROPEFFECT_LINK_MASK,
        ],
    };

    for candidate in preference {
        let allowed = match candidate {
            DROPEFFECT_COPY_MASK => has_copy,
            DROPEFFECT_MOVE_MASK => has_move,
            DROPEFFECT_LINK_MASK => has_link,
            _ => false,
        };
        if allowed {
            return candidate;
        }
    }
    DROPEFFECT_NONE_MASK
}

/// 独立外部 Shell 协议真值表预言机，用于全组合穷举校验 `negotiate_drop_effect`。
fn shell_spec_oracle(
    ctx: &ExternalDragContext,
    target_caps: TargetDropCapabilities,
    policy: ExternalDropPolicy,
) -> DropEffect {
    let mut eff_bits = ctx.allowed_effects.bits() & target_caps.allowed_effects.bits() & 0b111;
    if ctx.is_virtual_files {
        eff_bits &= 0b001; // 仅保留 COPY
    }
    if eff_bits == 0 {
        return DropEffect::None;
    }
    let has = |e: DropEffect| -> bool {
        match e {
            DropEffect::Copy => (eff_bits & 0b001) != 0,
            DropEffect::Move => (eff_bits & 0b010) != 0,
            DropEffect::Link => (eff_bits & 0b100) != 0,
            DropEffect::None => false,
        }
    };

    if !ctx.is_right_drag {
        let explicit = if ctx.modifiers.alt || (ctx.modifiers.control && ctx.modifiers.shift) {
            Some(DropEffect::Link)
        } else if ctx.modifiers.control {
            Some(DropEffect::Copy)
        } else if ctx.modifiers.shift {
            Some(DropEffect::Move)
        } else {
            None
        };
        if let Some(req) = explicit {
            return if has(req) { req } else { DropEffect::None };
        }
    }

    if eff_bits.count_ones() == 1 {
        return match eff_bits {
            0b001 => DropEffect::Copy,
            0b010 => DropEffect::Move,
            0b100 => DropEffect::Link,
            _ => DropEffect::None,
        };
    }
    if let Some(pref) = ctx.preferred_effect
        && has(pref)
    {
        return pref;
    }
    if ctx.is_from_temp_dir && has(DropEffect::Copy) {
        return DropEffect::Copy;
    }
    match policy {
        ExternalDropPolicy::AlwaysCopy => {
            if has(DropEffect::Copy) {
                return DropEffect::Copy;
            }
        }
        ExternalDropPolicy::FollowSystem => {
            if target_caps.same_volume && has(DropEffect::Move) {
                return DropEffect::Move;
            }
            if has(DropEffect::Copy) {
                return DropEffect::Copy;
            }
        }
    }
    if has(DropEffect::Copy) {
        DropEffect::Copy
    } else if has(DropEffect::Move) {
        DropEffect::Move
    } else {
        DropEffect::Link
    }
}

#[test]
fn ole_negotiation_full_64_state_matrix_matches_desktop_spec() {
    let all_subsets = [
        DROPEFFECT_NONE_MASK,
        DROPEFFECT_COPY_MASK,
        DROPEFFECT_MOVE_MASK,
        DROPEFFECT_LINK_MASK,
        DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK,
        DROPEFFECT_COPY_MASK | DROPEFFECT_LINK_MASK,
        DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK,
        DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK,
    ];
    let all_modifier_combos = [
        0,
        MK_SHIFT_BIT,
        MK_CONTROL_BIT,
        MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT,
        MK_CONTROL_BIT | MK_ALT_BIT,
        MK_SHIFT_BIT | MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT | MK_ALT_BIT,
    ];

    for allowed in all_subsets {
        for mods in all_modifier_combos {
            let expected = expected_effect_from_spec(allowed, mods);
            let actual = negotiate_ole_effect_mask(allowed, mods, true);
            assert_eq!(
                actual, expected,
                "mismatch for allowed=0x{allowed:x}, key_state=0x{mods:x}"
            );
            // 结果必须是单一标准效果位或 NONE，且必定是 allowed 的子集。
            assert!(actual.count_ones() <= 1);
            assert_eq!(actual & !allowed, 0);
        }
    }
}

#[test]
fn ole_negotiation_no_modifier_and_mouse_buttons_prefer_move_over_copy() {
    let all = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK;
    let copy_and_move = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK;

    for mouse_bits in [
        0,
        MK_LBUTTON_BIT,
        MK_RBUTTON_BIT,
        MK_MBUTTON_BIT,
        MK_LBUTTON_BIT | MK_RBUTTON_BIT | MK_MBUTTON_BIT,
    ] {
        assert_eq!(
            negotiate_ole_effect_mask(all, mouse_bits, true),
            DROPEFFECT_MOVE_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(copy_and_move, mouse_bits, true),
            DROPEFFECT_MOVE_MASK
        );
        assert_eq!(
            modifiers_from_ole_key_state(mouse_bits, false),
            Modifiers::default()
        );
    }
}

#[test]
fn ole_negotiation_copy_only_and_link_only_fallbacks_hold_across_all_modifiers() {
    let modifier_cases = [
        0,
        MK_CONTROL_BIT,
        MK_SHIFT_BIT,
        MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT,
        MK_CONTROL_BIT | MK_ALT_BIT,
        MK_SHIFT_BIT | MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT | MK_ALT_BIT,
    ];

    for mods in modifier_cases {
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_COPY_MASK, mods, true),
            DROPEFFECT_COPY_MASK
        );
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_LINK_MASK, mods, true),
            DROPEFFECT_LINK_MASK
        );
        let copy_or_link = DROPEFFECT_COPY_MASK | DROPEFFECT_LINK_MASK;
        let expected_cl = if (mods & MK_ALT_BIT) != 0
            || ((mods & MK_CONTROL_BIT) != 0 && (mods & MK_SHIFT_BIT) != 0)
        {
            DROPEFFECT_LINK_MASK
        } else {
            DROPEFFECT_COPY_MASK
        };
        assert_eq!(
            negotiate_ole_effect_mask(copy_or_link, mods, true),
            expected_cl
        );
    }
}

#[test]
fn ole_negotiation_empty_payload_always_returns_none() {
    let masks = [
        DROPEFFECT_NONE_MASK,
        DROPEFFECT_COPY_MASK,
        DROPEFFECT_MOVE_MASK,
        DROPEFFECT_LINK_MASK,
        DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK,
        u32::MAX,
    ];
    let key_states = [
        0,
        MK_LBUTTON_BIT,
        MK_SHIFT_BIT,
        MK_CONTROL_BIT,
        MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT,
        u32::MAX,
    ];

    for mask in masks {
        for keys in key_states {
            assert_eq!(
                negotiate_ole_effect_mask(mask, keys, false),
                DROPEFFECT_NONE_MASK
            );
        }
    }
}

#[test]
fn ole_negotiation_strips_high_non_standard_bits_and_scroll_mask() {
    let standard_valid_mask = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK;
    let non_standard_noise = [
        DROPEFFECT_SCROLL_BIT,
        0x0000_0008,
        0x00FF_FF00,
        !standard_valid_mask,
    ];
    let key_states = [
        0,
        MK_CONTROL_BIT,
        MK_SHIFT_BIT,
        MK_ALT_BIT,
        MK_CONTROL_BIT | MK_SHIFT_BIT,
    ];

    for noise in non_standard_noise {
        for keys in key_states {
            assert_eq!(
                negotiate_ole_effect_mask(noise, keys, true),
                DROPEFFECT_NONE_MASK
            );

            for subset in 0..=standard_valid_mask {
                let clean = negotiate_ole_effect_mask(subset, keys, true);
                let noisy = negotiate_ole_effect_mask(subset | noise, keys, true);
                assert_eq!(noisy, clean);
                assert_eq!(noisy & !standard_valid_mask, 0);
            }
        }
    }
}

#[test]
fn modifiers_from_ole_key_state_decodes_all_flags_and_meta_orthogonally() {
    let all_bits = MK_SHIFT_BIT | MK_CONTROL_BIT | MK_ALT_BIT | MK_LBUTTON_BIT | 0xFFFF_0000;
    assert_eq!(
        modifiers_from_ole_key_state(all_bits, true),
        Modifiers {
            shift: true,
            control: true,
            alt: true,
            meta: true,
        }
    );
    assert_eq!(
        modifiers_from_ole_key_state(MK_CONTROL_BIT | MK_ALT_BIT, false),
        Modifiers {
            shift: false,
            control: true,
            alt: true,
            meta: false,
        }
    );
}

#[test]
fn negotiate_drop_effect_exhaustive_shell_truth_table() {
    let copy_link = DropEffectMask::COPY | DropEffectMask::LINK;
    let same_vol = TargetDropCapabilities::writable_folder(true);
    let cross_vol = TargetDropCapabilities::writable_folder(false);
    let copy_only = TargetDropCapabilities::copy_only();
    let forbidden = TargetDropCapabilities::none();

    let shift_only = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let ctrl_only = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    let alt_only = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Modifiers::default()
    };

    // 1. COPY | LINK 只读/受管库源：即便同卷也绝不允许 MOVE，按 Shift 严格返回 None。
    let cl_base = ExternalDragContext {
        allowed_effects: copy_link,
        ..ExternalDragContext::default()
    };
    assert_eq!(
        negotiate_drop_effect(&cl_base, same_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: shift_only,
                ..cl_base.clone()
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::None
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: alt_only,
                ..cl_base.clone()
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::Link
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: ctrl_shift,
                ..cl_base.clone()
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::Link
    );

    // 2. COPY | MOVE | LINK 文件系统源：FollowSystem 同卷 Move / 跨卷 Copy，AlwaysCopy 同卷 Copy + Shift Move。
    let cml_base = ExternalDragContext {
        allowed_effects: DropEffectMask::ALL,
        ..ExternalDragContext::default()
    };
    assert_eq!(
        negotiate_drop_effect(&cml_base, same_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Move
    );
    assert_eq!(
        negotiate_drop_effect(&cml_base, cross_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(&cml_base, same_vol, ExternalDropPolicy::AlwaysCopy),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: shift_only,
                ..cml_base.clone()
            },
            same_vol,
            ExternalDropPolicy::AlwaysCopy
        ),
        DropEffect::Move
    );

    // 3. 虚拟文件强制收敛为仅 COPY（即使源宣称 ALL 且 preferred_effect=Move 且同卷）。
    let vf_ctx = ExternalDragContext {
        allowed_effects: DropEffectMask::ALL,
        preferred_effect: Some(DropEffect::Move),
        is_virtual_files: true,
        ..ExternalDragContext::default()
    };
    assert_eq!(
        effective_allowed_drop_effects(&vf_ctx, same_vol),
        DropEffectMask::COPY
    );
    assert_eq!(
        negotiate_drop_effect(&vf_ctx, same_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: shift_only,
                ..vf_ctx.clone()
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::None
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: alt_only,
                ..vf_ctx.clone()
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::None
    );

    // 4. %TEMP% 通用安全护栏：FollowSystem 同卷默认降级 Copy，显式 Shift 仍允许 Move。
    let temp_ctx = ExternalDragContext {
        allowed_effects: DropEffectMask::ALL,
        is_from_temp_dir: true,
        ..ExternalDragContext::default()
    };
    assert_eq!(
        negotiate_drop_effect(&temp_ctx, same_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(
            &ExternalDragContext {
                modifiers: shift_only,
                ..temp_ctx
            },
            same_vol,
            ExternalDropPolicy::FollowSystem
        ),
        DropEffect::Move
    );

    // 5. 右键拖拽：只要交集非空绝不返回 None（即便按住被禁修饰键），交集直接提供右键菜单裁剪子集。
    let rdrag_cl_shift = ExternalDragContext {
        allowed_effects: copy_link,
        modifiers: shift_only,
        is_right_drag: true,
        ..ExternalDragContext::default()
    };
    assert_eq!(
        effective_allowed_drop_effects(&rdrag_cl_shift, same_vol),
        copy_link
    );
    assert_eq!(
        negotiate_drop_effect(&rdrag_cl_shift, same_vol, ExternalDropPolicy::FollowSystem),
        DropEffect::Copy
    );
    assert_eq!(
        negotiate_drop_effect(&rdrag_cl_shift, forbidden, ExternalDropPolicy::FollowSystem),
        DropEffect::None
    );

    // 6. 全状态穷举交叉验证（独立真值表预言机覆盖 8×4×5×2×2×2×4×2 = 10,240 种组合）。
    let target_caps_list = [forbidden, copy_only, same_vol, cross_vol];
    let modifiers_list = [
        Modifiers::default(),
        ctrl_only,
        shift_only,
        alt_only,
        ctrl_shift,
    ];
    let preferred_list = [
        None,
        Some(DropEffect::Copy),
        Some(DropEffect::Move),
        Some(DropEffect::Link),
    ];
    let policies = [
        ExternalDropPolicy::FollowSystem,
        ExternalDropPolicy::AlwaysCopy,
    ];

    for raw_allowed in 0u8..8u8 {
        let allowed_effects = DropEffectMask::from_bits_truncate(raw_allowed);
        for &target_caps in &target_caps_list {
            for &modifiers in &modifiers_list {
                for is_right_drag in [false, true] {
                    for is_virtual_files in [false, true] {
                        for is_from_temp_dir in [false, true] {
                            for &preferred_effect in &preferred_list {
                                for &policy in &policies {
                                    let ctx = ExternalDragContext {
                                        allowed_effects,
                                        preferred_effect,
                                        modifiers,
                                        is_right_drag,
                                        is_virtual_files,
                                        is_from_temp_dir,
                                    };
                                    let expected = shell_spec_oracle(&ctx, target_caps, policy);
                                    let actual = negotiate_drop_effect(&ctx, target_caps, policy);
                                    assert_eq!(
                                        actual, expected,
                                        "truth table mismatch for ctx={ctx:?}, caps={target_caps:?}, policy={policy:?}"
                                    );
                                    let eff_mask =
                                        effective_allowed_drop_effects(&ctx, target_caps);
                                    if actual != DropEffect::None {
                                        assert!(eff_mask.contains_effect(actual));
                                    }
                                    if is_right_drag {
                                        assert_eq!(actual == DropEffect::None, eff_mask.is_empty());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn temp_dir_guardrail_and_single_track_inbound_event_context_preservation() {
    // 词法边界匹配：防止 `/tmp2` 误命中 `/tmp`，并正确剥离 `\\?\` 扩展前缀。
    assert!(is_path_under_dir_lexical(
        Path::new("/tmp/extract/a.png"),
        Path::new("/tmp")
    ));
    assert!(!is_path_under_dir_lexical(
        Path::new("/tmp2/extract/a.png"),
        Path::new("/tmp")
    ));
    assert!(is_path_under_dir_lexical(
        Path::new(r"\\?\C:\Temp\sub\file.txt"),
        Path::new(r"C:\Temp\")
    ));

    let sys_temp_file = std::env::temp_dir().join("unbound-guardrail-probe.txt");
    assert!(is_path_in_temp_dir(&sys_temp_file));
    assert!(is_any_path_in_temp_dir(&[
        PathBuf::from("/nonexistent-regular/a.txt"),
        sys_temp_file.clone(),
    ]));

    // 单轨 InboundDragEvent 完整上下文保真与 ExternalDragContext 投影。
    let mods = Modifiers {
        control: true,
        shift: false,
        alt: true,
        meta: false,
    };
    let ev = InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((123.5, 456.25)),
        modifiers: mods,
        allowed_effects: DropEffectMask::COPY | DropEffectMask::LINK,
        preferred_effect: Some(DropEffect::Link),
        is_right_drag: true,
        negotiated_effect: DropEffect::Link,
        payload: PlatformDragPayload {
            files: Vec::new(),
            virtual_files: vec![PlatformVirtualFileDescriptor {
                file_name: "archive/doc.txt".to_string(),
                is_directory: false,
                file_size: Some(42),
                mime: None,
            }],
            image: None,
            text: None,
            url: None,
        },
        virtual_file_drop: None,
        virtual_files_rejected_reason: None,
    };
    assert!(!ev.is_drop());
    let proj = ev.to_external_drag_context();
    assert_eq!(
        proj.allowed_effects,
        DropEffectMask::COPY | DropEffectMask::LINK
    );
    assert_eq!(proj.preferred_effect, Some(DropEffect::Link));
    assert_eq!(proj.modifiers, mods);
    assert!(proj.is_right_drag);
    assert!(proj.is_virtual_files);
    assert!(!proj.is_from_temp_dir);

    let leave = InboundDragEvent::leave();
    assert_eq!(leave.phase, InboundDragPhase::Leave);
    assert!(!leave.is_drop());

    // Hover 节流去重边界。
    assert!(should_dedup_drag_hover(
        Some((Some((10.0, 20.0)), mods)),
        Some((10.2, 20.1)),
        mods
    ));
    assert!(!should_dedup_drag_hover(
        Some((Some((10.0, 20.0)), mods)),
        Some((10.3, 20.0)),
        mods
    ));
    assert!(!should_dedup_drag_hover(
        Some((Some((10.0, 20.0)), mods)),
        Some((10.0, 20.0)),
        Modifiers::default()
    ));

    // O(1) 同步协商器注册表生命周期。
    let fake_hwnd: isize = 0x7FFF_1731;
    clear_inbound_drop_negotiator(fake_hwnd);
    assert!(lookup_inbound_drop_negotiator(fake_hwnd).is_none());
    register_inbound_drop_negotiator(
        fake_hwnd,
        Some(Arc::new(|_pos, ctx, _payload| {
            negotiate_drop_effect(
                ctx,
                TargetDropCapabilities::writable_folder(true),
                ExternalDropPolicy::FollowSystem,
            )
        })),
    );
    let neg = lookup_inbound_drop_negotiator(fake_hwnd).expect("registered negotiator");
    assert_eq!(neg(ev.pos, &proj, &ev.payload), DropEffect::Copy);
    clear_inbound_drop_negotiator(fake_hwnd);
    assert!(lookup_inbound_drop_negotiator(fake_hwnd).is_none());
}

#[cfg(target_os = "windows")]
mod win32_sta_com_drop_target {
    use core::ffi::c_void;
    use core::mem::ManuallyDrop;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::Duration;

    use unbound_platform::ole_drag::{
        DROPEFFECT_COPY_MASK, DROPEFFECT_LINK_MASK, DROPEFFECT_MOVE_MASK, DROPEFFECT_NONE_MASK,
    };
    use unbound_platform::{
        CF_HDROP_FORMAT, CFSTR_FILECONTENTS_NAME, CFSTR_FILEDESCRIPTORW_NAME,
        CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME, CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME,
        CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME, DropEffect, DropEffectMask, ExternalDropPolicy,
        FD_FILESIZE, FD_UNICODE, InboundDragEvent, InboundDragPhase, MK_RBUTTON_BIT,
        TargetDropCapabilities, build_canonical_cf_hdrop_payload, create_inbound_ole_drop_target,
        negotiate_drop_effect,
    };
    use windows::Win32::Foundation::{
        DATA_S_SAMEFORMATETC, DV_E_FORMATETC, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY, GlobalFree,
        HGLOBAL, OLE_E_ADVISENOTSUPPORTED, POINTL, S_FALSE, S_OK,
    };
    use windows::Win32::System::Com::{
        DVASPECT_CONTENT, FORMATETC, IAdviseSink, IBindCtx, IDataObject, IDataObject_Impl,
        IEnumFORMATETC, IEnumSTATDATA, ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE,
        STATFLAG, STATSTG, STGC, STGMEDIUM, STGMEDIUM_0, STREAM_SEEK, TYMED_HGLOBAL, TYMED_ISTREAM,
    };
    use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
    use windows::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
    };
    use windows::Win32::System::Ole::{
        DROPEFFECT, OleInitialize, OleUninitialize, ReleaseStgMedium,
    };
    use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows::Win32::UI::Shell::{IDataObjectAsyncCapability, IDataObjectAsyncCapability_Impl};
    use windows::core::{BOOL, Error, HRESULT, PCWSTR, Ref, implement};

    use super::{MK_ALT_BIT, MK_CONTROL_BIT, MK_SHIFT_BIT};

    fn register_cf(name: &str) -> u16 {
        let wide: Vec<u16> = name.encode_utf16().chain(core::iter::once(0)).collect();
        unsafe { RegisterClipboardFormatW(PCWSTR(wide.as_ptr())) as u16 }
    }

    fn alloc_hglobal(bytes: &[u8]) -> Result<HGLOBAL, Error> {
        unsafe {
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))
                .map_err(|_| Error::from(E_OUTOFMEMORY))?;
            let ptr = GlobalLock(hglobal).cast::<u8>();
            if ptr.is_null() {
                let _ = GlobalFree(Some(hglobal));
                return Err(Error::from(E_OUTOFMEMORY));
            }
            if !bytes.is_empty() {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
            }
            let _ = GlobalUnlock(hglobal);
            Ok(hglobal)
        }
    }

    fn encode_single_fgd_w(name: &str, size: u64) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + 592);
        out.extend_from_slice(&1u32.to_le_bytes());
        let mut rec = [0u8; 592];
        rec[0..4].copy_from_slice(&(FD_FILESIZE | FD_UNICODE).to_le_bytes());
        rec[64..68].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
        rec[68..72].copy_from_slice(&((size & 0xFFFF_FFFF) as u32).to_le_bytes());
        for (i, unit) in name.encode_utf16().take(259).enumerate() {
            let off = 72 + i * 2;
            rec[off..off + 2].copy_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&rec);
        out
    }

    #[implement(IStream)]
    struct MemIStream {
        data: Vec<u8>,
        offset: AtomicUsize,
    }

    impl ISequentialStream_Impl for MemIStream_Impl {
        fn Read(&self, pv: *mut c_void, cb: u32, pcbread: *mut u32) -> HRESULT {
            if pv.is_null() {
                return E_INVALIDARG;
            }
            let cur = self.offset.load(Ordering::Acquire);
            if cur >= self.data.len() {
                if !pcbread.is_null() {
                    unsafe {
                        *pcbread = 0;
                    }
                }
                return S_FALSE;
            }
            let to_copy = (self.data.len() - cur).min(cb as usize);
            unsafe {
                core::ptr::copy_nonoverlapping(
                    self.data.as_ptr().add(cur),
                    pv.cast::<u8>(),
                    to_copy,
                );
            }
            self.offset.store(cur + to_copy, Ordering::Release);
            if !pcbread.is_null() {
                unsafe {
                    *pcbread = to_copy as u32;
                }
            }
            S_OK
        }
        fn Write(&self, _pv: *const c_void, _cb: u32, _pcbwritten: *mut u32) -> HRESULT {
            E_NOTIMPL
        }
    }

    impl IStream_Impl for MemIStream_Impl {
        fn Seek(
            &self,
            _dlibmove: i64,
            _dworigin: STREAM_SEEK,
            _plibnewposition: *mut u64,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn SetSize(&self, _libnewsize: u64) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn CopyTo(
            &self,
            _pstm: Ref<'_, IStream>,
            _cb: u64,
            _pcbread: *mut u64,
            _pcbwritten: *mut u64,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Commit(&self, _grfcommitflags: &STGC) -> windows::core::Result<()> {
            Ok(())
        }
        fn Revert(&self) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn LockRegion(
            &self,
            _liboffset: u64,
            _cb: u64,
            _dwlocktype: &LOCKTYPE,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn UnlockRegion(
            &self,
            _liboffset: u64,
            _cb: u64,
            _dwlocktype: u32,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Stat(
            &self,
            _pstatstg: *mut STATSTG,
            _grfstatflag: &STATFLAG,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }
        fn Clone(&self) -> windows::core::Result<IStream> {
            Err(Error::from(E_NOTIMPL))
        }
    }

    #[derive(Default)]
    struct AsyncDropTelemetry {
        set_data_dwords: std::sync::Mutex<HashMap<u16, u32>>,
        file_contents_gets: AtomicUsize,
        start_operation_calls: AtomicUsize,
        end_operation_calls: AtomicUsize,
        end_operation_effect: AtomicUsize,
        in_operation: AtomicBool,
    }

    /// 进程内模拟 `IDataObject` + `IDataObjectAsyncCapability`，记录全部 `SetData` 回写与异步生命周期。
    #[implement(IDataObject, IDataObjectAsyncCapability)]
    struct MockDragDataObject {
        hdrop_bytes: Option<Vec<u8>>,
        preferred_effect: Option<u32>,
        fgd_w_bytes: Option<Vec<u8>>,
        virtual_file_bytes: Option<Vec<u8>>,
        async_enabled: AtomicBool,
        cf_preferred: u16,
        cf_fgd_w: u16,
        cf_contents: u16,
        telemetry: Arc<AsyncDropTelemetry>,
    }

    impl IDataObject_Impl for MockDragDataObject_Impl {
        fn GetData(&self, pformatetcin: *const FORMATETC) -> windows::core::Result<STGMEDIUM> {
            if pformatetcin.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let fmt = unsafe { &*pformatetcin };
            if fmt.dwAspect != DVASPECT_CONTENT.0 {
                return Err(Error::from(DV_E_FORMATETC));
            }
            if fmt.cfFormat == CF_HDROP_FORMAT
                && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
                && let Some(ref bytes) = self.hdrop_bytes
            {
                let hglobal = alloc_hglobal(bytes)?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
            if self.cf_preferred != 0
                && fmt.cfFormat == self.cf_preferred
                && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
                && let Some(pref) = self.preferred_effect
            {
                let hglobal = alloc_hglobal(&pref.to_le_bytes())?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
            if self.cf_fgd_w != 0
                && fmt.cfFormat == self.cf_fgd_w
                && (fmt.tymed & (TYMED_HGLOBAL.0 as u32)) != 0
                && let Some(ref fgd) = self.fgd_w_bytes
            {
                let hglobal = alloc_hglobal(fgd)?;
                return Ok(STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: hglobal },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
            if self.cf_contents != 0
                && fmt.cfFormat == self.cf_contents
                && fmt.lindex == 0
                && (fmt.tymed & (TYMED_ISTREAM.0 as u32)) != 0
                && let Some(ref payload) = self.virtual_file_bytes
            {
                self.telemetry
                    .file_contents_gets
                    .fetch_add(1, Ordering::AcqRel);
                let stream: IStream = MemIStream {
                    data: payload.clone(),
                    offset: AtomicUsize::new(0),
                }
                .into();
                return Ok(STGMEDIUM {
                    tymed: TYMED_ISTREAM.0 as u32,
                    u: STGMEDIUM_0 {
                        pstm: ManuallyDrop::new(Some(stream)),
                    },
                    pUnkForRelease: ManuallyDrop::new(None),
                });
            }
            Err(Error::from(DV_E_FORMATETC))
        }

        fn GetDataHere(
            &self,
            _pformatetc: *const FORMATETC,
            _pmedium: *mut STGMEDIUM,
        ) -> windows::core::Result<()> {
            Err(Error::from(E_NOTIMPL))
        }

        fn QueryGetData(&self, pformatetc: *const FORMATETC) -> HRESULT {
            if pformatetc.is_null() {
                return E_INVALIDARG;
            }
            let fmt = unsafe { &*pformatetc };
            if (fmt.cfFormat == CF_HDROP_FORMAT && self.hdrop_bytes.is_some())
                || (fmt.cfFormat == self.cf_fgd_w && self.fgd_w_bytes.is_some())
                || (fmt.cfFormat == self.cf_contents && self.virtual_file_bytes.is_some())
            {
                S_OK
            } else {
                DV_E_FORMATETC
            }
        }

        fn GetCanonicalFormatEtc(
            &self,
            _pformatectin: *const FORMATETC,
            pformatetcout: *mut FORMATETC,
        ) -> HRESULT {
            if !pformatetcout.is_null() {
                unsafe {
                    (*pformatetcout).ptd = core::ptr::null_mut();
                }
            }
            DATA_S_SAMEFORMATETC
        }

        fn SetData(
            &self,
            pformatetc: *const FORMATETC,
            pmedium: *const STGMEDIUM,
            frelease: BOOL,
        ) -> windows::core::Result<()> {
            if pformatetc.is_null() || pmedium.is_null() {
                return Err(Error::from(E_INVALIDARG));
            }
            let fmt = unsafe { &*pformatetc };
            let med = unsafe { &*pmedium };
            if (med.tymed & (TYMED_HGLOBAL.0 as u32)) != 0 {
                unsafe {
                    let hglobal = med.u.hGlobal;
                    if !hglobal.0.is_null() && GlobalSize(hglobal) >= 4 {
                        let ptr = GlobalLock(hglobal).cast::<u8>();
                        if !ptr.is_null() {
                            let mut raw = [0u8; 4];
                            core::ptr::copy_nonoverlapping(ptr, raw.as_mut_ptr(), 4);
                            let val = u32::from_le_bytes(raw);
                            self.telemetry
                                .set_data_dwords
                                .lock()
                                .unwrap()
                                .insert(fmt.cfFormat, val);
                            let _ = GlobalUnlock(hglobal);
                        }
                    }
                }
            }
            if frelease.as_bool() {
                unsafe {
                    ReleaseStgMedium(pmedium.cast_mut());
                }
            }
            Ok(())
        }

        fn EnumFormatEtc(&self, _dwdirection: u32) -> windows::core::Result<IEnumFORMATETC> {
            Err(Error::from(E_NOTIMPL))
        }

        fn DAdvise(
            &self,
            _pformatetc: *const FORMATETC,
            _advf: u32,
            _padvsink: Ref<'_, IAdviseSink>,
        ) -> windows::core::Result<u32> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn DUnadvise(&self, _dwconnection: u32) -> windows::core::Result<()> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }

        fn EnumDAdvise(&self) -> windows::core::Result<IEnumSTATDATA> {
            Err(Error::from(OLE_E_ADVISENOTSUPPORTED))
        }
    }

    impl IDataObjectAsyncCapability_Impl for MockDragDataObject_Impl {
        fn SetAsyncMode(&self, fdoopasync: BOOL) -> windows::core::Result<()> {
            self.async_enabled
                .store(fdoopasync.as_bool(), Ordering::Release);
            Ok(())
        }

        fn GetAsyncMode(&self) -> windows::core::Result<BOOL> {
            Ok(BOOL::from(self.async_enabled.load(Ordering::Acquire)))
        }

        fn StartOperation(&self, _pbcreserved: Ref<'_, IBindCtx>) -> windows::core::Result<()> {
            self.telemetry
                .start_operation_calls
                .fetch_add(1, Ordering::AcqRel);
            self.telemetry.in_operation.store(true, Ordering::Release);
            Ok(())
        }

        fn InOperation(&self) -> windows::core::Result<BOOL> {
            Ok(BOOL::from(
                self.telemetry.in_operation.load(Ordering::Acquire),
            ))
        }

        fn EndOperation(
            &self,
            _hresult: HRESULT,
            _pbcreserved: Ref<'_, IBindCtx>,
            dweffects: u32,
        ) -> windows::core::Result<()> {
            self.telemetry.in_operation.store(false, Ordering::Release);
            self.telemetry
                .end_operation_effect
                .store(dweffects as usize, Ordering::Release);
            self.telemetry
                .end_operation_calls
                .fetch_add(1, Ordering::AcqRel);
            Ok(())
        }
    }

    #[test]
    fn win32_sta_com_drop_target_copy_link_optimized_move_right_drag_and_async_virtual_files() {
        let handle = std::thread::spawn(|| {
            // SAFETY: 独立测试线程配对初始化 STA COM 套间。
            unsafe {
                OleInitialize(None).expect("OleInitialize");
            }

            let cf_preferred = register_cf(CFSTR_PREFERREDDROPEFFECT_FORMAT_NAME);
            let cf_performed = register_cf(CFSTR_PERFORMEDDROPEFFECT_FORMAT_NAME);
            let cf_logical = register_cf(CFSTR_LOGICALPERFORMEDDROPEFFECT_FORMAT_NAME);
            let cf_fgd_w = register_cf(CFSTR_FILEDESCRIPTORW_NAME);
            let cf_contents = register_cf(CFSTR_FILECONTENTS_NAME);

            let same_vol_negotiator = Arc::new(
                |_pos: Option<(f32, f32)>,
                 ctx: &unbound_platform::ExternalDragContext,
                 _payload: &unbound_platform::PlatformDragPayload| {
                    negotiate_drop_effect(
                        ctx,
                        TargetDropCapabilities::writable_folder(true),
                        ExternalDropPolicy::FollowSystem,
                    )
                },
            );

            // 场景 A: COPY | LINK 只读源（同卷协商器下仍绝不 Move，Shift -> NONE，Alt -> LINK，Drop 回写 COPY）。
            let events_a: Rc<RefCell<Vec<InboundDragEvent>>> = Rc::new(RefCell::new(Vec::new()));
            let events_a_cb = Rc::clone(&events_a);
            let target_a =
                create_inbound_ole_drop_target(0, Some(same_vol_negotiator.clone()), move |ev| {
                    events_a_cb.borrow_mut().push(ev)
                });
            let tel_a = Arc::new(AsyncDropTelemetry::default());
            let hdrop =
                build_canonical_cf_hdrop_payload(&[PathBuf::from(r"C:\data\item.txt")]).unwrap();
            let obj_a: IDataObject = MockDragDataObject {
                hdrop_bytes: Some(hdrop.clone()),
                preferred_effect: None,
                fgd_w_bytes: None,
                virtual_file_bytes: None,
                async_enabled: AtomicBool::new(false),
                cf_preferred,
                cf_fgd_w,
                cf_contents,
                telemetry: Arc::clone(&tel_a),
            }
            .into();

            let copy_link = DROPEFFECT_COPY_MASK | DROPEFFECT_LINK_MASK;
            let mut eff = DROPEFFECT(copy_link);
            unsafe {
                target_a
                    .DragEnter(
                        &obj_a,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 10, y: 20 },
                        &mut eff,
                    )
                    .unwrap();
            }
            assert_eq!(eff.0, DROPEFFECT_COPY_MASK);

            // Shift 在 COPY | LINK 源上必须同步写回 DROPEFFECT_NONE。
            let mut eff_shift = DROPEFFECT(copy_link);
            unsafe {
                target_a
                    .DragOver(
                        MODIFIERKEYS_FLAGS(MK_SHIFT_BIT),
                        POINTL { x: 12, y: 22 },
                        &mut eff_shift,
                    )
                    .unwrap();
            }
            assert_eq!(eff_shift.0, DROPEFFECT_NONE_MASK);

            // Alt 在 COPY | LINK 源上同步写回 DROPEFFECT_LINK。
            let mut eff_alt = DROPEFFECT(copy_link);
            unsafe {
                target_a
                    .DragOver(
                        MODIFIERKEYS_FLAGS(MK_ALT_BIT),
                        POINTL { x: 15, y: 25 },
                        &mut eff_alt,
                    )
                    .unwrap();
            }
            assert_eq!(eff_alt.0, DROPEFFECT_LINK_MASK);

            // Drop（无修饰键）同步写回 COPY，且仅派发 1 次 Drop 事件（零双派发）。
            let mut eff_drop = DROPEFFECT(copy_link);
            unsafe {
                target_a
                    .Drop(
                        &obj_a,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 15, y: 25 },
                        &mut eff_drop,
                    )
                    .unwrap();
            }
            assert_eq!(eff_drop.0, DROPEFFECT_COPY_MASK);
            {
                let dwords = tel_a.set_data_dwords.lock().unwrap();
                assert_eq!(dwords.get(&cf_performed), Some(&DROPEFFECT_COPY_MASK));
                assert_eq!(dwords.get(&cf_logical), Some(&DROPEFFECT_COPY_MASK));
            }
            let evs_a = events_a.borrow();
            assert_eq!(
                evs_a
                    .iter()
                    .filter(|e| e.phase == InboundDragPhase::Drop)
                    .count(),
                1
            );
            let drop_a = evs_a.last().unwrap();
            assert_eq!(drop_a.pos, Some((15.0, 25.0)));
            assert_eq!(
                drop_a.allowed_effects,
                DropEffectMask::COPY | DropEffectMask::LINK
            );
            assert_eq!(drop_a.negotiated_effect, DropEffect::Copy);
            assert!(!drop_a.is_right_drag);

            // 场景 B: COPY | MOVE | LINK 同卷优化移动，验证防双删协议：
            // CFSTR_PERFORMEDDROPEFFECT == DROPEFFECT_NONE && CFSTR_LOGICALPERFORMEDDROPEFFECT == DROPEFFECT_MOVE。
            let events_b: Rc<RefCell<Vec<InboundDragEvent>>> = Rc::new(RefCell::new(Vec::new()));
            let events_b_cb = Rc::clone(&events_b);
            let target_b =
                create_inbound_ole_drop_target(0, Some(same_vol_negotiator.clone()), move |ev| {
                    events_b_cb.borrow_mut().push(ev)
                });
            let tel_b = Arc::new(AsyncDropTelemetry::default());
            let obj_b: IDataObject = MockDragDataObject {
                hdrop_bytes: Some(hdrop.clone()),
                preferred_effect: None,
                fgd_w_bytes: None,
                virtual_file_bytes: None,
                async_enabled: AtomicBool::new(false),
                cf_preferred,
                cf_fgd_w,
                cf_contents,
                telemetry: Arc::clone(&tel_b),
            }
            .into();
            let all_effects = DROPEFFECT_COPY_MASK | DROPEFFECT_MOVE_MASK | DROPEFFECT_LINK_MASK;
            let mut eff_b = DROPEFFECT(all_effects);
            unsafe {
                target_b
                    .DragEnter(
                        &obj_b,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 30, y: 40 },
                        &mut eff_b,
                    )
                    .unwrap();
            }
            assert_eq!(eff_b.0, DROPEFFECT_MOVE_MASK);
            let mut eff_b_drop = DROPEFFECT(all_effects);
            unsafe {
                target_b
                    .Drop(
                        &obj_b,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 30, y: 40 },
                        &mut eff_b_drop,
                    )
                    .unwrap();
            }
            assert_eq!(eff_b_drop.0, DROPEFFECT_MOVE_MASK);
            {
                let dwords = tel_b.set_data_dwords.lock().unwrap();
                assert_eq!(
                    dwords.get(&cf_performed),
                    Some(&DROPEFFECT_NONE_MASK),
                    "optimized move must write CFSTR_PERFORMEDDROPEFFECT = DROPEFFECT_NONE"
                );
                assert_eq!(
                    dwords.get(&cf_logical),
                    Some(&DROPEFFECT_MOVE_MASK),
                    "optimized move must write CFSTR_LOGICALPERFORMEDDROPEFFECT = DROPEFFECT_MOVE"
                );
            }

            // 场景 C: 右键拖拽 MK_RBUTTON 跨 Drop 保持（Drop 时 grfKeyState=0 仍保留 is_right_drag=true 且不提前写 SetData）。
            let events_c: Rc<RefCell<Vec<InboundDragEvent>>> = Rc::new(RefCell::new(Vec::new()));
            let events_c_cb = Rc::clone(&events_c);
            let target_c =
                create_inbound_ole_drop_target(0, Some(same_vol_negotiator.clone()), move |ev| {
                    events_c_cb.borrow_mut().push(ev)
                });
            let tel_c = Arc::new(AsyncDropTelemetry::default());
            let obj_c: IDataObject = MockDragDataObject {
                hdrop_bytes: Some(hdrop),
                preferred_effect: Some(DROPEFFECT_COPY_MASK),
                fgd_w_bytes: None,
                virtual_file_bytes: None,
                async_enabled: AtomicBool::new(false),
                cf_preferred,
                cf_fgd_w,
                cf_contents,
                telemetry: Arc::clone(&tel_c),
            }
            .into();
            let mut eff_c = DROPEFFECT(all_effects);
            unsafe {
                target_c
                    .DragEnter(
                        &obj_c,
                        MODIFIERKEYS_FLAGS(MK_RBUTTON_BIT),
                        POINTL { x: 50, y: 60 },
                        &mut eff_c,
                    )
                    .unwrap();
                let mut eff_c_drop = DROPEFFECT(all_effects);
                target_c
                    .Drop(
                        &obj_c,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 50, y: 60 },
                        &mut eff_c_drop,
                    )
                    .unwrap();
            }
            let drop_c = events_c.borrow().last().unwrap().clone();
            assert_eq!(drop_c.phase, InboundDragPhase::Drop);
            assert!(
                drop_c.is_right_drag,
                "MK_RBUTTON must be preserved across Drop"
            );
            assert_eq!(drop_c.preferred_effect, Some(DropEffect::Copy));
            assert!(
                tel_c.set_data_dwords.lock().unwrap().is_empty(),
                "right-drag Drop must defer SetData until context menu selection"
            );

            // 场景 D: IDataObjectAsyncCapability 异步虚拟文件源：DragEnter 零 FileContents 请求，
            // Drop 调用 StartOperation 并交接 VirtualFileDropHandle，后台流式落盘后配对 EndOperation。
            let events_d: Rc<RefCell<Vec<InboundDragEvent>>> = Rc::new(RefCell::new(Vec::new()));
            let events_d_cb = Rc::clone(&events_d);
            let target_d =
                create_inbound_ole_drop_target(0, Some(same_vol_negotiator), move |ev| {
                    events_d_cb.borrow_mut().push(ev)
                });
            let tel_d = Arc::new(AsyncDropTelemetry::default());
            let vf_payload = b"async-virtual-file-content".to_vec();
            let obj_d: IDataObject = MockDragDataObject {
                hdrop_bytes: None,
                preferred_effect: None,
                fgd_w_bytes: Some(encode_single_fgd_w(
                    "async_note.txt",
                    vf_payload.len() as u64,
                )),
                virtual_file_bytes: Some(vf_payload.clone()),
                async_enabled: AtomicBool::new(true),
                cf_preferred,
                cf_fgd_w,
                cf_contents,
                telemetry: Arc::clone(&tel_d),
            }
            .into();

            let mut eff_d = DROPEFFECT(all_effects);
            unsafe {
                target_d
                    .DragEnter(
                        &obj_d,
                        MODIFIERKEYS_FLAGS(MK_CONTROL_BIT),
                        POINTL { x: 70, y: 80 },
                        &mut eff_d,
                    )
                    .unwrap();
            }
            assert_eq!(eff_d.0, DROPEFFECT_COPY_MASK);
            assert_eq!(
                tel_d.file_contents_gets.load(Ordering::Acquire),
                0,
                "DragEnter must never trigger FileContents delayed rendering"
            );

            let mut eff_d_drop = DROPEFFECT(all_effects);
            unsafe {
                target_d
                    .Drop(
                        &obj_d,
                        MODIFIERKEYS_FLAGS(0),
                        POINTL { x: 70, y: 80 },
                        &mut eff_d_drop,
                    )
                    .unwrap();
            }
            assert_eq!(eff_d_drop.0, DROPEFFECT_COPY_MASK);
            assert_eq!(tel_d.start_operation_calls.load(Ordering::Acquire), 1);

            let drop_d = events_d.borrow().last().unwrap().clone();
            assert_eq!(drop_d.allowed_effects, DropEffectMask::COPY);
            let vf_handle = drop_d
                .virtual_file_drop
                .expect("async virtual file drop must provide VirtualFileDropHandle");
            assert!(vf_handle.is_async_source());
            assert_eq!(vf_handle.item_count(), 1);

            let dest = std::env::temp_dir()
                .join(format!("unbound-async-drop-test-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dest);
            fs::create_dir_all(&dest).unwrap();

            let session = vf_handle
                .start_streaming(dest.clone(), Arc::new(AtomicBool::new(false)), None)
                .expect("start async virtual file streaming");
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while !session.is_finished() && std::time::Instant::now() < deadline {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{
                        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
                    };
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let written = session
                .join()
                .expect("async virtual file streaming must finish");
            assert_eq!(written.len(), 1);
            assert_eq!(fs::read(dest.join("async_note.txt")).unwrap(), vf_payload);
            assert_eq!(tel_d.end_operation_calls.load(Ordering::Acquire), 1);
            assert_eq!(
                tel_d.end_operation_effect.load(Ordering::Acquire),
                DROPEFFECT_COPY_MASK as usize
            );
            let _ = fs::remove_dir_all(&dest);

            // SAFETY: 与本线程 OleInitialize 配对。
            unsafe {
                OleUninitialize();
            }
        });
        handle
            .join()
            .expect("win32 NativeOleDropTarget STA test panicked");
    }
}
