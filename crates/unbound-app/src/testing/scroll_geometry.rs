use unbound_abi::NodeFlags;
use unbound_math::{Rect, Vec2};
use unbound_world::{NodeId, UiWorld};

use crate::{AppRuntime, Application};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollShiftVerification {
    pub header_screen_rect: Rect,
    pub scroll_offset_y: f32,
}

#[must_use]
pub fn is_descendant_of(world: &UiWorld, mut node_id: NodeId, ancestor_id: NodeId) -> bool {
    while let Some(node) = world.get(node_id) {
        if node_id == ancestor_id {
            return true;
        }
        if node.parent == node_id {
            break;
        }
        node_id = node.parent;
    }
    false
}

#[must_use]
pub fn node_screen_rect<A: Application>(
    rt: &AppRuntime<A>,
    node_id: NodeId,
    scroll_id: NodeId,
    scroll_key: u64,
) -> Rect {
    let world = rt.world();
    let mut accum_scroll = Vec2::ZERO;
    let mut cur = world.get(node_id).unwrap().parent;
    let mut prev = node_id;
    while cur != prev {
        let Some(ancestor) = world.get(cur) else {
            break;
        };
        if cur == scroll_id
            && (ancestor.desc.has(NodeFlags::SCROLL_X) || ancestor.desc.has(NodeFlags::SCROLL_Y))
        {
            accum_scroll += rt.context().scroll_offset(scroll_key);
        }
        prev = cur;
        cur = ancestor.parent;
    }
    world
        .get(node_id)
        .unwrap()
        .world_rect
        .translate(-accum_scroll)
}

pub fn drive_wheel_scroll<A: Application>(
    rt: &mut AppRuntime<A>,
    scroll_key: u64,
    label: &str,
) -> f32 {
    let scroll_id = rt
        .world()
        .find_key(scroll_key)
        .unwrap_or_else(|| panic!("[{label}] scroll container must exist"));
    let scroll_rect = rt.world().get(scroll_id).unwrap().world_rect;
    let center = Vec2::new(
        scroll_rect.origin.x + scroll_rect.size.x * 0.5,
        scroll_rect.origin.y + scroll_rect.size.y * 0.5,
    );
    for _ in 0..4 {
        let _ = rt.wheel(center, Vec2::new(0.0, -240.0));
        let _ = rt.frame(1.0 / 60.0);
    }
    let runtime_offset_y = rt.context().scroll_offset(scroll_key).y;
    assert!(
        runtime_offset_y > 20.0,
        "[{label}] wheel scroll must advance runtime scroll_offset > 20px, got {runtime_offset_y}"
    );
    runtime_offset_y
}

pub fn assert_scroll_shifts_nodes_visually<A: Application>(
    rt: &mut AppRuntime<A>,
    header_wrap_key: u64,
    scroll_key: u64,
    targets: &[(&str, u64)],
    label: &str,
) -> ScrollShiftVerification {
    let header_wrap_id = rt
        .world()
        .find_key(header_wrap_key)
        .unwrap_or_else(|| panic!("[{label}] header_wrap must exist"));
    let scroll_id = rt
        .world()
        .find_key(scroll_key)
        .unwrap_or_else(|| panic!("[{label}] scroll container must exist"));
    let scroll_node = rt.world().get(scroll_id).unwrap();
    assert!(
        scroll_node.desc.has(NodeFlags::SCROLL_Y),
        "[{label}] scroll container must carry NodeFlags::SCROLL_Y"
    );
    let scroll_rect_before = scroll_node.world_rect;
    let header_screen_before = node_screen_rect(rt, header_wrap_id, scroll_id, scroll_key);
    assert!(
        header_screen_before.origin.y + header_screen_before.size.y
            <= scroll_rect_before.origin.y + 0.5,
        "[{label}] sticky header_wrap bottom ({}) must sit above scroll_rect top ({})",
        header_screen_before.origin.y + header_screen_before.size.y,
        scroll_rect_before.origin.y
    );
    assert!(
        !is_descendant_of(rt.world(), header_wrap_id, scroll_id),
        "[{label}] sticky header_wrap must sit outside scroll container"
    );
    assert!(
        rt.context().scroll_offset(scroll_key).y.abs() < 0.5,
        "[{label}] initial scroll offset must start near 0"
    );

    let before_rects: Vec<(&str, u64, Rect)> = targets
        .iter()
        .map(|&(name, key)| {
            let id = rt
                .world()
                .find_key(key)
                .unwrap_or_else(|| panic!("[{label}] target `{name}` must render"));
            assert!(
                is_descendant_of(rt.world(), id, scroll_id),
                "[{label}] target `{name}` must live inside scroll container"
            );
            let rect = node_screen_rect(rt, id, scroll_id, scroll_key);
            assert!(
                rect.size.y > 0.5,
                "[{label}] target `{name}` must have non-zero height, got {}",
                rect.size.y
            );
            (name, key, rect)
        })
        .collect();

    let scroll_offset_y = drive_wheel_scroll(rt, scroll_key, label);
    let scroll_id_after = rt.world().find_key(scroll_key).unwrap();
    let header_wrap_id_after = rt.world().find_key(header_wrap_key).unwrap();
    let header_screen_after =
        node_screen_rect(rt, header_wrap_id_after, scroll_id_after, scroll_key);
    assert!(
        (header_screen_after.origin.y - header_screen_before.origin.y).abs() < 0.5
            && (header_screen_after.size.y - header_screen_before.size.y).abs() < 0.5,
        "[{label}] sticky header_wrap screen rect must stay stationary during scroll: before={header_screen_before:?}, after={header_screen_after:?}"
    );

    for (name, key, rect_before) in before_rects {
        let id_after = rt.world().find_key(key).unwrap_or_else(|| {
            panic!("[{label}] target `{name}` must remain mounted after scroll")
        });
        let rect_after = node_screen_rect(rt, id_after, scroll_id_after, scroll_key);
        let visual_shift_y = rect_before.origin.y - rect_after.origin.y;
        assert!(
            (visual_shift_y - scroll_offset_y).abs() < 0.5,
            "[{label}] target `{name}` visual screen Y must shift up by scroll_offset ({scroll_offset_y}), got shift={visual_shift_y} (before={:.2}, after={:.2})",
            rect_before.origin.y,
            rect_after.origin.y
        );
    }

    ScrollShiftVerification {
        header_screen_rect: header_screen_before,
        scroll_offset_y,
    }
}
