//! lang-allow: 内置组件七语种（en-US/zh-CN/zh-TW/ja-JP/ko-KR/de-DE/fr-FR）静态本地化文案表
//!
//! 为 `unbound-widgets` 内置组件提供零重依赖的多语种默认文案表，
//! 以 [`Locale::EnUs`] 为最终回退语种，并保持调用方显式覆写（`.with_labels(...)` 等）优先。

pub use unbound_theme::{Locale, global_locale, set_global_locale};

use crate::drag_hud::DragHudLabels;
use crate::panel_stack::PanelStackLabels;
use crate::path_picker::PathPickerLabels;
use crate::performance_monitor::PerfStatusLabels;
use crate::reorder::ReorderMenuLabels;
use crate::schema_form::SchemaInheritanceLabels;
use crate::shortcut_manager::ShortcutManagerLabels;
use crate::title_bar::WindowCaptionLabels;
use crate::update_banner::UpdateBannerLabels;

/// 内置通用交互 chrome 文案表（零堆分配、`Copy`）。
///
/// 覆盖弹窗/气泡/通知/输入框/属性网格等内置控件的通用默认动作与无障碍标签：
/// `"OK"` / `"Cancel"` / `"Confirm"` / `"Copy"` / `"Copied"` / `"Close"` /
/// `"Dismiss"` / `"Clear"` / `"Reset"` / `"Retry"` / `"Browse..."`。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct BuiltinWidgetLabels {
    /// 通用“确定”按钮文案。
    pub ok: &'static str,
    /// 通用“取消”按钮文案。
    pub cancel: &'static str,
    /// 通用“确认”按钮文案。
    pub confirm: &'static str,
    /// 通用“复制”按钮/无障碍文案。
    pub copy: &'static str,
    /// 通用“已复制”成功态反馈文案。
    pub copied: &'static str,
    /// 通用“关闭”按钮/无障碍文案。
    pub close: &'static str,
    /// 通用“忽略/关闭通知”无障碍文案。
    pub dismiss: &'static str,
    /// 通用“清除”无障碍文案。
    pub clear: &'static str,
    /// 通用“重置”按钮/无障碍文案。
    pub reset: &'static str,
    /// 通用“重试”按钮文案。
    pub retry: &'static str,
    /// 通用“浏览...”按钮文案。
    pub browse: &'static str,
}

impl Default for BuiltinWidgetLabels {
    fn default() -> Self {
        Self::for_locale(Locale::EnUs)
    }
}

impl BuiltinWidgetLabels {
    /// 按指定 [`Locale`] 返回内置通用文案表。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self {
                ok: "OK",
                cancel: "Cancel",
                confirm: "Confirm",
                copy: "Copy",
                copied: "Copied",
                close: "Close",
                dismiss: "Dismiss",
                clear: "Clear",
                reset: "Reset",
                retry: "Retry",
                browse: "Browse...",
            },
            Locale::ZhCn => Self {
                ok: "确定",
                cancel: "取消",
                confirm: "确认",
                copy: "复制",
                copied: "已复制",
                close: "关闭",
                dismiss: "关闭",
                clear: "清除",
                reset: "重置",
                retry: "重试",
                browse: "浏览...",
            },
            Locale::ZhTw => Self {
                ok: "確定",
                cancel: "取消",
                confirm: "確認",
                copy: "複製",
                copied: "已複製",
                close: "關閉",
                dismiss: "關閉",
                clear: "清除",
                reset: "重設",
                retry: "重試",
                browse: "瀏覽...",
            },
            Locale::JaJp => Self {
                ok: "OK",
                cancel: "キャンセル",
                confirm: "確認",
                copy: "コピー",
                copied: "コピーしました",
                close: "閉じる",
                dismiss: "閉じる",
                clear: "クリア",
                reset: "リセット",
                retry: "再試行",
                browse: "参照...",
            },
            Locale::KoKr => Self {
                ok: "확인",
                cancel: "취소",
                confirm: "확인",
                copy: "복사",
                copied: "복사됨",
                close: "닫기",
                dismiss: "닫기",
                clear: "지우기",
                reset: "재설정",
                retry: "다시 시도",
                browse: "찾아보기...",
            },
            Locale::DeDe => Self {
                ok: "OK",
                cancel: "Abbrechen",
                confirm: "Bestätigen",
                copy: "Kopieren",
                copied: "Kopiert",
                close: "Schließen",
                dismiss: "Schließen",
                clear: "Löschen",
                reset: "Zurücksetzen",
                retry: "Erneut versuchen",
                browse: "Durchsuchen...",
            },
            Locale::FrFr => Self {
                ok: "OK",
                cancel: "Annuler",
                confirm: "Confirmer",
                copy: "Copier",
                copied: "Copié",
                close: "Fermer",
                dismiss: "Fermer",
                clear: "Effacer",
                reset: "Réinitialiser",
                retry: "Réessayer",
                browse: "Parcourir...",
            },
        }
    }

    /// 读取当前全局激活 [`Locale`] 对应的内置通用文案表。
    #[must_use]
    pub fn current() -> Self {
        Self::for_locale(global_locale())
    }
}

