//! lang-allow: 内置设置 Schema 全部 29 项设置定义与 21 项下拉选项的五语种静态译文表
//!
//! 集中维护 `default_builtin_schema()` 所需的 `en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR`
//! 五语种标题、说明与枚举选项译文，避免污染 `schema.rs` 主逻辑文件的英文代码语言守卫。

use crate::i18n::LocalizedText;

/// 生成内置 Schema 条目的 `(标题, 说明)` 五语种本地化对。
#[must_use]
fn pair(
    title: (&str, &str, &str, &str, &str),
    desc: (&str, &str, &str, &str, &str),
) -> (LocalizedText, LocalizedText) {
    (
        LocalizedText::five_locales(title.0, title.1, title.2, title.3, title.4),
        LocalizedText::five_locales(desc.0, desc.1, desc.2, desc.3, desc.4),
    )
}

/// 生成下拉选项的五语种显示文案。
#[must_use]
fn opt(en: &str, zh_cn: &str, zh_tw: &str, ja_jp: &str, ko_kr: &str) -> LocalizedText {
    LocalizedText::five_locales(en, zh_cn, zh_tw, ja_jp, ko_kr)
}

// ── 外观与动效 ──

pub(crate) fn appearance_theme() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Theme Mode",
            "主题模式",
            "主題模式",
            "テーマモード",
            "테마 모드",
        ),
        (
            "Choose the application color theme or follow the system appearance",
            "选择应用配色主题或跟随系统外观自动切换",
            "選擇應用程式配色主題或跟隨系統外觀自動切換",
            "アプリの配色テーマを選択するか、システムの外観に従います",
            "앱 색상 테마를 선택하거나 시스템 모양을 따릅니다",
        ),
    )
}

pub(crate) fn opt_theme_system() -> LocalizedText {
    opt(
        "System",
        "跟随系统",
        "跟隨系統",
        "システムに従う",
        "시스템 기본값",
    )
}

pub(crate) fn opt_theme_light() -> LocalizedText {
    opt("Light", "浅色", "淺色", "ライト", "라이트")
}

pub(crate) fn opt_theme_dark() -> LocalizedText {
    opt("Dark", "深色", "深色", "ダーク", "다크")
}

pub(crate) fn opt_theme_high_contrast() -> LocalizedText {
    opt(
        "High Contrast",
        "高对比度",
        "高對比度",
        "ハイコントラスト",
        "고대비",
    )
}

pub(crate) fn appearance_backdrop_strength() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Backdrop Strength",
            "背景材质强度",
            "背景材質強度",
            "背景マテリアルの強さ",
            "배경 재질 강도",
        ),
        (
            "Adjust the translucency and material intensity of window backdrops",
            "调节窗口背景材质的通透度与视觉强度",
            "調整視窗背景材質的通透度與視覺強度",
            "ウィンドウ背景マテリアルの透過度と強さを調整します",
            "창 배경 재질의 투명도와 강도를 조절합니다",
        ),
    )
}

pub(crate) fn appearance_page_background_mode() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Page background mode",
            "页面背景模式",
            "頁面背景模式",
            "ページ背景モード",
            "페이지 배경 모드",
        ),
        (
            "Choose whether content pages reveal the window background or use a solid surface; automatically falls back to solid in high contrast or when transparency is disabled",
            "控制各内容页面是透出窗口背景还是使用纯色底板；在高对比度或关闭透明材质时自动回退纯色",
            "控制各內容頁面是透出視窗背景還是使用純色底板；在高對比度或關閉透明材質時自動回退純色",
            "各コンテンツページでウィンドウ背景を透かすか単色サーフェスを使うかを選択します。ハイコントラストまたは透明効果オフ時は自動で単色に戻ります",
            "각 콘텐츠 페이지가 창 배경을 비출지 단색 표면을 사용할지 선택합니다. 고대비 또는 투명 효과 해제 시 자동으로 단색으로 전환됩니다",
        ),
    )
}

