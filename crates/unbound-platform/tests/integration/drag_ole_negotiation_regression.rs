//! Win32 OLE 拖拽效果协商公开契约回归测试（工单 #1303，父 Spec #1299）。
//!
//! 严格围绕公开导出 [`unbound_platform::negotiate_ole_effect_mask`] 与
//! [`unbound_platform::modifiers_from_ole_key_state`] 按等价类、边界值与回退路径
//! 验证完整修饰键 × 允许掩码真值表，确保无修饰键默认优先 `MOVE` 且不泄漏任何非标准位。

use unbound_platform::ole_drag::{
    DROPEFFECT_COPY_MASK, DROPEFFECT_LINK_MASK, DROPEFFECT_MOVE_MASK, DROPEFFECT_NONE_MASK,
};
use unbound_platform::{Modifiers, modifiers_from_ole_key_state, negotiate_ole_effect_mask};

const MK_LBUTTON_BIT: u32 = 0x0001;
const MK_RBUTTON_BIT: u32 = 0x0002;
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

    // 左/右/中鼠标按键位不得误触发 Ctrl/Shift/Alt，也不得将无修饰默认劫持为 COPY。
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
        // 仅允许 COPY 时，即使按住 Shift 或 Alt 也必须回退至 COPY。
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_COPY_MASK, mods, true),
            DROPEFFECT_COPY_MASK
        );
        // 仅允许 LINK 时，即使按住 Ctrl 或无修饰键也必须回退至 LINK。
        assert_eq!(
            negotiate_ole_effect_mask(DROPEFFECT_LINK_MASK, mods, true),
            DROPEFFECT_LINK_MASK
        );
        // 允许 COPY | LINK（不允许 MOVE）时，无修饰与 Shift 均回退至 COPY，Alt / Ctrl+Shift 选 LINK。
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
            // 仅含非标准位时必须归零为 NONE。
            assert_eq!(
                negotiate_ole_effect_mask(noise, keys, true),
                DROPEFFECT_NONE_MASK
            );

            // 混合任意标准子集与非标准高位时，结果必须与纯标准子集完全一致且不含任何高位。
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