impl PathPickerLabels {
    /// 返回指定 [`Locale`] 对应的内置路径选择器本地化文案表（英文为最终回退）。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                placeholder_directory: "选择文件夹...".to_owned(),
                placeholder_file: "选择文件...".to_owned(),
                placeholder_save_file: "另存为...".to_owned(),
                browse_label: "浏览...".to_owned(),
                browse_tooltip: "浏览...".to_owned(),
                error_empty: "路径不能为空".to_owned(),
                error_control_character: "路径包含控制字符".to_owned(),
                error_invalid_character: "路径包含非法字符“{ch}”".to_owned(),
                error_trailing_dot_or_space: "路径分段不能以空格或点号结尾".to_owned(),
                error_reserved_device_name: "路径包含保留设备名“{name}”".to_owned(),
                error_incomplete_drive_path: "盘符路径缺少根分隔符（例如 C:\\）".to_owned(),
                error_incomplete_unc_path:
                    "网络路径必须包含服务器名和共享名（例如 \\\\server\\share）".to_owned(),
                error_not_absolute: "请输入完整路径（例如 C:\\folder 或 /path）".to_owned(),
                error_trailing_separator_for_file: "文件路径不能以路径分隔符结尾".to_owned(),
                error_unsupported_extension: "不支持的文件扩展名（{extensions}）".to_owned(),
                drop_standby_directory: "拖入文件夹到此处".to_owned(),
                drop_standby_file: "拖入文件到此处".to_owned(),
                drop_standby_save_file: "拖入目标文件到此处".to_owned(),
                drop_release_directory: "松开以填入文件夹路径".to_owned(),
                drop_release_file: "松开以填入文件路径".to_owned(),
                drop_release_save_file: "松开以填入目标路径".to_owned(),
                drop_reject_multiple_directory: "仅支持拖入单个文件夹".to_owned(),
                drop_reject_multiple_file: "仅支持拖入单个文件".to_owned(),
                drop_reject_requires_directory: "请拖入文件夹".to_owned(),
                drop_reject_requires_file: "请拖入文件".to_owned(),
                drop_reject_unsupported_extension: "不支持的文件格式（{extensions}）".to_owned(),
                drop_reject_non_local: "仅支持本地文件或文件夹".to_owned(),
            },
            Locale::ZhTw => Self {
                placeholder_directory: "選擇資料夾...".to_owned(),
                placeholder_file: "選擇檔案...".to_owned(),
                placeholder_save_file: "另存新檔...".to_owned(),
                browse_label: "瀏覽...".to_owned(),
                browse_tooltip: "瀏覽...".to_owned(),
                error_empty: "路徑不能為空".to_owned(),
                error_control_character: "路徑包含控制字元".to_owned(),
                error_invalid_character: "路徑包含無效字元「{ch}」".to_owned(),
                error_trailing_dot_or_space: "路徑區段不能以空白或句點結尾".to_owned(),
                error_reserved_device_name: "路徑包含保留裝置名稱「{name}」".to_owned(),
                error_incomplete_drive_path: "磁碟機路徑缺少根分隔符號（例如 C:\\）".to_owned(),
                error_incomplete_unc_path:
                    "網路路徑必須包含伺服器名稱與共用名稱（例如 \\\\server\\share）".to_owned(),
                error_not_absolute: "請輸入完整路徑（例如 C:\\folder 或 /path）".to_owned(),
                error_trailing_separator_for_file: "檔案路徑不能以路徑分隔符號結尾".to_owned(),
                error_unsupported_extension: "不支援的副檔名（{extensions}）".to_owned(),
                drop_standby_directory: "拖放資料夾至此處".to_owned(),
                drop_standby_file: "拖放檔案至此處".to_owned(),
                drop_standby_save_file: "拖放目標檔案至此處".to_owned(),
                drop_release_directory: "放開以填入資料夾路徑".to_owned(),
                drop_release_file: "放開以填入檔案路徑".to_owned(),
                drop_release_save_file: "放開以填入目標路徑".to_owned(),
                drop_reject_multiple_directory: "僅支援拖放單一資料夾".to_owned(),
                drop_reject_multiple_file: "僅支援拖放單一檔案".to_owned(),
                drop_reject_requires_directory: "請拖放資料夾".to_owned(),
                drop_reject_requires_file: "請拖放檔案".to_owned(),
                drop_reject_unsupported_extension: "不支援的檔案格式（{extensions}）".to_owned(),
                drop_reject_non_local: "僅支援本機檔案或資料夾".to_owned(),
            },
            Locale::JaJp => Self {
                placeholder_directory: "フォルダーを選択...".to_owned(),
                placeholder_file: "ファイルを選択...".to_owned(),
                placeholder_save_file: "名前を付けて保存...".to_owned(),
                browse_label: "参照...".to_owned(),
                browse_tooltip: "参照...".to_owned(),
                error_empty: "パスを入力してください".to_owned(),
                error_control_character: "パスに制御文字が含まれています".to_owned(),
                error_invalid_character: "パスに無効な文字「{ch}」が含まれています".to_owned(),
                error_trailing_dot_or_space:
                    "パスセグメントの末尾に空白またはピリオドは使用できません".to_owned(),
                error_reserved_device_name: "パスに予約済みデバイス名「{name}」が含まれています"
                    .to_owned(),
                error_incomplete_drive_path:
                    "ドライブパスにはルート区切り文字が必要です（例: C:\\）".to_owned(),
                error_incomplete_unc_path:
                    "ネットワークパスにはサーバー名と共有名が必要です（例: \\\\server\\share）"
                        .to_owned(),
                error_not_absolute:
                    "完全なパスを入力してください（例: C:\\folder または /path）".to_owned(),
                error_trailing_separator_for_file: "ファイルパスは区切り文字で終えることはできません"
                    .to_owned(),
                error_unsupported_extension: "非対応のファイル拡張子です（{extensions}）"
                    .to_owned(),
                drop_standby_directory: "ここにフォルダーをドロップ".to_owned(),
                drop_standby_file: "ここにファイルをドロップ".to_owned(),
                drop_standby_save_file: "ここに保存先ファイルをドロップ".to_owned(),
                drop_release_directory: "離してフォルダーパスを入力".to_owned(),
                drop_release_file: "離してファイルパスを入力".to_owned(),
                drop_release_save_file: "離して保存先パスを入力".to_owned(),
                drop_reject_multiple_directory: "単一のフォルダーのみ対応しています".to_owned(),
                drop_reject_multiple_file: "単一のファイルのみ対応しています".to_owned(),
                drop_reject_requires_directory: "フォルダーをドロップしてください".to_owned(),
                drop_reject_requires_file: "ファイルをドロップしてください".to_owned(),
                drop_reject_unsupported_extension: "非対応のファイル形式です（{extensions}）"
                    .to_owned(),
                drop_reject_non_local: "ローカルファイルまたはフォルダーのみ対応しています"
                    .to_owned(),
            },
            Locale::KoKr => Self {
                placeholder_directory: "폴더 선택...".to_owned(),
                placeholder_file: "파일 선택...".to_owned(),
                placeholder_save_file: "다른 이름으로 저장...".to_owned(),
                browse_label: "찾아보기...".to_owned(),
                browse_tooltip: "찾아보기...".to_owned(),
                error_empty: "경로는 비워 둘 수 없습니다".to_owned(),
                error_control_character: "경로에 제어 문자가 포함되어 있습니다".to_owned(),
                error_invalid_character: "경로에 잘못된 문자 '{ch}'이(가) 포함되어 있습니다"
                    .to_owned(),
                error_trailing_dot_or_space: "경로 세그먼트는 공백이나 마침표로 끝날 수 없습니다"
                    .to_owned(),
                error_reserved_device_name:
                    "경로에 예약된 장치 이름 '{name}'이(가) 포함되어 있습니다".to_owned(),
                error_incomplete_drive_path:
                    "드라이브 경로에는 루트 구분 기호가 필요합니다 (예: C:\\)".to_owned(),
                error_incomplete_unc_path:
                    "네트워크 경로에는 서버 및 공유 이름이 포함되어야 합니다 (예: \\\\server\\share)"
                        .to_owned(),
                error_not_absolute:
                    "전체 경로를 입력하세요 (예: C:\\folder 또는 /path)".to_owned(),
                error_trailing_separator_for_file: "파일 경로는 경로 구분 기호로 끝날 수 없습니다"
                    .to_owned(),
                error_unsupported_extension: "지원되지 않는 파일 확장자입니다 ({extensions})"
                    .to_owned(),
                drop_standby_directory: "여기에 폴더를 놓으세요".to_owned(),
                drop_standby_file: "여기에 파일을 놓으세요".to_owned(),
                drop_standby_save_file: "여기에 대상 파일을 놓으세요".to_owned(),
                drop_release_directory: "놓아서 폴더 경로 입력".to_owned(),
                drop_release_file: "놓아서 파일 경로 입력".to_owned(),
                drop_release_save_file: "놓아서 대상 경로 입력".to_owned(),
                drop_reject_multiple_directory: "단일 폴더만 지원됩니다".to_owned(),
                drop_reject_multiple_file: "단일 파일만 지원됩니다".to_owned(),
                drop_reject_requires_directory: "폴더를 놓아주세요".to_owned(),
                drop_reject_requires_file: "파일을 놓아주세요".to_owned(),
                drop_reject_unsupported_extension: "지원되지 않는 파일 형식입니다 ({extensions})"
                    .to_owned(),
                drop_reject_non_local: "로컬 파일 또는 폴더만 지원됩니다".to_owned(),
            },
            Locale::DeDe => Self {
                placeholder_directory: "Ordner auswählen...".to_owned(),
                placeholder_file: "Datei auswählen...".to_owned(),
                placeholder_save_file: "Datei speichern unter...".to_owned(),
                browse_label: "Durchsuchen...".to_owned(),
                browse_tooltip: "Durchsuchen...".to_owned(),
                error_empty: "Der Pfad darf nicht leer sein".to_owned(),
                error_control_character: "Der Pfad enthält Steuerzeichen".to_owned(),
                error_invalid_character: "Der Pfad enthält das ungültige Zeichen '{ch}'".to_owned(),
                error_trailing_dot_or_space:
                    "Ein Pfadabschnitt darf nicht mit einem Leerzeichen oder Punkt enden".to_owned(),
                error_reserved_device_name:
                    "Der Pfad enthält den reservierten Gerätenamen '{name}'".to_owned(),
                error_incomplete_drive_path:
                    "Laufwerkspfad benötigt ein Trennzeichen (z. B. C:\\)".to_owned(),
                error_incomplete_unc_path:
                    "Netzwerkpfad muss Server- und Freigabenamen enthalten (z. B. \\\\server\\share)"
                        .to_owned(),
                error_not_absolute:
                    "Bitte einen vollständigen Pfad eingeben (z. B. C:\\folder oder /path)"
                        .to_owned(),
                error_trailing_separator_for_file:
                    "Dateipfad darf nicht mit einem Trennzeichen enden".to_owned(),
                error_unsupported_extension: "Nicht unterstützte Dateierweiterung ({extensions})"
                    .to_owned(),
                drop_standby_directory: "Ordner hier ablegen".to_owned(),
                drop_standby_file: "Datei hier ablegen".to_owned(),
                drop_standby_save_file: "Zieldatei hier ablegen".to_owned(),
                drop_release_directory: "Loslassen für Ordnerpfad".to_owned(),
                drop_release_file: "Loslassen für Dateipfad".to_owned(),
                drop_release_save_file: "Loslassen für Zielpfad".to_owned(),
                drop_reject_multiple_directory: "Nur ein einzelner Ordner wird unterstützt"
                    .to_owned(),
                drop_reject_multiple_file: "Nur eine einzelne Datei wird unterstützt".to_owned(),
                drop_reject_requires_directory: "Bitte einen Ordner ablegen".to_owned(),
                drop_reject_requires_file: "Bitte eine Datei ablegen".to_owned(),
                drop_reject_unsupported_extension: "Nicht unterstütztes Format ({extensions})"
                    .to_owned(),
                drop_reject_non_local: "Nur lokale Dateien oder Ordner werden unterstützt"
                    .to_owned(),
            },
            Locale::FrFr => Self {
                placeholder_directory: "Sélectionner un dossier...".to_owned(),
                placeholder_file: "Sélectionner un fichier...".to_owned(),
                placeholder_save_file: "Enregistrer sous...".to_owned(),
                browse_label: "Parcourir...".to_owned(),
                browse_tooltip: "Parcourir...".to_owned(),
                error_empty: "Le chemin ne peut pas être vide".to_owned(),
                error_control_character: "Le chemin contient des caractères de contrôle".to_owned(),
                error_invalid_character: "Le chemin contient un caractère non valide « {ch} »"
                    .to_owned(),
                error_trailing_dot_or_space:
                    "Un segment de chemin ne peut pas se terminer par un espace ou un point"
                        .to_owned(),
                error_reserved_device_name:
                    "Le chemin contient un nom de périphérique réservé « {name} »".to_owned(),
                error_incomplete_drive_path:
                    "Le chemin de lecteur doit inclure un séparateur racine (ex. C:\\)".to_owned(),
                error_incomplete_unc_path:
                    "Le chemin réseau doit inclure le serveur et le partage (ex. \\\\server\\share)"
                        .to_owned(),
                error_not_absolute:
                    "Veuillez saisir un chemin complet (ex. C:\\folder ou /path)".to_owned(),
                error_trailing_separator_for_file:
                    "Le chemin du fichier ne peut pas se terminer par un séparateur".to_owned(),
                error_unsupported_extension: "Extension de fichier non prise en charge ({extensions})"
                    .to_owned(),
                drop_standby_directory: "Déposer un dossier ici".to_owned(),
                drop_standby_file: "Déposer un fichier ici".to_owned(),
                drop_standby_save_file: "Déposer le fichier cible ici".to_owned(),
                drop_release_directory: "Relâcher pour remplir le chemin du dossier".to_owned(),
                drop_release_file: "Relâcher pour remplir le chemin du fichier".to_owned(),
                drop_release_save_file: "Relâcher pour remplir le chemin cible".to_owned(),
                drop_reject_multiple_directory: "Un seul dossier est pris en charge".to_owned(),
                drop_reject_multiple_file: "Un seul fichier est pris en charge".to_owned(),
                drop_reject_requires_directory: "Veuillez déposer un dossier".to_owned(),
                drop_reject_requires_file: "Veuillez déposer un fichier".to_owned(),
                drop_reject_unsupported_extension: "Format non pris en charge ({extensions})"
                    .to_owned(),
                drop_reject_non_local: "Seuls les fichiers ou dossiers locaux sont pris en charge"
                    .to_owned(),
            },
        }
    }
}