pub(crate) fn opt_page_bg_follow_window() -> LocalizedText {
    opt(
        "Follow window",
        "跟随窗口",
        "跟隨視窗",
        "ウィンドウに従う",
        "창 배경 따르기",
    )
}

pub(crate) fn opt_page_bg_solid() -> LocalizedText {
    opt("Solid", "纯色", "純色", "単色", "단색")
}

pub(crate) fn appearance_animations_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Enable Animations",
            "启用界面动效",
            "啟用介面動效",
            "アニメーションを有効にする",
            "애니메이션 사용",
        ),
        (
            "Enable smooth transitions and motion feedback across controls",
            "为控件与页面切换启用平滑过渡与动效反馈",
            "為控制項與頁面切換啟用平滑過渡與動效回饋",
            "コントロールと画面遷移の滑らかなアニメーションを有効にします",
            "컨트롤과 화면 전환에 부드러운 애니메이션 효과를 사용합니다",
        ),
    )
}

// ── 个性化背景 ──

pub(crate) fn background_blur() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Background Blur",
            "背景模糊半径",
            "背景模糊半徑",
            "背景ぼかし半径",
            "배경 흐림 반경",
        ),
        (
            "Control the Gaussian blur radius applied to custom background images",
            "调节自定义背景图像的高斯模糊半径",
            "調整自訂背景影像的高斯模糊半徑",
            "カスタム背景画像に適用するガウスぼかし半径を調整します",
            "사용자 지정 배경 이미지에 적용할 가우시안 흐림 반경을 조절합니다",
        ),
    )
}

pub(crate) fn background_opacity() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Background Opacity",
            "背景不透明度",
            "背景不透明度",
            "背景の不透明度",
            "배경 불투명도",
        ),
        (
            "Adjust the visibility of the custom background layer",
            "调节自定义背景图层的可见不透明度",
            "調整自訂背景圖層的可見不透明度",
            "カスタム背景レイヤーの不透明度を調整します",
            "사용자 지정 배경 레이어의 불투명도를 조절합니다",
        ),
    )
}

// ── 显示与字体 ──

pub(crate) fn display_ui_scale() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "UI Scale",
            "界面缩放比例",
            "介面縮放比例",
            "UI スケール",
            "UI 배율",
        ),
        (
            "Scale interface layout and controls relative to the display density",
            "按显示密度全局缩放界面布局与控件尺寸",
            "依顯示密度全域縮放介面版面與控制項尺寸",
            "画面密度に合わせて UI レイアウトとコントロールを拡大・縮小します",
            "디스플레이 밀도에 맞춰 UI 레이아웃과 컨트롤 크기를 조절합니다",
        ),
    )
}

pub(crate) fn display_font_scale() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Font Scale",
            "字体缩放比例",
            "字體縮放比例",
            "フォントスケール",
            "글꼴 배율",
        ),
        (
            "Adjust text size independently across menus, cards, and editors",
            "独立缩放菜单、卡片与编辑区中的文字大小",
            "獨立縮放選單、卡片與編輯區中的文字大小",
            "メニューやカード、エディタの文字サイズを個別に調整します",
            "메뉴, 카드 및 편집기의 텍스트 크기를 개별적으로 조절합니다",
        ),
    )
}

// ── 语言与区域 ──

pub(crate) fn language_locale() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Interface Language",
            "界面语言",
            "介面語言",
            "表示言語",
            "인터페이스 언어",
        ),
        (
            "Select the BCP-47 locale tag for interface text or use auto to follow the OS",
            "设置界面文案使用的 BCP-47 语言标签，设为 auto 时跟随系统",
            "設定介面文案使用的 BCP-47 語言標籤，設為 auto 時跟隨系統",
            "UI 表示用の BCP-47 ロケールタグを指定します（auto で OS 設定に従います）",
            "인터페이스 텍스트에 사용할 BCP-47 로캘 태그를 지정합니다(auto 시 OS 따름)",
        ),
    )
}

// ── B2 工作区与标签页 ──

