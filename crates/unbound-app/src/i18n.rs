//! 国际化、区域格式设置与 RTL 书写方向支持（S5.5）。
//! lang-allow: i18n 词条与区域格式数据，中文是翻译内容本身
//!
//! 提供引擎级原生多语言与本地化支持：
//! - [`Locale`]：标准常用语言预设（默认 `English` `en-US` 与 `简体中文` `zh-CN` 等）。
//! - [`I18nBundle`]：零外部重型依赖的轻量级词条资源包，支持回退链、命名空间、参数插值（`{name}` / `{{name}}`）、单复数选择、数字千分位与日期本地化格式，以及 RTL 布局方向推导。
//! - 全局与上下文级绑定：支持通过 [`global_locale`] / [`set_global_locale`] 或 `AppContext::i18n` 在声明式视图与自举外壳中无缝读取当前激活语言。

use rustc_hash::FxHashMap;

pub use unbound_theme::{AUTO_LOCALE_TAG, Locale, global_locale, set_global_locale};

/// 当前激活区域的布局阅读方向。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LayoutDirection {
    /// 从左到右（例如 `en-US`、`zh-CN`）。
    #[default]
    Ltr,
    /// 从右到左（例如 `ar-SA`、`he-IL`）。
    Rtl,
}

/// 轻量级消息资源包与区域感知格式化器。
#[derive(Clone, Debug)]
pub struct I18nBundle {
    active: String,
    fallback: String,
    rtl_override: Option<bool>,
    tables: FxHashMap<String, FxHashMap<String, String>>,
}

impl Default for I18nBundle {
    fn default() -> Self {
        Self::new(Locale::EnUs.tag())
    }
}

impl I18nBundle {
    /// 创建初始化为 `active_locale`（同时作为回退语言）的资源包。
    #[must_use]
    pub fn new(active_locale: impl Into<String>) -> Self {
        let locale = active_locale.into();
        Self {
            active: locale.clone(),
            fallback: locale,
            rtl_override: None,
            tables: FxHashMap::default(),
        }
    }

    /// 使用内置 [`Locale`] 创建资源包（回退语言固定为 `en-US`）。
    #[must_use]
    pub fn with_locale(locale: Locale) -> Self {
        let mut bundle = Self::new(locale.tag());
        bundle.set_fallback(Locale::EnUs.tag());
        bundle
    }

    /// 为 `locale` 注册一组静态或动态 `(key, template)` 词条。
    pub fn register_locale(&mut self, locale: impl Into<String>, entries: &[(&str, &str)]) {
        let map = self.tables.entry(locale.into()).or_default();
        for &(k, v) in entries {
            map.insert(k.to_owned(), v.to_owned());
        }
    }

    /// 同时注册 `en-US` 与 `zh-CN` 双语词条表 `(key, en_text, zh_text)`。
    pub fn register_bilingual(&mut self, entries: &[(&str, &str, &str)]) {
        {
            let en_map = self
                .tables
                .entry(Locale::EnUs.tag().to_owned())
                .or_default();
            for &(k, en, _) in entries {
                en_map.insert(k.to_owned(), en.to_owned());
            }
        }
        {
            let zh_map = self
                .tables
                .entry(Locale::ZhCn.tag().to_owned())
                .or_default();
            for &(k, _, zh) in entries {
                zh_map.insert(k.to_owned(), zh.to_owned());
            }
        }
    }

    /// 在运行时切换当前激活区域，并同步更新全局 [`Locale`]。
    pub fn set_locale(&mut self, locale: impl Into<String>) {
        let tag = locale.into();
        set_global_locale(Locale::from_tag(&tag));
        self.active = tag;
    }

    /// 通过强类型 [`Locale`] 枚举切换当前激活区域。
    pub fn set_locale_enum(&mut self, locale: Locale) {
        set_global_locale(locale);
        self.active = locale.tag().to_owned();
    }

    /// 获取当前激活区域对应的 [`Locale`] 枚举。
    #[must_use]
    pub fn active_locale_enum(&self) -> Locale {
        Locale::from_tag(&self.active)
    }

    /// 设置当激活区域缺失键时使用的回退区域。
    pub fn set_fallback(&mut self, locale: impl Into<String>) {
        self.fallback = locale.into();
    }

    /// 获取当前回退区域标签。
    #[must_use]
    pub fn fallback_locale(&self) -> &str {
        &self.fallback
    }

    /// 当前激活的区域标签（例如 `"en-US"`、`"zh-CN"`）。
    #[must_use]
    pub fn locale(&self) -> &str {
        &self.active
    }

    /// 返回当前已注册的所有区域标签列表（按字典序排序以确保确定性）。
    #[must_use]
    pub fn available_locales(&self) -> Vec<String> {
        let mut locales: Vec<String> = self.tables.keys().cloned().collect();
        locales.sort();
        locales
    }