impl WindowCaptionLabels {
    /// 返回指定 [`Locale`] 对应的窗口控制按钮无障碍文案集合。
    #[must_use]
    pub const fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::new(),
            Locale::ZhCn => Self {
                minimize: "最小化窗口",
                maximize: "最大化窗口",
                restore: "还原窗口",
                close: "关闭窗口",
            },
            Locale::ZhTw => Self {
                minimize: "最小化視窗",
                maximize: "最大化視窗",
                restore: "還原視窗",
                close: "關閉視窗",
            },
            Locale::JaJp => Self {
                minimize: "ウィンドウを最小化",
                maximize: "ウィンドウを最大化",
                restore: "ウィンドウを元に戻す",
                close: "ウィンドウを閉じる",
            },
            Locale::KoKr => Self {
                minimize: "창 최소화",
                maximize: "창 최대화",
                restore: "창 복원",
                close: "창 닫기",
            },
            Locale::DeDe => Self {
                minimize: "Fenster minimieren",
                maximize: "Fenster maximieren",
                restore: "Fenster wiederherstellen",
                close: "Fenster schließen",
            },
            Locale::FrFr => Self {
                minimize: "Réduire la fenêtre",
                maximize: "Agrandir la fenêtre",
                restore: "Restaurer la fenêtre",
                close: "Fermer la fenêtre",
            },
        }
    }
}