pub(crate) fn workspace_restore_session() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Restore Previous Session",
            "恢复上次会话",
            "恢復上次工作階段",
            "前回のセッションを復元",
            "이전 세션 복원",
        ),
        (
            "Automatically reopen tabs and windows from your previous session on startup",
            "启动时自动重新打开上次会话中的标签页与窗口",
            "啟動時自動重新開啟上次工作階段中的分頁與視窗",
            "起動時に前回終了時のタブとウィンドウを自動的に復元します",
            "시작 시 이전 세션의 탭과 창을 자동으로 다시 엽니다",
        ),
    )
}

pub(crate) fn workspace_max_recent_tabs() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Maximum Recent Tabs",
            "最近关闭标签页上限",
            "最近關閉分頁上限",
            "最近閉じたタブの保持上限",
            "최근 닫은 탭 최대 수",
        ),
        (
            "Maximum number of recently closed tabs retained for quick reopening",
            "保留用于快速恢复的最近关闭标签页最大数量",
            "保留用於快速恢復的最近關閉分頁最大數量",
            "すぐに開き直せるよう保持する最近閉じたタブの最大件数です",
            "빠르게 다시 열 수 있도록 보관할 최근 닫은 탭의 최대 개수입니다",
        ),
    )
}

pub(crate) fn workspace_vertical_tabs() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Vertical Tabs",
            "垂直标签页",
            "垂直分頁",
            "垂直タブ",
            "세로 탭",
        ),
        (
            "Display open tabs in a collapsible vertical side rail instead of the top bar",
            "在可折叠侧边栏中纵向显示已打开的标签页",
            "在可摺疊側邊欄中縱向顯示已開啟的分頁",
            "開いているタブを上部の代わりに折りたたみ可能なサイドバーへ縦に表示します",
            "열린 탭을 상단 대신 접을 수 있는 측면 세로 막대에 표시합니다",
        ),
    )
}

// ── B4 输入与搜索 ──

pub(crate) fn input_wheel_scroll_multiplier() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Wheel Scroll Multiplier",
            "滚轮滚动倍率",
            "滾輪捲動倍率",
            "ホイールスクロール倍率",
            "휠 스크롤 배율",
        ),
        (
            "Adjust vertical and horizontal mouse wheel scrolling speed",
            "调节鼠标滚轮的纵向与横向滚动速度倍率",
            "調整滑鼠滾輪的縱向與橫向捲動速度倍率",
            "マウスホイールのスクロール速度倍率を調整します",
            "마우스 휠의 스크롤 속도 배율을 조절합니다",
        ),
    )
}

pub(crate) fn input_search_quanpin_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Enable Quanpin Search",
            "启用全拼搜索",
            "啟用全拼搜尋",
            "全ピンイン検索を有効化",
            "전병음 검색 사용",
        ),
        (
            "Match Chinese setting titles and keywords using full Pinyin queries",
            "支持通过完整汉语拼音匹配中文设置标题与关键词",
            "支援透過完整漢語拼音匹配中文設定標題與關鍵字",
            "中国語の項目名やキーワードをフルピンインで検索できるようにします",
            "전체 병음 입력으로 중국어 설정 제목과 키워드를 검색합니다",
        ),
    )
}

pub(crate) fn input_search_shuangpin_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Enable Shuangpin Search",
            "启用双拼搜索",
            "啟用雙拼搜尋",
            "双ピンイン検索を有効化",
            "쌍병음 검색 사용",
        ),
        (
            "Match Chinese setting items using double-pinyin keystrokes",
            "支持通过双拼键位方案快速匹配中文设置项",
            "支援透過雙拼鍵位方案快速匹配中文設定項目",
            "ダブルピンイン入力で中国語の設定項目を検索できるようにします",
            "쌍병음 키 입력으로 중국어 설정 항목을 검색합니다",
        ),
    )
}

pub(crate) fn input_search_shuangpin_scheme() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Shuangpin Scheme",
            "双拼方案",
            "雙拼方案",
            "双ピンイン配列",
            "쌍병음 배열",
        ),
        (
            "Choose the double-pinyin keyboard mapping used by settings search",
            "选择设置检索使用的双拼键位映射方案",
            "選擇設定檢索使用的雙拼鍵位映射方案",
            "設定検索で使用するダブルピンインのキー配列を選択します",
            "설정 검색에 사용할 쌍병음 키보드 배열을 선택합니다",
        ),
    )
}