    /// 覆盖 RTL 检测（`Some(true)` 强制 RTL，`None` 由区域自动推导）。
    pub fn set_rtl_override(&mut self, rtl: Option<bool>) {
        self.rtl_override = rtl;
    }

    /// 当前激活区域是否按从右到左布局。
    #[must_use]
    pub fn is_rtl(&self) -> bool {
        if let Some(forced) = self.rtl_override {
            return forced;
        }
        let lower = self.active.to_ascii_lowercase();
        let lang = lower.split(['-', '_']).next().unwrap_or("");
        matches!(lang, "ar" | "he" | "fa" | "ur" | "iw")
    }

    /// 当前激活的 [`LayoutDirection`]。
    #[must_use]
    pub fn direction(&self) -> LayoutDirection {
        if self.is_rtl() {
            LayoutDirection::Rtl
        } else {
            LayoutDirection::Ltr
        }
    }

    /// 检查指定 `key` 在当前激活区域或回退区域中是否已注册。
    #[must_use]
    pub fn has_key(&self, key: &str) -> bool {
        self.tables
            .get(&self.active)
            .is_some_and(|m| m.contains_key(key))
            || self
                .tables
                .get(&self.fallback)
                .is_some_and(|m| m.contains_key(key))
    }

    /// 按 `key` 查找原始消息模板，依次回退至 `fallback` 与 `key` 本身。
    #[must_use]
    pub fn t<'a>(&'a self, key: &'a str) -> &'a str {
        if let Some(val) = self.tables.get(&self.active).and_then(|m| m.get(key)) {
            return val.as_str();
        }
        if let Some(val) = self.tables.get(&self.fallback).and_then(|m| m.get(key)) {
            return val.as_str();
        }
        key
    }

    /// 查找 `key` 并使用 `args` 替换 `{name}` 或 `{{name}}`（i18next 兼容）占位符。
    #[must_use]
    pub fn format(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut out = self.t(key).to_owned();
        for &(name, value) in args {
            let double_token = format!("{{{{{name}}}}}");
            out = out.replace(&double_token, value);
            let single_token = format!("{{{name}}}");
            out = out.replace(&single_token, value);
        }
        out
    }

    /// 按数量 `count` 进行单复数格式化：
    /// 优先查找 `{key}.zero`（当 `count == 0`）、`{key}.one`（当 `count == 1`）、`{key}.other`，
    /// 若未注册子键则回退到 `key` 本身，并自动注入 `{count}` 占位符。
    #[must_use]
    pub fn format_plural(&self, key: &str, count: usize) -> String {
        let suffix = match count {
            0 => "zero",
            1 => "one",
            _ => "other",
        };
        let candidate = format!("{key}.{suffix}");
        let other_candidate = format!("{key}.other");
        let count_str = count.to_string();
        if self.has_key(&candidate) {
            self.format(&candidate, &[("count", &count_str)])
        } else if self.has_key(&other_candidate) {
            self.format(&other_candidate, &[("count", &count_str)])
        } else {
            self.format(key, &[("count", &count_str)])
        }
    }

    /// 按命名空间与键路径查找词条（例如 `t_ns("settings", "appearance.theme")` 等价于查找 `"settings:appearance.theme"` 或 `"settings.appearance.theme"`）。
    #[must_use]
    pub fn t_ns<'a>(&'a self, namespace: &str, key: &'a str) -> &'a str {
        let colon_key = format!("{namespace}:{key}");
        if let Some(val) = self
            .tables
            .get(&self.active)
            .and_then(|m| m.get(&colon_key))
        {
            return val.as_str();
        }
        let dot_key = format!("{namespace}.{key}");
        if let Some(val) = self.tables.get(&self.active).and_then(|m| m.get(&dot_key)) {
            return val.as_str();
        }
        if let Some(val) = self
            .tables
            .get(&self.fallback)
            .and_then(|m| m.get(&colon_key))
        {
            return val.as_str();
        }
        if let Some(val) = self
            .tables
            .get(&self.fallback)
            .and_then(|m| m.get(&dot_key))
        {
            return val.as_str();
        }
        self.t(key)
    }

    /// 返回指定区域已注册的所有键数量（供 `xtask audit` 校验多语言键完整性）。
    #[must_use]
    pub fn key_count(&self, locale: &str) -> usize {
        self.tables.get(locale).map_or(0, FxHashMap::len)
    }