impl DragHudLabels {
    /// 返回指定 [`Locale`] 对应的拖拽反馈 HUD 本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                drop_blocked: "无法放置".to_owned(),
                external_drop_blocked: "无法拖放到外部程序".to_owned(),
                blocked_by_process: "已被 {process} 阻止".to_owned(),
                import_blocked: "无法导入".to_owned(),
                effect_drag: "拖拽".to_owned(),
                effect_copy: "复制".to_owned(),
                effect_move: "移动".to_owned(),
                effect_link: "链接".to_owned(),
                single_item: "1 项".to_owned(),
                multiple_items: "{count} 项".to_owned(),
                to_target: "到 {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "按住以确认".to_owned(),
                ready_to_drop: "松开即可放置".to_owned(),
                import_named: "导入 {name}".to_owned(),
                import_single_file: "导入 1 个文件".to_owned(),
                import_multiple_files: "导入 {count} 个文件".to_owned(),
                elevated_generic_primary: "拖放文件以导入".to_owned(),
                elevated_generic_secondary: "管理员模式 (WM_DROPFILES)".to_owned(),
                default_tab_intent: "移动标签页".to_owned(),
                blocked_tab_intent: "已阻止：{intent}".to_owned(),
                copy_badge: "+ 复制".to_owned(),
                hint_unpinned: "已取消固定".to_owned(),
                hint_singleton_copy_blocked: "单例页不可复制，改为移动".to_owned(),
                hint_alt_nest: "Alt 嵌套".to_owned(),
                hint_ctrl_copy: "Ctrl 复制".to_owned(),
                hint_level_step: "滚轮/方向键 切层".to_owned(),
                hint_esc_cancel: "Esc 取消".to_owned(),
                import_folder_named: "文件夹: {name}".to_owned(),
                import_single_folder: "1 个文件夹".to_owned(),
                import_multiple_folders: "{count} 个文件夹".to_owned(),
                import_file_named: "文件: {name}".to_owned(),
                import_mixed_entries: "{folders} 个文件夹、{files} 个文件".to_owned(),
                import_named_more: "{name}（等 {rest} 项）".to_owned(),
                import_text_preview: "文本: {preview}".to_owned(),
                import_text_generic: "文本片段".to_owned(),
                import_url_preview: "链接: {url}".to_owned(),
                import_url_generic: "网页链接".to_owned(),
                import_image_sized: "图片 ({width}×{height})".to_owned(),
                import_image_generic: "图片".to_owned(),
                import_unknown_items: "{count} 个未知项目".to_owned(),
                keep_dragging_to_activate: "继续拖动以激活".to_owned(),
                release_to_cancel: "松开以取消".to_owned(),
                hold_to_confirm_destructive: "长按以确认高危操作".to_owned(),
            },
            Locale::ZhTw => Self {
                drop_blocked: "無法放置".to_owned(),
                external_drop_blocked: "無法拖放至外部程式".to_owned(),
                blocked_by_process: "已被 {process} 封鎖".to_owned(),
                import_blocked: "無法匯入".to_owned(),
                effect_drag: "拖曳".to_owned(),
                effect_copy: "複製".to_owned(),
                effect_move: "移動".to_owned(),
                effect_link: "連結".to_owned(),
                single_item: "1 項".to_owned(),
                multiple_items: "{count} 項".to_owned(),
                to_target: "至 {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "按住以確認".to_owned(),
                ready_to_drop: "放開即可放置".to_owned(),
                import_named: "匯入 {name}".to_owned(),
                import_single_file: "匯入 1 個檔案".to_owned(),
                import_multiple_files: "匯入 {count} 個檔案".to_owned(),
                elevated_generic_primary: "拖放檔案以匯入".to_owned(),
                elevated_generic_secondary: "系統管理員模式 (WM_DROPFILES)".to_owned(),
                default_tab_intent: "移動分頁".to_owned(),
                blocked_tab_intent: "已封鎖：{intent}".to_owned(),
                copy_badge: "+ 複製".to_owned(),
                hint_unpinned: "已取消釘選".to_owned(),
                hint_singleton_copy_blocked: "單例分頁無法複製，改為移動".to_owned(),
                hint_alt_nest: "Alt 巢狀".to_owned(),
                hint_ctrl_copy: "Ctrl 複製".to_owned(),
                hint_level_step: "滾輪/方向鍵 切層".to_owned(),
                hint_esc_cancel: "Esc 取消".to_owned(),
                import_folder_named: "資料夾: {name}".to_owned(),
                import_single_folder: "1 個資料夾".to_owned(),
                import_multiple_folders: "{count} 個資料夾".to_owned(),
                import_file_named: "檔案: {name}".to_owned(),
                import_mixed_entries: "{folders} 個資料夾、{files} 個檔案".to_owned(),
                import_named_more: "{name}（另 {rest} 項）".to_owned(),
                import_text_preview: "文字: {preview}".to_owned(),
                import_text_generic: "文字片段".to_owned(),
                import_url_preview: "連結: {url}".to_owned(),
                import_url_generic: "網頁連結".to_owned(),
                import_image_sized: "圖片 ({width}×{height})".to_owned(),
                import_image_generic: "圖片".to_owned(),
                import_unknown_items: "{count} 個未知項目".to_owned(),
                keep_dragging_to_activate: "繼續拖曳以啟用".to_owned(),
                release_to_cancel: "放開以取消".to_owned(),
                hold_to_confirm_destructive: "長按以確認高危操作".to_owned(),
            },
            Locale::JaJp => Self {
                drop_blocked: "ドロップ不可".to_owned(),
                external_drop_blocked: "外部アプリへドロップ不可".to_owned(),
                blocked_by_process: "{process} によりブロック".to_owned(),
                import_blocked: "インポート不可".to_owned(),
                effect_drag: "ドラッグ".to_owned(),
                effect_copy: "コピー".to_owned(),
                effect_move: "移動".to_owned(),
                effect_link: "リンク".to_owned(),
                single_item: "1 件".to_owned(),
                multiple_items: "{count} 件".to_owned(),
                to_target: "→ {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "長押しで確定".to_owned(),
                ready_to_drop: "離してドロップ".to_owned(),
                import_named: "{name} をインポート".to_owned(),
                import_single_file: "1 件のファイルをインポート".to_owned(),
                import_multiple_files: "{count} 件のファイルをインポート".to_owned(),
                elevated_generic_primary: "ファイルをドロップしてインポート".to_owned(),
                elevated_generic_secondary: "管理者モード (WM_DROPFILES)".to_owned(),
                default_tab_intent: "タブを移動".to_owned(),
                blocked_tab_intent: "ブロック: {intent}".to_owned(),
                copy_badge: "+ コピー".to_owned(),
                hint_unpinned: "ピン留め解除".to_owned(),
                hint_singleton_copy_blocked: "単一タブは複製不可のため移動".to_owned(),
                hint_alt_nest: "Alt 入れ子".to_owned(),
                hint_ctrl_copy: "Ctrl コピー".to_owned(),
                hint_level_step: "ホイール/矢印 階層".to_owned(),
                hint_esc_cancel: "Esc キャンセル".to_owned(),
                import_folder_named: "フォルダー: {name}".to_owned(),
                import_single_folder: "1 件のフォルダー".to_owned(),
                import_multiple_folders: "{count} 件のフォルダー".to_owned(),
                import_file_named: "ファイル: {name}".to_owned(),
                import_mixed_entries: "{folders} 個のフォルダー・{files} 個のファイル".to_owned(),
                import_named_more: "{name}（他 {rest} 件）".to_owned(),
                import_text_preview: "テキスト: {preview}".to_owned(),
                import_text_generic: "テキストスニペット".to_owned(),
                import_url_preview: "リンク: {url}".to_owned(),
                import_url_generic: "Web リンク".to_owned(),
                import_image_sized: "画像 ({width}×{height})".to_owned(),
                import_image_generic: "画像".to_owned(),
                import_unknown_items: "{count} 件の不明な項目".to_owned(),
                keep_dragging_to_activate: "ドラッグを続けて有効化".to_owned(),
                release_to_cancel: "離してキャンセル".to_owned(),
                hold_to_confirm_destructive: "長押しして危険な操作を確定".to_owned(),
            },
            Locale::KoKr => Self {
                drop_blocked: "놓기 차단됨".to_owned(),
                external_drop_blocked: "외부 앱으로 놓기 차단됨".to_owned(),
                blocked_by_process: "{process}에 의해 차단됨".to_owned(),
                import_blocked: "가져오기 차단됨".to_owned(),
                effect_drag: "드래그".to_owned(),
                effect_copy: "복사".to_owned(),
                effect_move: "이동".to_owned(),
                effect_link: "링크".to_owned(),
                single_item: "1개 항목".to_owned(),
                multiple_items: "{count}개 항목".to_owned(),
                to_target: "→ {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "길게 눌러 확인".to_owned(),
                ready_to_drop: "놓을 준비 완료".to_owned(),
                import_named: "{name} 가져오기".to_owned(),
                import_single_file: "파일 1개 가져오기".to_owned(),
                import_multiple_files: "파일 {count}개 가져오기".to_owned(),
                elevated_generic_primary: "파일을 놓아 가져오기".to_owned(),
                elevated_generic_secondary: "관리자 모드 (WM_DROPFILES)".to_owned(),
                default_tab_intent: "탭 이동".to_owned(),
                blocked_tab_intent: "차단됨: {intent}".to_owned(),
                copy_badge: "+ 복사".to_owned(),
                hint_unpinned: "고정 해제됨".to_owned(),
                hint_singleton_copy_blocked: "단일 탭은 복사 불가, 이동으로 전환".to_owned(),
                hint_alt_nest: "Alt 중첩".to_owned(),
                hint_ctrl_copy: "Ctrl 복사".to_owned(),
                hint_level_step: "휠/화살표 단계".to_owned(),
                hint_esc_cancel: "Esc 취소".to_owned(),
                import_folder_named: "폴더: {name}".to_owned(),
                import_single_folder: "폴더 1개".to_owned(),
                import_multiple_folders: "폴더 {count}개".to_owned(),
                import_file_named: "파일: {name}".to_owned(),
                import_mixed_entries: "폴더 {folders}개, 파일 {files}개".to_owned(),
                import_named_more: "{name} (외 {rest}개)".to_owned(),
                import_text_preview: "텍스트: {preview}".to_owned(),
                import_text_generic: "텍스트 스니펫".to_owned(),
                import_url_preview: "링크: {url}".to_owned(),
                import_url_generic: "웹 링크".to_owned(),
                import_image_sized: "이미지 ({width}×{height})".to_owned(),
                import_image_generic: "이미지".to_owned(),
                import_unknown_items: "알 수 없는 항목 {count}개".to_owned(),
                keep_dragging_to_activate: "계속 드래그하여 활성화".to_owned(),
                release_to_cancel: "놓아서 취소".to_owned(),
                hold_to_confirm_destructive: "길게 눌러 위험한 작업 확인".to_owned(),
            },
            Locale::DeDe => Self {
                drop_blocked: "Ablegen blockiert".to_owned(),
                external_drop_blocked: "Externes Ablegen blockiert".to_owned(),
                blocked_by_process: "Blockiert von {process}".to_owned(),
                import_blocked: "Import blockiert".to_owned(),
                effect_drag: "Ziehen".to_owned(),
                effect_copy: "Kopieren".to_owned(),
                effect_move: "Verschieben".to_owned(),
                effect_link: "Verknüpfen".to_owned(),
                single_item: "1 Element".to_owned(),
                multiple_items: "{count} Elemente".to_owned(),
                to_target: "nach {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "Gedrückt halten zum Bestätigen".to_owned(),
                ready_to_drop: "Zum Ablegen loslassen".to_owned(),
                import_named: "{name} importieren".to_owned(),
                import_single_file: "1 Datei importieren".to_owned(),
                import_multiple_files: "{count} Dateien importieren".to_owned(),
                elevated_generic_primary: "Dateien zum Importieren ablegen".to_owned(),
                elevated_generic_secondary: "Erhöhter Modus (WM_DROPFILES)".to_owned(),
                default_tab_intent: "Tab verschieben".to_owned(),
                blocked_tab_intent: "Blockiert: {intent}".to_owned(),
                copy_badge: "+ Kopieren".to_owned(),
                hint_unpinned: "Gelöst".to_owned(),
                hint_singleton_copy_blocked: "Einzel-Tab nicht kopierbar; wird verschoben"
                    .to_owned(),
                hint_alt_nest: "Alt Verschachteln".to_owned(),
                hint_ctrl_copy: "Strg Kopieren".to_owned(),
                hint_level_step: "Rad/Pfeile Ebene".to_owned(),
                hint_esc_cancel: "Esc Abbrechen".to_owned(),
                import_folder_named: "Ordner: {name}".to_owned(),
                import_single_folder: "1 Ordner".to_owned(),
                import_multiple_folders: "{count} Ordner".to_owned(),
                import_file_named: "Datei: {name}".to_owned(),
                import_mixed_entries: "{folders} Ordner, {files} Dateien".to_owned(),
                import_named_more: "{name} (+{rest} weitere)".to_owned(),
                import_text_preview: "Text: {preview}".to_owned(),
                import_text_generic: "Textausschnitt".to_owned(),
                import_url_preview: "Link: {url}".to_owned(),
                import_url_generic: "Weblink".to_owned(),
                import_image_sized: "Bild ({width}×{height})".to_owned(),
                import_image_generic: "Bild".to_owned(),
                import_unknown_items: "{count} unbekannte Elemente".to_owned(),
                keep_dragging_to_activate: "Weiterziehen zum Aktivieren".to_owned(),
                release_to_cancel: "Loslassen zum Abbrechen".to_owned(),
                hold_to_confirm_destructive: "Gedrückt halten für kritische Aktion".to_owned(),
            },
            Locale::FrFr => Self {
                drop_blocked: "Dépôt bloqué".to_owned(),
                external_drop_blocked: "Dépôt externe bloqué".to_owned(),
                blocked_by_process: "Bloqué par {process}".to_owned(),
                import_blocked: "Importation bloquée".to_owned(),
                effect_drag: "Glisser".to_owned(),
                effect_copy: "Copier".to_owned(),
                effect_move: "Déplacer".to_owned(),
                effect_link: "Lier".to_owned(),
                single_item: "1 élément".to_owned(),
                multiple_items: "{count} éléments".to_owned(),
                to_target: "vers {target}".to_owned(),
                to_process: "-> {process}".to_owned(),
                hold_to_confirm: "Maintenir pour confirmer".to_owned(),
                ready_to_drop: "Relâcher pour déposer".to_owned(),
                import_named: "Importer {name}".to_owned(),
                import_single_file: "Importer 1 fichier".to_owned(),
                import_multiple_files: "Importer {count} fichiers".to_owned(),
                elevated_generic_primary: "Déposer des fichiers à importer".to_owned(),
                elevated_generic_secondary: "Mode élevé (WM_DROPFILES)".to_owned(),
                default_tab_intent: "Déplacer l'onglet".to_owned(),
                blocked_tab_intent: "Bloqué : {intent}".to_owned(),
                copy_badge: "+ Copier".to_owned(),
                hint_unpinned: "Détaché".to_owned(),
                hint_singleton_copy_blocked: "Onglet unique non copiable ; déplacement à la place"
                    .to_owned(),
                hint_alt_nest: "Alt Imbriquer".to_owned(),
                hint_ctrl_copy: "Ctrl Copier".to_owned(),
                hint_level_step: "Molette/Flèches Niveau".to_owned(),
                hint_esc_cancel: "Échap Annuler".to_owned(),
                import_folder_named: "Dossier : {name}".to_owned(),
                import_single_folder: "1 dossier".to_owned(),
                import_multiple_folders: "{count} dossiers".to_owned(),
                import_file_named: "Fichier : {name}".to_owned(),
                import_mixed_entries: "{folders} dossiers, {files} fichiers".to_owned(),
                import_named_more: "{name} (+{rest} autres)".to_owned(),
                import_text_preview: "Texte : {preview}".to_owned(),
                import_text_generic: "Extrait de texte".to_owned(),
                import_url_preview: "Lien : {url}".to_owned(),
                import_url_generic: "Lien Web".to_owned(),
                import_image_sized: "Image ({width}×{height})".to_owned(),
                import_image_generic: "Image".to_owned(),
                import_unknown_items: "{count} éléments inconnus".to_owned(),
                keep_dragging_to_activate: "Continuer à glisser pour activer".to_owned(),
                release_to_cancel: "Relâcher pour annuler".to_owned(),
                hold_to_confirm_destructive: "Maintenir pour confirmer l'action critique"
                    .to_owned(),
            },
        }
    }
}

