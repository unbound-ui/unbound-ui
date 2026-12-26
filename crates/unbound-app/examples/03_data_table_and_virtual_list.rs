//! 03_data_table_and_virtual_list：高性能虚拟化表格、虚拟列表与分页示例。
//!
//! 演示内容：
//! - 通过 [`TableDesc`] 渲染多列表格数据。
//! - 通过 [`DataGridDesc`] 渲染虚拟化数据网格。
//! - 通过 [`ViewBuilder::virtual_list_fixed`] 渲染带稳定业务键内置 FLIP 的 10 万行固定行高虚拟列表。
//! - 通过 [`PaginationDesc`] 实现声明式分页控件。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::prelude::*;
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{FixedVirtualList, ScrollBarStyle, ScrollBarVisibility};

const BTN_NEXT_PAGE: u64 = 301;
const VIRTUAL_LIST_KEY: u64 = 302;

#[derive(Default)]
pub struct DataTableApp;

pub struct DataTableState {
    pub current_page: usize,
    pub total_rows: usize,
    pub virtual_list: FixedVirtualList,
}

impl Application for DataTableApp {
    type State = DataTableState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DataTableState {
            current_page: 1,
            total_rows: 100_000,
            virtual_list: FixedVirtualList::new(100_000, 28.0),
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == BTN_NEXT_PAGE => {
                state.current_page += 1;
                EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("table_root"), |col| {
            col.title_bar("03 — Data Table & Virtual List");
            col.card(ui_key!("table_card"), CardDesc::default(), |card| {
                card.row(ui_key!("header_bar"), |hdr| {
                    hdr.badge(
                        ui_key!("status_badge"),
                        BadgeDesc::label(format!(
                            "Showing 10 of {} virtualized records (Page {})",
                            state.total_rows, state.current_page
                        )),
                    );
                    hdr.button(
                        BTN_NEXT_PAGE,
                        ButtonDesc::label("Next Page >").variant(ButtonVariant::Secondary),
                    );
                });

                card.divider(ui_key!("div"), DividerDesc::rule());

                let columns = vec![
                    ColumnSpec::new("ID", 80.0),
                    ColumnSpec::new("Name", 200.0),
                    ColumnSpec::new("Metric", 120.0),
                    ColumnSpec::new("Status", 120.0),
                ];

                card.add(ui_key!("data_table"), TableDesc::columns(columns));

                card.add(
                    ui_key!("data_grid"),
                    DataGridDesc::new(Rect::new(0.0, 0.0, 700.0, 120.0), (0, 0), false),
                );

                let vlist_layout = RawNodeDesc::container()
                    .width(Dim::px(700.0))
                    .height(Dim::px(140.0));
                card.virtual_list_fixed_with(
                    VIRTUAL_LIST_KEY,
                    vlist_layout,
                    &state.virtual_list,
                    ScrollBarVisibility::Auto,
                    ScrollBarStyle::DEFAULT,
                    2,
                    LayoutTransitionConfig::new().with_dataset_epoch(state.current_page as u64),
                    |idx| (idx as u64).wrapping_add(1),
                    |row, idx, item_rect| {
                        let row_num = idx + 1;
                        row.badge(
                            mix_key(VIRTUAL_LIST_KEY, row_num as u64),
                            BadgeDesc::label(format!(
                                "Record #{row_num} ({:.0}x{:.0})",
                                item_rect.width(),
                                item_rect.height()
                            )),
                        );
                    },
                );

                card.add(
                    ui_key!("pagination"),
                    PaginationDesc::new(Rect::new(0.0, 0.0, 500.0, 32.0), 100, state.current_page),
                );
            });
        });
    }
}

pub fn run_headless_check() {
    let mut runtime = AppRuntime::new(DataTableApp, Vec2::new(800.0, 600.0));
    let initial_report = runtime.frame(0.0);
    assert!(
        initial_report.primitives > 0,
        "Table should emit primitives"
    );
    assert_eq!(runtime.state().current_page, 1);

    // 点击下一页按钮
    let btn_rect = runtime
        .widget_rect(BTN_NEXT_PAGE)
        .expect("Next page button mounted");
    let click_pos = btn_rect.center();
    runtime.pointer_move(click_pos);
    let _ = runtime.pointer_down(click_pos, PointerButton::Left);
    let _ = runtime.pointer_up(click_pos, PointerButton::Left);

    let _ = runtime.frame(1.0 / 60.0);
    assert_eq!(
        runtime.state().current_page,
        2,
        "Page should increment to 2"
    );
}

#[test]
fn test_03_data_table_and_virtual_list_headless() {
    run_headless_check();
}

fn main() -> Result<(), PlatformError> {
    if std::env::args().any(|arg| arg == "--headless-check") {
        run_headless_check();
        println!("03_data_table_and_virtual_list: headless check passed cleanly!");
        return Ok(());
    }

    let config = WindowConfig {
        title: "03_data_table_and_virtual_list - Unbound UI".to_string(),
        width: 900,
        height: 700,
        ..Default::default()
    };
    run_windowed_with_host(HostProfile::DesktopApp, DataTableApp, config)
}