    /// 按区域习惯的千分位与小数点分隔符格式化数字。
    #[must_use]
    pub fn format_number(&self, value: f64, decimals: usize) -> String {
        let neg = value.is_sign_negative() && value != 0.0;
        let abs = value.abs();
        let raw = format!("{abs:.decimals$}");
        let (int_part, frac_part) = match raw.split_once('.') {
            Some((i, f)) => (i, Some(f)),
            None => (raw.as_str(), None),
        };
        let lower = self.active.to_ascii_lowercase();
        let (thousands_sep, decimal_sep) = if lower.starts_with("de") || lower.starts_with("fr") {
            ('.', ',')
        } else {
            (',', '.')
        };
        let mut grouped = String::with_capacity(int_part.len() + int_part.len() / 3 + 8);
        if neg {
            grouped.push('-');
        }
        for (idx, ch) in int_part.chars().rev().enumerate() {
            if idx > 0 && idx % 3 == 0 {
                grouped.push(thousands_sep);
            }
            grouped.push(ch);
        }
        let rev_start = usize::from(neg);
        let digits_rev: String = grouped
            .get(rev_start..)
            .unwrap_or("")
            .chars()
            .rev()
            .collect();
        grouped.replace_range(rev_start.., &digits_rev);
        if let Some(frac) = frac_part {
            if !frac.is_empty() {
                grouped.push(decimal_sep);
                grouped.push_str(frac);
            }
        }
        grouped
    }

    /// 按当前激活区域格式化日历日期。
    #[must_use]
    pub fn format_date(&self, year: i32, month: u8, day: u8) -> String {
        let lower = self.active.to_ascii_lowercase();
        if lower.starts_with("zh") || lower.starts_with("ja") {
            format!("{year:04}年{month:02}月{day:02}日")
        } else if lower.starts_with("en-us") || lower == "en" {
            format!("{month:02}/{day:02}/{year:04}")
        } else {
            format!("{day:02}/{month:02}/{year:04}")
        }
    }
}

/// 返回指定语言区域的 [`unbound_widgets::PathPickerLabels`] 本地化文案集合。
#[must_use]
pub fn path_picker_labels(locale: Locale) -> unbound_widgets::PathPickerLabels {
    unbound_widgets::PathPickerLabels::for_locale(locale)
}