impl ReorderMenuLabels {
    /// 返回指定 [`Locale`] 对应的排序右键菜单本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                insert_separator_above: "在上方插入分隔线".to_owned(),
                insert_separator_below: "在下方插入分隔线".to_owned(),
                move_into_new_group: "移入新建分组".to_owned(),
                remove_from_group: "移出分组".to_owned(),
                new_group: "新建分组".to_owned(),
                add_separator: "新增分隔线".to_owned(),
                rename_group: "重命名分组".to_owned(),
                ungroup: "解散分组".to_owned(),
                delete_separator: "删除分隔线".to_owned(),
                reset_to_default: "恢复默认排序".to_owned(),
                default_group_title: "新建分组".to_owned(),
            },
            Locale::ZhTw => Self {
                insert_separator_above: "在上方插入分隔線".to_owned(),
                insert_separator_below: "在下方插入分隔線".to_owned(),
                move_into_new_group: "移入新建群組".to_owned(),
                remove_from_group: "移出群組".to_owned(),
                new_group: "新建群組".to_owned(),
                add_separator: "新增分隔線".to_owned(),
                rename_group: "重新命名群組".to_owned(),
                ungroup: "解散群組".to_owned(),
                delete_separator: "刪除分隔線".to_owned(),
                reset_to_default: "還原預設排序".to_owned(),
                default_group_title: "新建群組".to_owned(),
            },
            Locale::JaJp => Self {
                insert_separator_above: "上に区切り線を挿入".to_owned(),
                insert_separator_below: "下に区切り線を挿入".to_owned(),
                move_into_new_group: "新しいグループへ移動".to_owned(),
                remove_from_group: "グループから外す".to_owned(),
                new_group: "新しいグループ".to_owned(),
                add_separator: "区切り線を追加".to_owned(),
                rename_group: "グループ名を変更".to_owned(),
                ungroup: "グループ解除".to_owned(),
                delete_separator: "区切り線を削除".to_owned(),
                reset_to_default: "既定の順序に戻す".to_owned(),
                default_group_title: "新しいグループ".to_owned(),
            },
            Locale::KoKr => Self {
                insert_separator_above: "위에 구분선 삽입".to_owned(),
                insert_separator_below: "아래에 구분선 삽입".to_owned(),
                move_into_new_group: "새 그룹으로 이동".to_owned(),
                remove_from_group: "그룹에서 제거".to_owned(),
                new_group: "새 그룹".to_owned(),
                add_separator: "구분선 추가".to_owned(),
                rename_group: "그룹 이름 바꾸기".to_owned(),
                ungroup: "그룹 해제".to_owned(),
                delete_separator: "구분선 삭제".to_owned(),
                reset_to_default: "기본 순서로 복원".to_owned(),
                default_group_title: "새 그룹".to_owned(),
            },
            Locale::DeDe => Self {
                insert_separator_above: "Trennlinie oben einfügen".to_owned(),
                insert_separator_below: "Trennlinie unten einfügen".to_owned(),
                move_into_new_group: "In neue Gruppe verschieben".to_owned(),
                remove_from_group: "Aus Gruppe entfernen".to_owned(),
                new_group: "Neue Gruppe".to_owned(),
                add_separator: "Trennlinie hinzufügen".to_owned(),
                rename_group: "Gruppe umbenennen".to_owned(),
                ungroup: "Gruppierung aufheben".to_owned(),
                delete_separator: "Trennlinie löschen".to_owned(),
                reset_to_default: "Standardreihenfolge wiederherstellen".to_owned(),
                default_group_title: "Neue Gruppe".to_owned(),
            },
            Locale::FrFr => Self {
                insert_separator_above: "Insérer un séparateur au-dessus".to_owned(),
                insert_separator_below: "Insérer un séparateur en dessous".to_owned(),
                move_into_new_group: "Déplacer dans un nouveau groupe".to_owned(),
                remove_from_group: "Retirer du groupe".to_owned(),
                new_group: "Nouveau groupe".to_owned(),
                add_separator: "Ajouter un séparateur".to_owned(),
                rename_group: "Renommer le groupe".to_owned(),
                ungroup: "Dissocier le groupe".to_owned(),
                delete_separator: "Supprimer le séparateur".to_owned(),
                reset_to_default: "Rétablir l'ordre par défaut".to_owned(),
                default_group_title: "Nouveau groupe".to_owned(),
            },
        }
    }
}