pub(crate) fn opt_shuangpin_microsoft() -> LocalizedText {
    opt(
        "Microsoft",
        "微软双拼",
        "微軟雙拼",
        "Microsoft 双拼",
        "Microsoft 쌍병음",
    )
}

pub(crate) fn opt_shuangpin_xiaohe() -> LocalizedText {
    opt(
        "Xiaohe",
        "小鹤双拼",
        "小鶴雙拼",
        "小鶴双拼",
        "샤오허 쌍병음",
    )
}

pub(crate) fn opt_shuangpin_ziranma() -> LocalizedText {
    opt("Ziranma", "自然码", "自然碼", "自然碼双拼", "쯔란마 쌍병음")
}

pub(crate) fn opt_shuangpin_sogou() -> LocalizedText {
    opt(
        "Sogou",
        "搜狗双拼",
        "搜狗雙拼",
        "Sogou 双拼",
        "소고우 쌍병음",
    )
}

pub(crate) fn opt_shuangpin_smart_abc() -> LocalizedText {
    opt(
        "Smart ABC",
        "智能 ABC",
        "智慧 ABC",
        "スマート ABC",
        "스마트 ABC",
    )
}

pub(crate) fn opt_shuangpin_ziguang() -> LocalizedText {
    opt("Ziguang", "紫光双拼", "紫光雙拼", "紫光双拼", "쯔광 쌍병음")
}

pub(crate) fn input_drag_guard_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Enable Drag Guard",
            "启用防误拖拽保护",
            "啟用防誤拖曳保護",
            "誤ドラッグ防止を有効化",
            "실수 드래그 방지 사용",
        ),
        (
            "Guard against accidental quick releases and drive-by drops using time and distance gates",
            "通过时间与位移门控拦截快速误甩与擦边误落（关闭时仍保留自落拦截与显式取消）",
            "透過時間與位移門控攔截快速誤甩與擦邊誤落（關閉時仍保留自落攔截與顯式取消）",
            "時間と距離のゲートで誤った即時ドロップや通過時の誤操作を防ぎます",
            "시간 및 거리 게이트로 실수로 인한 빠른 드롭과 통과 중 오작동을 방지합니다",
        ),
    )
}

pub(crate) fn input_drag_guard_preset() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Drag Guard Sensitivity",
            "防误拖拽灵敏度档位",
            "防誤拖曳靈敏度檔位",
            "誤ドラッグ防止の感度プリセット",
            "실수 드래그 방지 민감도 프리셋",
        ),
        (
            "Choose a preset balance between responsiveness and accidental-drop protection",
            "选择敏捷响应与防误触保护之间的平衡档位（关闭开关后仍会保留此档位）", // ui-copy-ok: 面向用户的产品术语
            "選擇敏捷回應與防誤觸保護之間的平衡檔位（與開關正交，關閉時保留）",
            "応答性と誤ドロップ防止のバランスプリセットを選択します",
            "반응성과 실수 드롭 방지 간의 균형 프리셋을 선택합니다",
        ),
    )
}

pub(crate) fn opt_drag_guard_relaxed() -> LocalizedText {
    opt("Relaxed", "敏捷", "敏捷", "緩め", "여유")
}

pub(crate) fn opt_drag_guard_standard() -> LocalizedText {
    opt("Standard", "标准", "標準", "標準", "표준")
}

pub(crate) fn opt_drag_guard_strict() -> LocalizedText {
    opt("Strict", "严格", "嚴格", "厳格", "엄격")
}