/// 返回指定语言区域的 [`unbound_widgets::DragHudLabels`] 本地化文案集合（覆盖 5 语言）。
#[must_use]
pub fn drag_hud_labels(locale: Locale) -> unbound_widgets::DragHudLabels {
    match locale {
        Locale::EnUs => unbound_widgets::DragHudLabels::default(),
        Locale::ZhCn => unbound_widgets::DragHudLabels {
            drop_blocked: "无法投放".to_owned(),
            external_drop_blocked: "无法拖放到外部应用".to_owned(),
            blocked_by_process: "已被 {process} 拒绝".to_owned(),
            import_blocked: "无法导入".to_owned(),
            effect_drag: "拖拽".to_owned(),
            effect_copy: "复制".to_owned(),
            effect_move: "移动".to_owned(),
            effect_link: "链接".to_owned(),
            single_item: "1 项".to_owned(),
            multiple_items: "{count} 项".to_owned(),
            to_target: "到 {target}".to_owned(),
            to_process: "至 {process}".to_owned(),
            hold_to_confirm: "长按以确认".to_owned(),
            ready_to_drop: "松手立即投放".to_owned(),
            import_named: "导入 {name}".to_owned(),
            import_single_file: "导入 1 个文件".to_owned(),
            import_multiple_files: "导入 {count} 个文件".to_owned(),
            elevated_generic_primary: "松手导入外部文件".to_owned(),
            elevated_generic_secondary: "管理员兼容模式 (WM_DROPFILES)".to_owned(),
            default_tab_intent: "移动标签页".to_owned(),
            blocked_tab_intent: "已阻止：{intent}".to_owned(),
            copy_badge: "+ 复制".to_owned(),
            hint_unpinned: "已取消固定".to_owned(),
            hint_singleton_copy_blocked: "单例页不可复制，已切换为移动".to_owned(),
            hint_alt_nest: "Alt 嵌套".to_owned(),
            hint_ctrl_copy: "Ctrl 复制".to_owned(),
            hint_level_step: "滚轮/方向键切层".to_owned(),
            hint_esc_cancel: "Esc 取消".to_owned(),
            import_folder_named: "文件夹：{name}".to_owned(),
            import_single_folder: "导入 1 个文件夹".to_owned(),
            import_multiple_folders: "{count} 个文件夹".to_owned(),
            import_file_named: "文件：{name}".to_owned(),
            import_mixed_entries: "{folders} 个文件夹、{files} 个文件".to_owned(),
            import_named_more: "{name}（+ 其余 {rest} 项）".to_owned(),
            import_text_preview: "文本：{preview}".to_owned(),
            import_text_generic: "松手导入文本".to_owned(),
            import_url_preview: "链接：{url}".to_owned(),
            import_url_generic: "松手导入链接".to_owned(),
            import_image_sized: "图片 ({width}x{height})".to_owned(),
            import_image_generic: "松手导入图片".to_owned(),
            import_unknown_items: "{count} 个未知项目".to_owned(),
        },
        Locale::ZhTw => unbound_widgets::DragHudLabels {
            drop_blocked: "無法投放".to_owned(),
            external_drop_blocked: "無法拖放到外部應用程式".to_owned(),
            blocked_by_process: "已被 {process} 拒絕".to_owned(),
            import_blocked: "無法匯入".to_owned(),
            effect_drag: "拖曳".to_owned(),
            effect_copy: "複製".to_owned(),
            effect_move: "移動".to_owned(),
            effect_link: "連結".to_owned(),
            single_item: "1 項".to_owned(),
            multiple_items: "{count} 項".to_owned(),
            to_target: "至 {target}".to_owned(),
            to_process: "至 {process}".to_owned(),
            hold_to_confirm: "長按以確認".to_owned(),
            ready_to_drop: "放開即可投放".to_owned(),
            import_named: "匯入 {name}".to_owned(),
            import_single_file: "匯入 1 個檔案".to_owned(),
            import_multiple_files: "匯入 {count} 個檔案".to_owned(),
            elevated_generic_primary: "放開以匯入外部檔案".to_owned(),
            elevated_generic_secondary: "系統管理員相容模式 (WM_DROPFILES)".to_owned(),
            default_tab_intent: "移動分頁".to_owned(),
            blocked_tab_intent: "已阻擋：{intent}".to_owned(),
            copy_badge: "+ 複製".to_owned(),
            hint_unpinned: "已取消釘選".to_owned(),
            hint_singleton_copy_blocked: "單例分頁無法複製，已改為移動".to_owned(),
            hint_alt_nest: "Alt 巢狀".to_owned(),
            hint_ctrl_copy: "Ctrl 複製".to_owned(),
            hint_level_step: "滾輪/方向鍵切換層級".to_owned(),
            hint_esc_cancel: "Esc 取消".to_owned(),
            import_folder_named: "資料夾：{name}".to_owned(),
            import_single_folder: "匯入 1 個資料夾".to_owned(),
            import_multiple_folders: "{count} 個資料夾".to_owned(),
            import_file_named: "檔案：{name}".to_owned(),
            import_mixed_entries: "{folders} 個資料夾、{files} 個檔案".to_owned(),
            import_named_more: "{name}（+ 其餘 {rest} 項）".to_owned(),
            import_text_preview: "文字：{preview}".to_owned(),
            import_text_generic: "放開以匯入文字".to_owned(),
            import_url_preview: "連結：{url}".to_owned(),
            import_url_generic: "放開以匯入連結".to_owned(),
            import_image_sized: "圖片 ({width}x{height})".to_owned(),
            import_image_generic: "放開以匯入圖片".to_owned(),
            import_unknown_items: "{count} 個未知項目".to_owned(),
        },
        Locale::JaJp => unbound_widgets::DragHudLabels {
            drop_blocked: "ドロップできません".to_owned(),
            external_drop_blocked: "外部アプリへのドロップは拒否されました".to_owned(),
            blocked_by_process: "{process} によりブロックされました".to_owned(),
            import_blocked: "インポートできません".to_owned(),
            effect_drag: "ドラッグ".to_owned(),
            effect_copy: "コピー".to_owned(),
            effect_move: "移動".to_owned(),
            effect_link: "リンク".to_owned(),
            single_item: "1 件".to_owned(),
            multiple_items: "{count} 件".to_owned(),
            to_target: "{target} へ".to_owned(),
            to_process: "-> {process}".to_owned(),
            hold_to_confirm: "長押しして確定".to_owned(),
            ready_to_drop: "離してドロップ".to_owned(),
            import_named: "{name} をインポート".to_owned(),
            import_single_file: "1 個のファイルをインポート".to_owned(),
            import_multiple_files: "{count} 個のファイルをインポート".to_owned(),
            elevated_generic_primary: "ドロップしてファイルをインポート".to_owned(),
            elevated_generic_secondary: "管理者互換モード (WM_DROPFILES)".to_owned(),
            default_tab_intent: "タブを移動".to_owned(),
            blocked_tab_intent: "ブロック済み: {intent}".to_owned(),
            copy_badge: "+ コピー".to_owned(),
            hint_unpinned: "ピン留め解除済み".to_owned(),
            hint_singleton_copy_blocked: "単一タブは複製できないため移動します".to_owned(),
            hint_alt_nest: "Alt ネスト".to_owned(),
            hint_ctrl_copy: "Ctrl コピー".to_owned(),
            hint_level_step: "ホイール/矢印で階層切替".to_owned(),
            hint_esc_cancel: "Esc キャンセル".to_owned(),
            import_folder_named: "フォルダー: {name}".to_owned(),
            import_single_folder: "1 個のフォルダーをインポート".to_owned(),
            import_multiple_folders: "{count} 個のフォルダー".to_owned(),
            import_file_named: "ファイル: {name}".to_owned(),
            import_mixed_entries: "{folders} 個のフォルダー、{files} 個のファイル".to_owned(),
            import_named_more: "{name}（ほか {rest} 件）".to_owned(),
            import_text_preview: "テキスト: {preview}".to_owned(),
            import_text_generic: "テキストをドロップ".to_owned(),
            import_url_preview: "リンク: {url}".to_owned(),
            import_url_generic: "リンクをドロップ".to_owned(),
            import_image_sized: "画像 ({width}x{height})".to_owned(),
            import_image_generic: "画像をドロップ".to_owned(),
            import_unknown_items: "{count} 件の不明な項目".to_owned(),
        },
        Locale::KoKr => unbound_widgets::DragHudLabels {
            drop_blocked: "놓을 수 없음".to_owned(),
            external_drop_blocked: "외부 앱으로 드롭이 차단됨".to_owned(),
            blocked_by_process: "{process}에서 차단됨".to_owned(),
            import_blocked: "가져올 수 없음".to_owned(),
            effect_drag: "드래그".to_owned(),
            effect_copy: "복사".to_owned(),
            effect_move: "이동".to_owned(),
            effect_link: "링크".to_owned(),
            single_item: "1개 항목".to_owned(),
            multiple_items: "{count}개 항목".to_owned(),
            to_target: "{target}(으)로".to_owned(),
            to_process: "-> {process}".to_owned(),
            hold_to_confirm: "길게 눌러 확인".to_owned(),
            ready_to_drop: "놓아서 드롭".to_owned(),
            import_named: "{name} 가져오기".to_owned(),
            import_single_file: "파일 1개 가져오기".to_owned(),
            import_multiple_files: "파일 {count}개 가져오기".to_owned(),
            elevated_generic_primary: "파일을 놓아 가져오기".to_owned(),
            elevated_generic_secondary: "관리자 호환 모드 (WM_DROPFILES)".to_owned(),
            default_tab_intent: "탭 이동".to_owned(),
            blocked_tab_intent: "차단됨: {intent}".to_owned(),
            copy_badge: "+ 복사".to_owned(),
            hint_unpinned: "고정 해제됨".to_owned(),
            hint_singleton_copy_blocked: "단일 탭은 복사할 수 없어 이동합니다".to_owned(),
            hint_alt_nest: "Alt 중첩".to_owned(),
            hint_ctrl_copy: "Ctrl 복사".to_owned(),
            hint_level_step: "휠/방향키 계층 전환".to_owned(),
            hint_esc_cancel: "Esc 취소".to_owned(),
            import_folder_named: "폴더: {name}".to_owned(),
            import_single_folder: "폴더 1개 가져오기".to_owned(),
            import_multiple_folders: "폴더 {count}개".to_owned(),
            import_file_named: "파일: {name}".to_owned(),
            import_mixed_entries: "폴더 {folders}개, 파일 {files}개".to_owned(),
            import_named_more: "{name} 외 {rest}개".to_owned(),
            import_text_preview: "텍스트: {preview}".to_owned(),
            import_text_generic: "텍스트 놓기".to_owned(),
            import_url_preview: "링크: {url}".to_owned(),
            import_url_generic: "링크 놓기".to_owned(),
            import_image_sized: "이미지 ({width}x{height})".to_owned(),
            import_image_generic: "이미지 놓기".to_owned(),
            import_unknown_items: "알 수 없는 항목 {count}개".to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i18n_switches_locales_interpolates_formats_and_flips_rtl() {
        let mut bundle = I18nBundle::new("en-US");
        bundle.register_locale("en-US", &[("greeting", "Hello, {name}!"), ("save", "Save")]);
        bundle.register_locale("zh-CN", &[("greeting", "你好，{name}！")]);

        assert_eq!(bundle.direction(), LayoutDirection::Ltr);
        assert_eq!(
            bundle.format("greeting", &[("name", "Alice")]),
            "Hello, Alice!"
        );
        assert_eq!(bundle.format_number(1234567.89, 2), "1,234,567.89");
        assert_eq!(bundle.format_date(2026, 11, 13), "11/13/2026");

        bundle.set_locale("zh-CN");
        assert_eq!(
            bundle.format("greeting", &[("name", "Alice")]),
            "你好，Alice！"
        );
        assert_eq!(bundle.t("save"), "Save"); // 回退到 en-US
        assert_eq!(bundle.format_date(2026, 11, 13), "2026年11月13日");

        bundle.set_locale("ar-SA");
        assert!(bundle.is_rtl());
        assert_eq!(bundle.direction(), LayoutDirection::Rtl);
        assert_eq!(bundle.format_date(2026, 11, 13), "13/11/2026");
    }

    #[test]
    fn bilingual_registration_and_pluralization_work_cleanly() {
        let mut bundle = I18nBundle::with_locale(Locale::EnUs);
        bundle.register_bilingual(&[
            ("items.zero", "No items selected", "未选中任何项"),
            ("items.one", "1 item selected", "已选中 1 项"),
            ("items.other", "{count} items selected", "已选中 {count} 项"),
            ("nav:home", "Home", "首页"),
        ]);

        assert_eq!(bundle.format_plural("items", 0), "No items selected");
        assert_eq!(bundle.format_plural("items", 1), "1 item selected");
        assert_eq!(bundle.format_plural("items", 5), "5 items selected");
        assert_eq!(bundle.t_ns("nav", "home"), "Home");

        bundle.set_locale_enum(Locale::ZhCn);
        assert_eq!(bundle.active_locale_enum(), Locale::ZhCn);
        assert_eq!(bundle.format_plural("items", 0), "未选中任何项");
        assert_eq!(bundle.format_plural("items", 5), "已选中 5 项");
        assert_eq!(bundle.t_ns("nav", "home"), "首页");
    }

    #[test]
    fn five_locales_index_tag_labels_and_fallback_are_complete() {
        assert_eq!(
            Locale::ALL,
            [
                Locale::EnUs,
                Locale::ZhCn,
                Locale::ZhTw,
                Locale::JaJp,
                Locale::KoKr,
                Locale::DeDe,
                Locale::FrFr,
            ]
        );
        for (expected_idx, locale) in Locale::ALL.into_iter().enumerate() {
            assert_eq!(locale.index(), expected_idx);
            assert_eq!(Locale::from_index(expected_idx), locale);
            assert_eq!(Locale::from_tag(locale.tag()), locale);
            assert!(!locale.native_name().is_empty());
            assert!(!locale.short_label().is_empty());
            let labels = path_picker_labels(locale);
            assert!(!labels.browse_label.is_empty());
            assert!(!labels.error_empty.is_empty());
        }
        assert_eq!(Locale::from_index(99), Locale::EnUs);

        // BCP-47 变体解析与回退
        assert_eq!(Locale::from_tag("en"), Locale::EnUs);
        assert_eq!(Locale::from_tag("EN_us"), Locale::EnUs);
        assert_eq!(Locale::from_tag("zh"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-Hans"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh_CN"), Locale::ZhCn);
        assert_eq!(Locale::from_tag("zh-TW"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh_HK"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("zh-Hant-TW"), Locale::ZhTw);
        assert_eq!(Locale::from_tag("ja"), Locale::JaJp);
        assert_eq!(Locale::from_tag("JA_jp"), Locale::JaJp);
        assert_eq!(Locale::from_tag("ko"), Locale::KoKr);
        assert_eq!(Locale::from_tag("ko-KR"), Locale::KoKr);
        assert_eq!(Locale::from_tag("de"), Locale::DeDe);
        assert_eq!(Locale::from_tag("de-DE"), Locale::DeDe);
        assert_eq!(Locale::from_tag("fr"), Locale::FrFr);
        assert_eq!(Locale::from_tag("fr-FR"), Locale::FrFr);
        assert_eq!(Locale::from_tag("es-ES"), Locale::EnUs);
        assert_eq!(Locale::from_tag(""), Locale::EnUs);

        // 稳定标签与名称
        assert_eq!(Locale::ZhTw.tag(), "zh-TW");
        assert_eq!(Locale::ZhTw.native_name(), "繁體中文");
        assert_eq!(Locale::ZhTw.short_label(), "繁中");
        assert_eq!(Locale::JaJp.tag(), "ja-JP");
        assert_eq!(Locale::JaJp.native_name(), "日本語");
        assert_eq!(Locale::JaJp.short_label(), "JA");
        assert_eq!(Locale::KoKr.tag(), "ko-KR");
        assert_eq!(Locale::KoKr.native_name(), "한국어");
        assert_eq!(Locale::KoKr.short_label(), "KO");

        // 全局语言切换支持全部 5 语种
        let mut bundle = I18nBundle::with_locale(Locale::EnUs);
        for locale in Locale::ALL {
            bundle.set_locale_enum(locale);
            assert_eq!(bundle.active_locale_enum(), locale);
            assert_eq!(bundle.locale(), locale.tag());
        }
        bundle.set_locale_enum(Locale::EnUs);
    }

    #[test]
    fn from_preferred_tags_picks_first_supported_locale_and_falls_back_to_en_us() {
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "zh-CN", "en-US"]),
            Locale::ZhCn
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "zh_Hant_TW.UTF-8", "ja-JP"]),
            Locale::ZhTw
        );
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "ja_JP.UTF-8", "zh-CN"]),
            Locale::JaJp
        );
        assert_eq!(
            Locale::from_preferred_tags(["pt-BR", "ko-KR"]),
            Locale::KoKr
        );
        assert_eq!(
            Locale::from_preferred_tags(["it-IT", "en-GB", "zh-CN"]),
            Locale::EnUs
        );
        assert_eq!(
            Locale::from_preferred_tags(["es-ES", "pt-BR"]),
            Locale::EnUs
        );
        assert_eq!(
            Locale::from_preferred_tags(std::iter::empty::<&str>()),
            Locale::EnUs
        );
    }

    #[test]
    fn from_system_and_resolve_tag_or_system_honor_unbound_locale_override() {
        use std::sync::Mutex;

        static ENV_LOCK: Mutex<()> = Mutex::new(());
        struct EnvGuard(Option<String>);
        impl EnvGuard {
            fn set(val: &str) -> Self {
                let prev = std::env::var("UNBOUND_LOCALE").ok();
                // SAFETY: 测试内通过互斥锁串行化环境变量写入，并在 Drop 时恢复原值。
                unsafe {
                    std::env::set_var("UNBOUND_LOCALE", val);
                }
                Self(prev)
            }
        }
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                match &self.0 {
                    Some(prev) => {
                        // SAFETY: 还原测试前环境变量状态。
                        unsafe {
                            std::env::set_var("UNBOUND_LOCALE", prev);
                        }
                    }
                    None => {
                        // SAFETY: 清理测试写入的环境变量。
                        unsafe {
                            std::env::remove_var("UNBOUND_LOCALE");
                        }
                    }
                }
            }
        }

        let _lock = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let _guard = EnvGuard::set("fr-FR:zh_CN.UTF-8");

        assert_eq!(AUTO_LOCALE_TAG, "auto");
        assert_eq!(Locale::from_system(), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system(AUTO_LOCALE_TAG), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("AUTO"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("system"), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("  System  "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system(""), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("   "), Locale::ZhCn);
        assert_eq!(Locale::resolve_tag_or_system("ja-JP"), Locale::JaJp);
        assert_eq!(Locale::resolve_tag_or_system("en-US"), Locale::EnUs);
    }

    #[test]
    fn builtin_widget_i18n_auto_injects_and_respects_caller_override() {
        let default_pp = unbound_widgets::PathPickerDesc::directory("C:/App");
        assert!(!default_pp.has_custom_labels());
        let custom_pp = unbound_widgets::PathPickerDesc::directory("C:/App").with_labels(
            unbound_widgets::PathPickerLabels {
                browse_label: "Pick...".to_owned(),
                ..unbound_widgets::PathPickerLabels::default()
            },
        );
        assert!(custom_pp.has_custom_labels());
        assert_eq!(custom_pp.effective_browse_label(), "Pick...");

        assert_eq!(
            unbound_widgets::PathPickerLabels::for_locale(Locale::DeDe).browse_label,
            "Durchsuchen..."
        );
        assert_eq!(
            unbound_widgets::PathPickerLabels::for_locale(Locale::FrFr).browse_label,
            "Parcourir..."
        );
        assert_eq!(
            unbound_widgets::BuiltinWidgetLabels::for_locale(Locale::ZhCn).cancel,
            "取消"
        );
        assert_eq!(
            unbound_widgets::WindowCaptionLabels::for_locale(Locale::ZhCn).close,
            "关闭窗口"
        );

        let tb = unbound_widgets::TitleBarDesc::new("Demo");
        assert!(!tb.has_custom_caption_labels());
        let tb_custom = tb.caption_labels(unbound_widgets::WindowCaptionLabels::new().close("X"));
        assert!(tb_custom.has_custom_caption_labels());

        let cb = unbound_widgets::CopyButtonDesc::new(unbound_math::Rect::ZERO);
        assert!(!cb.has_custom_labels());
        let cb_loc = cb.with_locale(Locale::JaJp);
        assert!(cb_loc.has_custom_labels());
        assert_eq!(cb_loc.label, "コピー");

        let sf = unbound_widgets::SchemaFormDesc::new(unbound_math::Rect::ZERO, Vec::new());
        assert!(!sf.has_custom_inheritance_labels());
        let sf_loc = sf.with_locale(Locale::ZhCn);
        assert!(sf_loc.has_custom_inheritance_labels());
        assert_eq!(sf_loc.inheritance_labels.overridden, "已覆写");

        let pf = unbound_widgets::PerfStatusBarItemDesc::new(
            unbound_widgets::PerformanceSnapshot::default(),
        );
        assert!(!pf.has_custom_labels());
        let pf_loc = pf.with_locale(Locale::DeDe);
        assert!(pf_loc.has_custom_labels());
        assert_eq!(pf_loc.labels.title, "Leistungsmonitor");

        let ad = unbound_widgets::AlertDialogDesc::new(unbound_math::Rect::ZERO, "T");
        assert!(!ad.has_custom_actions());
        let ad_loc = ad.with_locale(Locale::FrFr);
        assert!(ad_loc.has_custom_actions());
        assert_eq!(ad_loc.cancel_label, "Annuler");
        assert_eq!(ad_loc.confirm_label, "Confirmer");

        let pc = unbound_widgets::PopconfirmDesc::new(unbound_math::Rect::ZERO, "T");
        assert!(!pc.has_custom_actions());
        let pc_loc = pc.with_locale(Locale::KoKr);
        assert!(pc_loc.has_custom_actions());
        assert_eq!(pc_loc.cancel_label, "취소");
    }

    #[test]
    fn drag_hud_labels_cover_all_locales_non_empty_and_preserve_placeholders() {
        for locale in Locale::ALL {
            let l = drag_hud_labels(locale);
            for field in [
                &l.drop_blocked,
                &l.external_drop_blocked,
                &l.blocked_by_process,
                &l.import_blocked,
                &l.effect_drag,
                &l.effect_copy,
                &l.effect_move,
                &l.effect_link,
                &l.single_item,
                &l.multiple_items,
                &l.to_target,
                &l.to_process,
                &l.hold_to_confirm,
                &l.ready_to_drop,
                &l.import_named,
                &l.import_single_file,
                &l.import_multiple_files,
                &l.elevated_generic_primary,
                &l.elevated_generic_secondary,
                &l.default_tab_intent,
                &l.blocked_tab_intent,
                &l.copy_badge,
                &l.hint_unpinned,
                &l.hint_singleton_copy_blocked,
                &l.hint_alt_nest,
                &l.hint_ctrl_copy,
                &l.hint_level_step,
                &l.hint_esc_cancel,
                &l.import_folder_named,
                &l.import_single_folder,
                &l.import_multiple_folders,
                &l.import_file_named,
                &l.import_mixed_entries,
                &l.import_named_more,
                &l.import_text_preview,
                &l.import_text_generic,
                &l.import_url_preview,
                &l.import_url_generic,
                &l.import_image_sized,
                &l.import_image_generic,
                &l.import_unknown_items,
            ] {
                assert!(
                    !field.trim().is_empty(),
                    "drag_hud_labels({locale:?}) must not contain empty fields"
                );
            }
            assert!(l.blocked_by_process.contains("{process}"));
            assert!(l.multiple_items.contains("{count}"));
            assert!(l.to_target.contains("{target}"));
            assert!(l.to_process.contains("{process}"));
            assert!(l.import_named.contains("{name}"));
            assert!(l.import_multiple_files.contains("{count}"));
            assert!(l.blocked_tab_intent.contains("{intent}"));
            assert!(l.import_folder_named.contains("{name}"));
            assert!(l.import_multiple_folders.contains("{count}"));
            assert!(l.import_file_named.contains("{name}"));
            assert!(l.import_mixed_entries.contains("{folders}"));
            assert!(l.import_mixed_entries.contains("{files}"));
            assert!(l.import_named_more.contains("{name}"));
            assert!(l.import_named_more.contains("{rest}"));
            assert!(l.import_text_preview.contains("{preview}"));
            assert!(l.import_url_preview.contains("{url}"));
            assert!(l.import_image_sized.contains("{width}"));
            assert!(l.import_image_sized.contains("{height}"));
            assert!(l.import_unknown_items.contains("{count}"));
        }
    }

    #[test]
    fn path_picker_labels_cover_all_locales_drop_guidance_and_rejections() {
        for locale in Locale::ALL {
            let l = path_picker_labels(locale);
            for field in [
                &l.placeholder_directory,
                &l.placeholder_file,
                &l.placeholder_save_file,
                &l.browse_label,
                &l.browse_tooltip,
                &l.error_empty,
                &l.error_control_character,
                &l.error_invalid_character,
                &l.error_trailing_dot_or_space,
                &l.error_reserved_device_name,
                &l.drop_standby_directory,
                &l.drop_standby_file,
                &l.drop_standby_save_file,
                &l.drop_release_directory,
                &l.drop_release_file,
                &l.drop_release_save_file,
                &l.drop_reject_multiple_directory,
                &l.drop_reject_multiple_file,
                &l.drop_reject_requires_directory,
                &l.drop_reject_requires_file,
                &l.drop_reject_unsupported_extension,
                &l.drop_reject_non_local,
            ] {
                assert!(
                    !field.trim().is_empty(),
                    "path_picker_labels({locale:?}) must not contain empty fields"
                );
            }
            assert!(
                l.drop_reject_unsupported_extension.contains("{extensions}"),
                "path_picker_labels({locale:?}) must keep {{extensions}} placeholder"
            );
            let formatted = l.format_drop_rejection(
                unbound_widgets::PathPickerMode::File,
                &unbound_widgets::PathPickerDropRejection::UnsupportedExtension(vec![
                    "png".to_owned(),
                    "jpg".to_owned(),
                ]),
            );
            assert!(formatted.contains(".png, .jpg"));
        }
    }
}