impl ShortcutManagerLabels {
    /// 返回指定 [`Locale`] 对应的快捷键管理面板本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                reset_all: "全部重置".to_owned(),
                all_devices: "全部设备".to_owned(),
                keyboard_device: "键盘".to_owned(),
                mouse_device: "鼠标".to_owned(),
                wheel_device: "滚轮".to_owned(),
                search_placeholder: "搜索命令或快捷键...".to_owned(),
                select_row_hint: "选择下方命令行以重新绑定".to_owned(),
                listening_hint: "请按下按键、鼠标键或滚轮...（Esc 取消）".to_owned(),
                recording_next_step_hint: "正在录制序列下一步...（Esc 取消）".to_owned(),
                lookup_prefix: "反查：".to_owned(),
                selected_prefix: "已选：".to_owned(),
                conflict_prefix: "冲突：".to_owned(),
                cancel: "取消".to_owned(),
                replace: "替换".to_owned(),
                keep_both: "保留两者".to_owned(),
                unbound: "未绑定".to_owned(),
                reset: "重置".to_owned(),
                global_context: "全局".to_owned(),
                delay_compete_badge: "[延时/竞争]".to_owned(),
            },
            Locale::ZhTw => Self {
                reset_all: "全部重設".to_owned(),
                all_devices: "全部裝置".to_owned(),
                keyboard_device: "鍵盤".to_owned(),
                mouse_device: "滑鼠".to_owned(),
                wheel_device: "滾輪".to_owned(),
                search_placeholder: "搜尋命令或快捷鍵...".to_owned(),
                select_row_hint: "選擇下方命令列以重新繫結".to_owned(),
                listening_hint: "請按下按鍵、滑鼠鍵或滾輪...（Esc 取消）".to_owned(),
                recording_next_step_hint: "正在錄製序列下一步...（Esc 取消）".to_owned(),
                lookup_prefix: "反查：".to_owned(),
                selected_prefix: "已選：".to_owned(),
                conflict_prefix: "衝突：".to_owned(),
                cancel: "取消".to_owned(),
                replace: "取代".to_owned(),
                keep_both: "保留兩者".to_owned(),
                unbound: "未繫結".to_owned(),
                reset: "重設".to_owned(),
                global_context: "全域".to_owned(),
                delay_compete_badge: "[延時/競爭]".to_owned(),
            },
            Locale::JaJp => Self {
                reset_all: "すべてリセット".to_owned(),
                all_devices: "すべてのデバイス".to_owned(),
                keyboard_device: "キーボード".to_owned(),
                mouse_device: "マウス".to_owned(),
                wheel_device: "ホイール".to_owned(),
                search_placeholder: "コマンドまたはキーを検索...".to_owned(),
                select_row_hint: "下のコマンド行を選択して再割り当て".to_owned(),
                listening_hint: "キー・マウスボタン・ホイールを入力...（Esc でキャンセル）"
                    .to_owned(),
                recording_next_step_hint: "次の手順を記録中...（Esc でキャンセル）".to_owned(),
                lookup_prefix: "検索: ".to_owned(),
                selected_prefix: "選択中: ".to_owned(),
                conflict_prefix: "競合: ".to_owned(),
                cancel: "キャンセル".to_owned(),
                replace: "置換".to_owned(),
                keep_both: "両方保持".to_owned(),
                unbound: "未割り当て".to_owned(),
                reset: "リセット".to_owned(),
                global_context: "グローバル".to_owned(),
                delay_compete_badge: "[遅延/競合]".to_owned(),
            },
            Locale::KoKr => Self {
                reset_all: "모두 재설정".to_owned(),
                all_devices: "모든 장치".to_owned(),
                keyboard_device: "키보드".to_owned(),
                mouse_device: "마우스".to_owned(),
                wheel_device: "휠".to_owned(),
                search_placeholder: "명령 또는 단축키 검색...".to_owned(),
                select_row_hint: "다시 지정할 명령 행을 아래에서 선택하세요".to_owned(),
                listening_hint: "키, 마우스 버튼 또는 휠을 누르세요... (Esc 취소)".to_owned(),
                recording_next_step_hint: "시퀀스 다음 단계 기록 중... (Esc 취소)".to_owned(),
                lookup_prefix: "조회: ".to_owned(),
                selected_prefix: "선택됨: ".to_owned(),
                conflict_prefix: "충돌: ".to_owned(),
                cancel: "취소".to_owned(),
                replace: "교체".to_owned(),
                keep_both: "둘 다 유지".to_owned(),
                unbound: "지정 안 됨".to_owned(),
                reset: "재설정".to_owned(),
                global_context: "전역".to_owned(),
                delay_compete_badge: "[지연/경쟁]".to_owned(),
            },
            Locale::DeDe => Self {
                reset_all: "Alle zurücksetzen".to_owned(),
                all_devices: "Alle Geräte".to_owned(),
                keyboard_device: "Tastatur".to_owned(),
                mouse_device: "Maus".to_owned(),
                wheel_device: "Mausrad".to_owned(),
                search_placeholder: "Befehle oder Tasten suchen...".to_owned(),
                select_row_hint: "Befehlszeile unten zum Neubelegen auswählen".to_owned(),
                listening_hint: "Taste, Maustaste oder Rad drücken... (Esc zum Abbrechen)"
                    .to_owned(),
                recording_next_step_hint:
                    "Nächsten Schritt der Sequenz aufzeichnen... (Esc zum Abbrechen)".to_owned(),
                lookup_prefix: "Suche: ".to_owned(),
                selected_prefix: "Ausgewählt: ".to_owned(),
                conflict_prefix: "Konflikt mit ".to_owned(),
                cancel: "Abbrechen".to_owned(),
                replace: "Ersetzen".to_owned(),
                keep_both: "Beide behalten".to_owned(),
                unbound: "Nicht belegt".to_owned(),
                reset: "Zurücksetzen".to_owned(),
                global_context: "Global".to_owned(),
                delay_compete_badge: "[Verzögert/Konkurrenz]".to_owned(),
            },
            Locale::FrFr => Self {
                reset_all: "Tout réinitialiser".to_owned(),
                all_devices: "Tous les appareils".to_owned(),
                keyboard_device: "Clavier".to_owned(),
                mouse_device: "Souris".to_owned(),
                wheel_device: "Molette".to_owned(),
                search_placeholder: "Rechercher des commandes ou raccourcis...".to_owned(),
                select_row_hint: "Sélectionnez une commande ci-dessous pour la réaffecter"
                    .to_owned(),
                listening_hint:
                    "Appuyez sur une touche, un bouton ou la molette... (Échap pour annuler)"
                        .to_owned(),
                recording_next_step_hint:
                    "Enregistrement de l'étape suivante... (Échap pour annuler)".to_owned(),
                lookup_prefix: "Recherche : ".to_owned(),
                selected_prefix: "Sélectionné : ".to_owned(),
                conflict_prefix: "Conflit avec ".to_owned(),
                cancel: "Annuler".to_owned(),
                replace: "Remplacer".to_owned(),
                keep_both: "Garder les deux".to_owned(),
                unbound: "Non affecté".to_owned(),
                reset: "Réinitialiser".to_owned(),
                global_context: "Global".to_owned(),
                delay_compete_badge: "[Délai/Concurrence]".to_owned(),
            },
        }
    }
}

impl UpdateBannerLabels {
    /// 返回指定 [`Locale`] 对应的更新横幅本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                available_prefix: "发现可用更新".to_owned(),
                downloading_prefix: "正在下载更新".to_owned(),
                ready_prefix: "更新已就绪".to_owned(),
                failed_prefix: "更新失败".to_owned(),
                action_update: "立即更新".to_owned(),
                action_cancel: "取消".to_owned(),
                action_restart: "立即重启".to_owned(),
                action_retry: "重试".to_owned(),
                action_later: "稍后".to_owned(),
                action_dismiss: "关闭".to_owned(),
            },
            Locale::ZhTw => Self {
                available_prefix: "有可用更新".to_owned(),
                downloading_prefix: "正在下載更新".to_owned(),
                ready_prefix: "更新已準備就緒".to_owned(),
                failed_prefix: "更新失敗".to_owned(),
                action_update: "立即更新".to_owned(),
                action_cancel: "取消".to_owned(),
                action_restart: "立即重新啟動".to_owned(),
                action_retry: "重試".to_owned(),
                action_later: "稍後".to_owned(),
                action_dismiss: "關閉".to_owned(),
            },
            Locale::JaJp => Self {
                available_prefix: "アップデートがあります".to_owned(),
                downloading_prefix: "アップデートをダウンロード中".to_owned(),
                ready_prefix: "インストールの準備完了".to_owned(),
                failed_prefix: "アップデートに失敗しました".to_owned(),
                action_update: "更新".to_owned(),
                action_cancel: "キャンセル".to_owned(),
                action_restart: "今すぐ再起動".to_owned(),
                action_retry: "再試行".to_owned(),
                action_later: "後で".to_owned(),
                action_dismiss: "閉じる".to_owned(),
            },
            Locale::KoKr => Self {
                available_prefix: "업데이트 사용 가능".to_owned(),
                downloading_prefix: "업데이트 다운로드 중".to_owned(),
                ready_prefix: "업데이트 설치 준비 완료".to_owned(),
                failed_prefix: "업데이트 실패".to_owned(),
                action_update: "업데이트".to_owned(),
                action_cancel: "취소".to_owned(),
                action_restart: "지금 다시 시작".to_owned(),
                action_retry: "다시 시도".to_owned(),
                action_later: "나중에".to_owned(),
                action_dismiss: "닫기".to_owned(),
            },
            Locale::DeDe => Self {
                available_prefix: "Update verfügbar".to_owned(),
                downloading_prefix: "Update wird heruntergeladen".to_owned(),
                ready_prefix: "Update zur Installation bereit".to_owned(),
                failed_prefix: "Update fehlgeschlagen".to_owned(),
                action_update: "Aktualisieren".to_owned(),
                action_cancel: "Abbrechen".to_owned(),
                action_restart: "Jetzt neu starten".to_owned(),
                action_retry: "Erneut versuchen".to_owned(),
                action_later: "Später".to_owned(),
                action_dismiss: "Schließen".to_owned(),
            },
            Locale::FrFr => Self {
                available_prefix: "Mise à jour disponible".to_owned(),
                downloading_prefix: "Téléchargement de la mise à jour".to_owned(),
                ready_prefix: "Mise à jour prête à être installée".to_owned(),
                failed_prefix: "Échec de la mise à jour".to_owned(),
                action_update: "Mettre à jour".to_owned(),
                action_cancel: "Annuler".to_owned(),
                action_restart: "Redémarrer maintenant".to_owned(),
                action_retry: "Réessayer".to_owned(),
                action_later: "Plus tard".to_owned(),
                action_dismiss: "Fermer".to_owned(),
            },
        }
    }
}