pub(crate) fn input_drag_guard_start_dp() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Drag Start Threshold",
            "起拖位移阈值",
            "起拖位移閾值",
            "ドラッグ開始しきい値",
            "드래그 시작 임계값",
        ),
        (
            "Minimum pointer travel in dp before a drag gesture begins (floor: 5.0 dp)",
            "开始拖拽前指针需移动的最小逻辑距离（下限 5.0 dp）",
            "開始拖曳前指標需移動的最小邏輯距離（下限 5.0 dp）",
            "ドラッグ開始に必要な最小ポインター移動量（下限 5.0 dp）",
            "드래그를 시작하기 위한 최소 포인터 이동 거리(하한 5.0 dp)",
        ),
    )
}

pub(crate) fn input_drag_guard_min_intent_ms() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Minimum Intent Duration",
            "意图武装最小时长",
            "意圖武裝最小時間",
            "ドラッグ意図確定の最小時間",
            "드래그 의도 확정 최소 시간",
        ),
        (
            "Minimum drag duration in milliseconds before a release can commit (floor: 120 ms)",
            "越过起拖阈值后允许确认放置前所需的最小拖拽时长（下限 120 ms）",
            "越過起拖閾值後允許提交落盤前所需的最小拖曳時長（下限 120 ms）",
            "ドロップ確定を許可するまでの最小ドラッグ継続時間（下限 120 ms）",
            "드롭 확정을 허용하기 전 필요한 최소 드래그 지속 시간(하한 120 ms)",
        ),
    )
}

pub(crate) fn input_drag_guard_mutating_dwell_ms() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Mutating Target Dwell Time",
            "变更落点停留确认时长",
            "變更落點停留確認時間",
            "変更系ドロップ先の滞在時間",
            "변경 대상 머무름 확인 시간",
        ),
        (
            "Dwell time in milliseconds required on mutating targets such as folders (floor: 40 ms)",
            "首次悬停在文件夹等变更类落点时所需的确认停留时长（下限 40 ms）",
            "首次懸停在資料夾等變更類落點時所需的確認停留時間（下限 40 ms）",
            "フォルダなどの変更系ドロップ先で確定に必要な滞在時間（下限 40 ms）",
            "폴더 등 변경 대상 위에서 확정에 필요한 머무름 시간(하한 40 ms)",
        ),
    )
}

pub(crate) fn input_drag_guard_mutating_chain_dwell_ms() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Chained Mutating Dwell Time",
            "连拖变更落点停留时长",
            "連拖變更落點停留時間",
            "連続ドラッグ時の滞在時間",
            "연속 드래그 머무름 확인 시간",
        ),
        (
            "Shorter dwell time in milliseconds during consecutive drag operations (floor: 40 ms)",
            "连续拖拽记忆窗口内悬停变更类落点所需的确认时长（下限 40 ms）",
            "連續拖曳記憶視窗內懸停變更類落點所需的確認時間（下限 40 ms）",
            "連続ドラッグ中に変更系ドロップ先で必要な短縮滞在時間（下限 40 ms）",
            "연속 드래그 중 변경 대상 위에서 필요한 단축 머무름 시간(하한 40 ms)",
        ),
    )
}

pub(crate) fn input_drag_guard_destructive_hold_ms() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Destructive Target Hold Time",
            "高危落点长按确认时长",
            "高危落點長按確認時間",
            "破壊的ドロップ先の長押し時間",
            "위험 대상 길게 누르기 시간",
        ),
        (
            "Hold duration in milliseconds required on destructive targets (floor: 250 ms)",
            "在高危删除/销毁类落点上确认提交所需的停留时长（下限 250 ms）",
            "在高危刪除/銷毀類落點上確認提交所需的停留時間（下限 250 ms）",
            "削除などの破壊的ドロップ先で確定に必要な長押し時間（下限 250 ms）",
            "삭제 등 위험 대상 위에서 확정에 필요한 유지 시간(하한 250 ms)",
        ),
    )
}

pub(crate) fn input_drag_guard_origin_cancel_radius_dp() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Origin Cancel Radius",
            "原点取消区半径",
            "原點取消區半徑",
            "開始地点キャンセル半径",
            "원점 취소 영역 반경",
        ),
        (
            "Radius in dp around the drag start point where releasing cancels silently (floor: 8.0 dp)",
            "松手时若指针落回起拖原点该半径内则静默取消拖拽（下限 8.0 dp）",
            "放開時若指標落回起拖原點該半徑內則靜默取消拖曳（下限 8.0 dp）",
            "開始地点からこの半径内で離すとキャンセル扱いになります（下限 8.0 dp）",
            "드래그 시작점에서 이 반경 내에 놓으면 취소됩니다(하한 8.0 dp)",
        ),
    )
}

// ── 网络与代理 ──

pub(crate) fn network_timeout_secs() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Network Timeout",
            "网络超时时间",
            "網路逾時時間",
            "ネットワークタイムアウト",
            "네트워크 시간 제한",
        ),
        (
            "Maximum duration in seconds before an outgoing network request times out",
            "对外网络请求超时前等待的最大秒数",
            "對外網路請求逾時前等待的最大秒數",
            "ネットワークリクエストがタイムアウトするまでの最大待機時間（秒）",
            "네트워크 요청이 시간 초과되기 전까지 대기할 최대 시간(초)",
        ),
    )
}

pub(crate) fn network_proxy_password() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Proxy Password",
            "代理密码",
            "代理密碼",
            "プロキシパスワード",
            "프록시 비밀번호",
        ),
        (
            "Optional authentication password for the configured network proxy",
            "已配置网络代理的可选鉴权密码（导出时自动脱敏）",
            "已設定網路代理的可選驗證密碼（匯出時自動遮罩）",
            "設定済みネットワークプロキシの認証パスワード（エクスポート時はマスクされます）",
            "구성된 네트워크 프록시의 인증 비밀번호(내보내기 시 마스킹됨)",
        ),
    )
}

// ── 提示与行为 ──

pub(crate) fn prompts_loading_delay_ms() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Loading Indicator Delay",
            "加载提示延迟",
            "載入提示延遲",
            "読み込み表示の遅延",
            "로딩 표시기 지연",
        ),
        (
            "Delay in milliseconds before showing a loading indicator for short operations",
            "短耗时操作显示加载提示前的防闪烁延迟毫秒数",
            "短耗時操作顯示載入提示前的防閃爍延遲毫秒數",
            "短時間の処理で読み込みインジケータを表示するまでの待機時間（ミリ秒）",
            "짧은 작업에서 로딩 표시기를 표시하기 전 대기 시간(밀리초)",
        ),
    )
}

// ── B7 存储与缓存 ──

pub(crate) fn storage_max_cache_mb() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Max Cache Size",
            "最大缓存容量",
            "最大快取容量",
            "最大キャッシュサイズ",
            "최대 캐시 크기",
        ),
        (
            "Upper storage limit in MiB for cached assets and temporary data",
            "缓存资源与临时数据的最大磁盘占用上限（MiB）",
            "快取資源與暫存資料的最大磁碟佔用上限（MiB）",
            "キャッシュ済みアセットと一時データの最大容量上限（MiB）",
            "캐시된 리소스 및 임시 데이터의 최대 저장 용량 한도(MiB)",
        ),
    )
}

pub(crate) fn storage_data_root_mode() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Data Root Mode",
            "数据根目录模式",
            "資料根目錄模式",
            "データルートモード",
            "데이터 루트 모드",
        ),
        (
            "Choose where application user data is stored; switching requires a soft restart",
            "选择应用用户数据的存放位置，切换后需软重启生效",
            "選擇應用程式使用者資料的存放位置，切換後需軟重啟生效",
            "アプリデータの保存場所を選択します（変更の適用にはソフト再起動が必要です）",
            "앱 사용자 데이터를 저장할 위치를 선택합니다(변경 시 소프트 재시작 필요)",
        ),
    )
}

pub(crate) fn opt_data_root_standard() -> LocalizedText {
    opt("Standard", "标准目录", "標準目錄", "標準", "표준")
}

pub(crate) fn opt_data_root_portable() -> LocalizedText {
    opt("Portable", "便携模式", "可攜模式", "ポータブル", "포터블")
}