impl SchemaInheritanceLabels {
    /// 返回指定 [`Locale`] 对应的 Schema 继承状态后缀本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                overridden: "已覆写".to_owned(),
                inherited_prefix: "继承自".to_owned(),
            },
            Locale::ZhTw => Self {
                overridden: "已覆寫".to_owned(),
                inherited_prefix: "繼承自".to_owned(),
            },
            Locale::JaJp => Self {
                overridden: "上書き".to_owned(),
                inherited_prefix: "継承".to_owned(),
            },
            Locale::KoKr => Self {
                overridden: "재정의됨".to_owned(),
                inherited_prefix: "상속".to_owned(),
            },
            Locale::DeDe => Self {
                overridden: "überschrieben".to_owned(),
                inherited_prefix: "geerbt".to_owned(),
            },
            Locale::FrFr => Self {
                overridden: "surchargé".to_owned(),
                inherited_prefix: "hérité".to_owned(),
            },
        }
    }
}

impl PerfStatusLabels {
    /// 返回指定 [`Locale`] 对应的状态栏性能监视器本地化文案表。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                title: "性能监视器".to_owned(),
                footer_hint: "点击打开性能面板".to_owned(),
                idle_label: "空闲".to_owned(),
                good_label: "流畅".to_owned(),
                info_label: "提示".to_owned(),
                caution_label: "警告".to_owned(),
                critical_label: "严重".to_owned(),
                fps_label: "FPS".to_owned(),
                frame_time_label: "帧耗时".to_owned(),
                budget_label: "预算".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
            Locale::ZhTw => Self {
                title: "效能監視器".to_owned(),
                footer_hint: "點擊開啟效能面板".to_owned(),
                idle_label: "閒置".to_owned(),
                good_label: "流暢".to_owned(),
                info_label: "資訊".to_owned(),
                caution_label: "警告".to_owned(),
                critical_label: "嚴重".to_owned(),
                fps_label: "FPS".to_owned(),
                frame_time_label: "影格時間".to_owned(),
                budget_label: "預算".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
            Locale::JaJp => Self {
                title: "パフォーマンスモニター".to_owned(),
                footer_hint: "クリックしてパフォーマンスパネルを開く".to_owned(),
                idle_label: "待機中".to_owned(),
                good_label: "正常".to_owned(),
                info_label: "情報".to_owned(),
                caution_label: "警告".to_owned(),
                critical_label: "重大".to_owned(),
                fps_label: "FPS".to_owned(),
                frame_time_label: "フレーム時間".to_owned(),
                budget_label: "予算".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
            Locale::KoKr => Self {
                title: "성능 모니터".to_owned(),
                footer_hint: "클릭하여 성능 패널 열기".to_owned(),
                idle_label: "유휴".to_owned(),
                good_label: "양호".to_owned(),
                info_label: "정보".to_owned(),
                caution_label: "경고".to_owned(),
                critical_label: "심각".to_owned(),
                fps_label: "FPS".to_owned(),
                frame_time_label: "프레임 시간".to_owned(),
                budget_label: "예산".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
            Locale::DeDe => Self {
                title: "Leistungsmonitor".to_owned(),
                footer_hint: "Klicken, um das Leistungspanel zu öffnen".to_owned(),
                idle_label: "Leerlauf".to_owned(),
                good_label: "Gut".to_owned(),
                info_label: "Info".to_owned(),
                caution_label: "Warnung".to_owned(),
                critical_label: "Kritisch".to_owned(),
                fps_label: "FPS".to_owned(),
                frame_time_label: "Framezeit".to_owned(),
                budget_label: "Budget".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
            Locale::FrFr => Self {
                title: "Moniteur de performances".to_owned(),
                footer_hint: "Cliquer pour ouvrir le panneau des performances".to_owned(),
                idle_label: "Inactif".to_owned(),
                good_label: "Normal".to_owned(),
                info_label: "Info".to_owned(),
                caution_label: "Avertissement".to_owned(),
                critical_label: "Critique".to_owned(),
                fps_label: "IPS".to_owned(),
                frame_time_label: "Temps d'image".to_owned(),
                budget_label: "Budget".to_owned(),
                cpu_label: "CPU".to_owned(),
                gpu_label: "GPU".to_owned(),
                no_samples_label: "0.0ms".to_owned(),
            },
        }
    }
}

impl PanelStackLabels {
    /// 返回指定 [`Locale`] 对应的面板栈右键菜单与无障碍本地化文案表（7 语种全覆盖）。
    #[must_use]
    pub fn for_locale(locale: Locale) -> Self {
        match locale {
            Locale::EnUs => Self::default(),
            Locale::ZhCn => Self {
                expand_all: "全部展开".to_owned(),
                collapse_all: "全部折叠".to_owned(),
                single_expand_mode: "同时只展开一个".to_owned(),
                reset_order: "重置面板顺序".to_owned(),
                a11y_expanded: "已展开".to_owned(),
                a11y_collapsed: "已折叠".to_owned(),
                a11y_moved_template: "已将 {title} 移至第 {position}/{total} 位".to_owned(),
                shortcut_popover_title: "面板栈快捷键".to_owned(),
                shortcut_popover_description: "在面板标题栏使用快捷键或修饰键点击以快速操作。"
                    .to_owned(),
                shortcut_solo_invert: "独奏 / 反转".to_owned(),
                shortcut_toggle_expand: "展开 / 折叠".to_owned(),
                shortcut_drag_reorder: "拖拽标题栏排序".to_owned(),
                shortcut_reorder: "上移 / 下移排序".to_owned(),
                shortcut_trigger_accessible_name: "面板栈快捷键提示".to_owned(),
            },
            Locale::ZhTw => Self {
                expand_all: "全部展開".to_owned(),
                collapse_all: "全部摺疊".to_owned(),
                single_expand_mode: "同時僅展開一個".to_owned(),
                reset_order: "重設面板順序".to_owned(),
                a11y_expanded: "已展開".to_owned(),
                a11y_collapsed: "已摺疊".to_owned(),
                a11y_moved_template: "已將 {title} 移至第 {position}/{total} 位".to_owned(),
                shortcut_popover_title: "面板堆疊快捷鍵".to_owned(),
                shortcut_popover_description: "在面板標題列使用快捷鍵或修飾鍵點擊以快速操作。"
                    .to_owned(),
                shortcut_solo_invert: "獨奏 / 反轉".to_owned(),
                shortcut_toggle_expand: "展開 / 摺疊".to_owned(),
                shortcut_drag_reorder: "拖曳標題列排序".to_owned(),
                shortcut_reorder: "上移 / 下移排序".to_owned(),
                shortcut_trigger_accessible_name: "面板堆疊快捷鍵提示".to_owned(),
            },
            Locale::JaJp => Self {
                expand_all: "すべて展開".to_owned(),
                collapse_all: "すべて折りたたむ".to_owned(),
                single_expand_mode: "単一展開モード".to_owned(),
                reset_order: "パネル順序をリセット".to_owned(),
                a11y_expanded: "展開済み".to_owned(),
                a11y_collapsed: "折りたたみ済み".to_owned(),
                a11y_moved_template: "{title} を {position}/{total} 番目に移動しました".to_owned(),
                shortcut_popover_title: "パネルスタックのショートカット".to_owned(),
                shortcut_popover_description:
                    "パネルヘッダーでキーボードや修飾クリックを使って素早く操作できます。"
                        .to_owned(),
                shortcut_solo_invert: "ソロ / 反転".to_owned(),
                shortcut_toggle_expand: "展開 / 折りたたみ".to_owned(),
                shortcut_drag_reorder: "ヘッダーをドラッグして並べ替え".to_owned(),
                shortcut_reorder: "パネルを上下に移動".to_owned(),
                shortcut_trigger_accessible_name: "パネルスタックのキーボードショートカット"
                    .to_owned(),
            },
            Locale::KoKr => Self {
                expand_all: "모두 펼치기".to_owned(),
                collapse_all: "모두 접기".to_owned(),
                single_expand_mode: "단일 펼치기 모드".to_owned(),
                reset_order: "패널 순서 재설정".to_owned(),
                a11y_expanded: "펼쳐짐".to_owned(),
                a11y_collapsed: "접힘".to_owned(),
                a11y_moved_template: "{title}을(를) {position}/{total} 위치로 이동했습니다"
                    .to_owned(),
                shortcut_popover_title: "패널 스택 단축키".to_owned(),
                shortcut_popover_description:
                    "패널 헤더에서 키보드 또는 보조 키 클릭으로 빠르게 조작할 수 있습니다."
                        .to_owned(),
                shortcut_solo_invert: "솔로 / 반전".to_owned(),
                shortcut_toggle_expand: "펼치기 / 접기".to_owned(),
                shortcut_drag_reorder: "헤더를 드래그하여 순서 변경".to_owned(),
                shortcut_reorder: "패널 위 / 아래로 이동".to_owned(),
                shortcut_trigger_accessible_name: "패널 스택 키보드 단축키".to_owned(),
            },
            Locale::DeDe => Self {
                expand_all: "Alle erweitern".to_owned(),
                collapse_all: "Alle reduzieren".to_owned(),
                single_expand_mode: "Einzel-Erweiterungsmodus".to_owned(),
                reset_order: "Panel-Reihenfolge zurücksetzen".to_owned(),
                a11y_expanded: "Erweitert".to_owned(),
                a11y_collapsed: "Reduziert".to_owned(),
                a11y_moved_template: "{title} auf Position {position} von {total} verschoben"
                    .to_owned(),
                shortcut_popover_title: "Panel-Stapel-Tastenkürzel".to_owned(),
                shortcut_popover_description:
                    "Nutzen Sie Tastenkürzel oder Modifikatorklicks auf Panel-Kopfzeilen zur Schnellsteuerung."
                        .to_owned(),
                shortcut_solo_invert: "Solo / Umkehren".to_owned(),
                shortcut_toggle_expand: "Erweitern / Reduzieren".to_owned(),
                shortcut_drag_reorder: "Kopfzeile zum Sortieren ziehen".to_owned(),
                shortcut_reorder: "Panel nach oben / unten verschieben".to_owned(),
                shortcut_trigger_accessible_name: "Tastenkürzel für Panel-Stapel".to_owned(),
            },
            Locale::FrFr => Self {
                expand_all: "Tout développer".to_owned(),
                collapse_all: "Tout réduire".to_owned(),
                single_expand_mode: "Mode développement unique".to_owned(),
                reset_order: "Réinitialiser l'ordre des panneaux".to_owned(),
                a11y_expanded: "Développé".to_owned(),
                a11y_collapsed: "Réduit".to_owned(),
                a11y_moved_template: "{title} déplacé en position {position} sur {total}"
                    .to_owned(),
                shortcut_popover_title: "Raccourcis de la pile de panneaux".to_owned(),
                shortcut_popover_description:
                    "Utilisez le clavier ou les clics modifiés sur les en-têtes pour un contrôle rapide."
                        .to_owned(),
                shortcut_solo_invert: "Solo / Inverser".to_owned(),
                shortcut_toggle_expand: "Développer / Réduire".to_owned(),
                shortcut_drag_reorder: "Glisser l'en-tête pour réorganiser".to_owned(),
                shortcut_reorder: "Déplacer le panneau vers le haut / bas".to_owned(),
                shortcut_trigger_accessible_name: "Raccourcis clavier de la pile de panneaux"
                    .to_owned(),
            },
        }
    }

    /// 读取当前全局激活 [`Locale`] 对应的面板栈本地化文案表。
    #[must_use]
    pub fn current() -> Self {
        Self::for_locale(global_locale())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_widget_label_tables_cover_all_locales_non_empty() {
        for locale in Locale::ALL {
            let builtin = BuiltinWidgetLabels::for_locale(locale);
            assert!(!builtin.ok.is_empty());
            assert!(!builtin.cancel.is_empty());
            assert!(!builtin.confirm.is_empty());
            assert!(!builtin.copy.is_empty());
            assert!(!builtin.copied.is_empty());
            assert!(!builtin.close.is_empty());
            assert!(!builtin.dismiss.is_empty());
            assert!(!builtin.clear.is_empty());
            assert!(!builtin.reset.is_empty());
            assert!(!builtin.retry.is_empty());
            assert!(!builtin.browse.is_empty());

            let pp = PathPickerLabels::for_locale(locale);
            assert!(!pp.browse_label.is_empty());
            assert!(!pp.error_empty.is_empty());
            assert!(pp.error_invalid_character.contains("{ch}"));
            assert!(pp.error_reserved_device_name.contains("{name}"));
            assert!(!pp.error_incomplete_drive_path.is_empty());
            assert!(!pp.error_incomplete_unc_path.is_empty());
            assert!(!pp.error_not_absolute.is_empty());
            assert!(!pp.error_trailing_separator_for_file.is_empty());
            assert!(pp.error_unsupported_extension.contains("{extensions}"));

            let cap = WindowCaptionLabels::for_locale(locale);
            assert!(!cap.minimize.is_empty());
            assert!(!cap.maximize.is_empty());
            assert!(!cap.restore.is_empty());
            assert!(!cap.close.is_empty());

            let hud = DragHudLabels::for_locale(locale);
            assert!(!hud.drop_blocked.is_empty());
            assert!(hud.blocked_by_process.contains("{process}"));
            assert!(hud.multiple_items.contains("{count}"));

            let reorder = ReorderMenuLabels::for_locale(locale);
            assert!(!reorder.new_group.is_empty());
            assert!(!reorder.reset_to_default.is_empty());

            let sc = ShortcutManagerLabels::for_locale(locale);
            assert!(!sc.reset_all.is_empty());
            assert!(!sc.cancel.is_empty());

            let ub = UpdateBannerLabels::for_locale(locale);
            assert!(!ub.available_prefix.is_empty());
            assert!(!ub.action_update.is_empty());

            let si = SchemaInheritanceLabels::for_locale(locale);
            assert!(!si.overridden.is_empty());
            assert!(!si.inherited_prefix.is_empty());

            let perf = PerfStatusLabels::for_locale(locale);
            assert!(!perf.title.is_empty());
            assert!(!perf.footer_hint.is_empty());

            let ps = PanelStackLabels::for_locale(locale);
            assert!(!ps.expand_all.is_empty());
            assert!(!ps.collapse_all.is_empty());
            assert!(!ps.single_expand_mode.is_empty());
            assert!(!ps.reset_order.is_empty());
            assert!(ps.a11y_moved_template.contains("{title}"));
            assert!(ps.a11y_moved_template.contains("{position}"));
            assert!(ps.a11y_moved_template.contains("{total}"));
            assert!(!ps.shortcut_popover_title.is_empty());
            assert!(!ps.shortcut_popover_description.is_empty());
            assert!(!ps.shortcut_solo_invert.is_empty());
            assert!(!ps.shortcut_toggle_expand.is_empty());
            assert!(!ps.shortcut_drag_reorder.is_empty());
            assert!(!ps.shortcut_reorder.is_empty());
            assert!(!ps.shortcut_trigger_accessible_name.is_empty());
        }

        // 默认英语表与 Default 严格一致
        assert_eq!(
            PathPickerLabels::for_locale(Locale::EnUs),
            PathPickerLabels::default()
        );
        assert_eq!(
            WindowCaptionLabels::for_locale(Locale::EnUs),
            WindowCaptionLabels::default()
        );
        assert_eq!(
            DragHudLabels::for_locale(Locale::EnUs),
            DragHudLabels::default()
        );
        assert_eq!(
            ReorderMenuLabels::for_locale(Locale::EnUs),
            ReorderMenuLabels::default()
        );
        assert_eq!(
            ShortcutManagerLabels::for_locale(Locale::EnUs),
            ShortcutManagerLabels::default()
        );
        assert_eq!(
            UpdateBannerLabels::for_locale(Locale::EnUs),
            UpdateBannerLabels::default()
        );
        assert_eq!(
            SchemaInheritanceLabels::for_locale(Locale::EnUs),
            SchemaInheritanceLabels::default()
        );
        assert_eq!(
            PerfStatusLabels::for_locale(Locale::EnUs),
            PerfStatusLabels::default()
        );
        assert_eq!(
            PanelStackLabels::for_locale(Locale::EnUs),
            PanelStackLabels::default()
        );
    }
}