pub(crate) fn opt_data_root_custom() -> LocalizedText {
    opt(
        "Custom",
        "自定义目录",
        "自訂目錄",
        "カスタム",
        "사용자 지정",
    )
}

// ── B3 诊断与性能 ──

pub(crate) fn diagnostics_log_level() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Log Level",
            "日志级别",
            "日誌層級",
            "ログレベル",
            "로그 수준",
        ),
        (
            "Control the verbosity threshold of runtime diagnostic logs",
            "控制运行时诊断日志的输出详细程度",
            "控制執行階段診斷日誌的輸出詳細程度",
            "実行時の診断ログ出力の詳細レベルを設定します",
            "런타임 진단 로그의 상세 출력 수준을 제어합니다",
        ),
    )
}

pub(crate) fn opt_log_level_error() -> LocalizedText {
    opt("Error", "错误", "錯誤", "エラー", "오류")
}

pub(crate) fn opt_log_level_warn() -> LocalizedText {
    opt("Warn", "警告", "警告", "警告", "경고")
}

pub(crate) fn opt_log_level_info() -> LocalizedText {
    opt("Info", "信息", "資訊", "情報", "정보")
}

pub(crate) fn opt_log_level_debug() -> LocalizedText {
    opt("Debug", "调试", "偵錯", "デバッグ", "디버그")
}

pub(crate) fn opt_log_level_trace() -> LocalizedText {
    opt("Trace", "追踪", "追蹤", "トレース", "추적")
}

// ── B5 MCP 服务与权限 ──

pub(crate) fn mcp_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Enable MCP Server",
            "启用 MCP 服务",
            "啟用 MCP 服務",
            "MCP サーバーを有効にする",
            "MCP 서버 사용",
        ),
        (
            "Start the built-in Model Context Protocol server for external tool integrations",
            "启动内置 Model Context Protocol 服务以供外部工具与代理接入",
            "啟動內建 Model Context Protocol 服務以供外部工具與代理接入",
            "外部ツールやエージェント連携用の内蔵 MCP サーバーを起動します",
            "외부 도구 및 에이전트 연동을 위한 내장 MCP 서버를 시작합니다",
        ),
    )
}

pub(crate) fn mcp_port() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "MCP Listen Port",
            "MCP 监听端口",
            "MCP 監聽連接埠",
            "MCP 待ち受けポート",
            "MCP 수신 포트",
        ),
        (
            "TCP port used by the local MCP HTTP endpoint (0 selects an available port)",
            "本地 MCP HTTP 端点监听的 TCP 端口（填 0 自动分配可用端口）",
            "本機 MCP HTTP 端點監聽的 TCP 連接埠（填 0 自動分配可用連接埠）",
            "ローカル MCP HTTP エンドポイントが待ち受ける TCP ポート（0 で自動割り当て）",
            "로컬 MCP HTTP 엔드포인트가 수신 대기하는 TCP 포트(0 입력 시 자동 할당)",
        ),
    )
}

pub(crate) fn mcp_bearer_token() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "MCP Bearer Token",
            "MCP 访问令牌",
            "MCP 存取權杖",
            "MCP ベアラートークン",
            "MCP 베어러 토큰",
        ),
        (
            "Secret bearer token required to authenticate incoming MCP HTTP requests",
            "用于鉴权 MCP HTTP 请求的访问密钥令牌（导出时自动脱敏）",
            "用於驗證 MCP HTTP 請求的存取金鑰權杖（匯出時自動遮罩）",
            "MCP HTTP リクエストの認証に必要なシークレットベアラートークン",
            "MCP HTTP 요청 인증에 필요한 비밀 베어러 토큰",
        ),
    )
}

pub(crate) fn mcp_ui_control_enabled() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Allow UI Control",
            "允许界面操控",
            "允許介面操控",
            "UI 操作を許可",
            "UI 제어 허용",
        ),
        (
            "Permit MCP clients to simulate pointer input, keyboard typing, and window actions",
            "允许 MCP 客户端执行指针点击、键盘输入与窗口操作（高风险，默认关闭）",
            "允許 MCP 用戶端執行指標點擊、鍵盤輸入與視窗操作（高風險，預設關閉）",
            "MCP クライアントによるクリック・入力・ウィンドウ操作を許可します（既定オフ）",
            "MCP 클라이언트의 클릭, 키보드 입력 및 창 제어를 허용합니다(기본값 끔)",
        ),
    )
}

// ── B6 系统集成与权限 ──

pub(crate) fn system_launch_at_login() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Launch at Login",
            "登录时自动启动",
            "登入時自動啟動",
            "ログイン時に起動",
            "로그인 시 자동 실행",
        ),
        (
            "Automatically start the application when you sign in to your operating system",
            "在登录操作系统后自动启动本应用",
            "在登入作業系統後自動啟動本應用程式",
            "OS へのログイン時にアプリを自動的に起動します",
            "운영 체제에 로그인할 때 앱을 자동으로 시작합니다",
        ),
    )
}

// ── B1 快捷键 ──

pub(crate) fn shortcuts_active_preset() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Shortcut Preset",
            "快捷键预设方案",
            "快捷鍵預設方案",
            "ショートカットプリセット",
            "단축키 프리셋",
        ),
        (
            "Identifier of the active keyboard shortcut preset applied across commands",
            "当前全局生效的键盘快捷键预设方案名称",
            "目前全域生效的鍵盤快捷鍵預設方案名稱",
            "コマンド全体に適用されるキーボードショートカットプリセット名",
            "명령 전반에 적용되는 활성 키보드 단축키 프리셋 이름",
        ),
    )
}

// ── 安装产物管理 ──

pub(crate) fn installation_auto_refresh() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Auto Refresh Installation Artifacts",
            "自动刷新安装产物状态",
            "自動重新整理安裝產物狀態",
            "インストール成果物を自動更新",
            "설치 아티팩트 자동 새로 고침",
        ),
        (
            "Automatically refresh installed system integration artifacts when entering this page",
            "进入安装管理页面时自动刷新已安装系统集成产物的状态",
            "進入安裝管理頁面時自動重新整理已安裝系統整合產物的狀態",
            "インストール管理ページを開いた際にシステム統合成果物の状態を自動更新します",
            "설치 관리 페이지에 들어갈 때 설치된 시스템 통합 아티팩트 상태를 자동으로 새로 고칩니다",
        ),
    )
}

// ── 应用更新 ──

pub(crate) fn updates_channel() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Update Channel",
            "更新通道",
            "更新通道",
            "更新チャネル",
            "업데이트 채널",
        ),
        (
            "Choose which release stability channel is queried for application updates",
            "选择检查应用更新时订阅的发布稳定度通道",
            "選擇檢查應用程式更新時訂閱的發佈穩定度通道",
            "アプリ更新の確認に使用するリリースチャネルを選択します",
            "앱 업데이트를 확인할 릴리스 안정성 채널을 선택합니다",
        ),
    )
}

pub(crate) fn opt_channel_stable() -> LocalizedText {
    opt("Stable", "稳定版", "穩定版", "安定版", "안정 버전")
}

pub(crate) fn opt_channel_preview() -> LocalizedText {
    opt("Preview", "预览版", "預覽版", "プレビュー版", "미리 보기")
}

pub(crate) fn updates_auto_download() -> (LocalizedText, LocalizedText) {
    pair(
        (
            "Automatically download updates",
            "自动下载更新",
            "自動下載更新",
            "更新を自動的にダウンロードする",
            "자동으로 업데이트 다운로드",
        ),
        (
            "Download available updates silently in the background and prepare them for restart",
            "发现新版本后在后台静默下载并暂存，准备就绪后等待重启应用",
            "發現新版本後在背景靜默下載並暫存，準備就緒後等待重新啟動套用",
            "新しい更新が見つかったらバックグラウンドで静かにダウンロードして適用準備を行います",
            "새 업데이트가 발견되면 백그라운드에서 조용히 다운로드하여 다시 시작 시 적용할 수 있게 준비합니다",
        ),
    )
}
