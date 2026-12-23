//! 更新器界面内置 7 语种（`en-US` / `zh-CN` / `zh-TW` / `ja-JP` / `ko-KR` / `de-DE` / `fr-FR`）本地化文案表。
//!
//! 词条单一真相源位于 `crates/unbound-updater-ui/locales/*.toml`，由 `build.rs` 调用
//! `unbound-i18n-codegen` 在编译期校验 7 语种完整性与占位符对齐，并生成至 `OUT_DIR`。

include!(concat!(env!("OUT_DIR"), "/i18n_generated.rs"));

/// 返回指定语种的默认只读受管安装目录外部更新提示文案。
#[must_use]
pub fn managed_readonly_hint_for_locale(locale: unbound_i18n::Locale) -> &'static str {
    UpdaterUiStrings::for_locale(locale).managed_readonly_hint
}

#[cfg(test)]
mod tests {
    use super::{UpdaterUiStrings, managed_readonly_hint_for_locale};
    use crate::runtime::format_friendly_error_summary_for_locale;
    use unbound_i18n::Locale;
    use unbound_updater::error::UpdaterError;
    use unbound_updater_core::UpdateError;

    #[test]
    fn all_seven_locales_strings_are_populated_and_isolated() {
        let non_en_locales = [Locale::JaJp, Locale::KoKr, Locale::DeDe, Locale::FrFr];

        type CatalogField = (&'static str, fn(&UpdaterUiStrings) -> &str);
        let catalog_fields: [CatalogField; 22] = [
            ("cancel_download_confirm_cancel", |s| {
                s.cancel_download_confirm_cancel
            }),
            ("cancel_download_confirm_keep", |s| {
                s.cancel_download_confirm_keep
            }),
            ("cancel_download_confirm_message", |s| {
                s.cancel_download_confirm_message
            }),
            ("cancel_download_confirm_title", |s| {
                s.cancel_download_confirm_title
            }),
            ("error_already_in_progress", |s| s.error_already_in_progress),
            ("error_cancelled", |s| s.error_cancelled),
            ("error_core_update_verify_failed", |s| {
                s.error_core_update_verify_failed
            }),
            ("error_handoff_launch_failed", |s| {
                s.error_handoff_launch_failed
            }),
            ("error_invalid_config", |s| s.error_invalid_config),
            ("error_io_failed", |s| s.error_io_failed),
            ("error_managed_readonly_install", |s| {
                s.error_managed_readonly_install
            }),
            ("error_network_dns", |s| s.error_network_dns),
            ("error_network_generic", |s| s.error_network_generic),
            ("error_network_not_found", |s| s.error_network_not_found),
            ("error_network_refused", |s| s.error_network_refused),
            ("error_network_timeout", |s| s.error_network_timeout),
            ("error_network_tls", |s| s.error_network_tls),
            ("error_paused", |s| s.error_paused),
            ("error_rate_limited", |s| s.error_rate_limited),
            ("error_redirect_loop", |s| s.error_redirect_loop),
            ("error_suspected_hijack", |s| s.error_suspected_hijack),
            ("managed_readonly_hint", |s| s.managed_readonly_hint),
        ];

        let en = UpdaterUiStrings::for_locale(Locale::EnUs);
        let zh_cn = UpdaterUiStrings::for_locale(Locale::ZhCn);
        let zh_tw = UpdaterUiStrings::for_locale(Locale::ZhTw);

        for (key, getter) in catalog_fields {
            for locale in Locale::ALL {
                let s = UpdaterUiStrings::for_locale(locale);
                assert!(!getter(&s).is_empty(), "empty `{key}` for {locale:?}");
            }
            assert_ne!(
                getter(&zh_tw),
                getter(&zh_cn),
                "zh-TW `{key}` must not collapse to zh-CN"
            );
            for locale in non_en_locales {
                let s = UpdaterUiStrings::for_locale(locale);
                assert_ne!(
                    getter(&s),
                    getter(&en),
                    "{locale:?} `{key}` must not fall back to en-US"
                );
            }
        }

        let en_http = en.fmt_error_network_http_status(502);
        let zh_cn_http = zh_cn.fmt_error_network_http_status(502);
        let zh_tw_http = zh_tw.fmt_error_network_http_status(502);
        assert_ne!(zh_tw_http, zh_cn_http);
        for locale in Locale::ALL {
            let formatted = UpdaterUiStrings::for_locale(locale).fmt_error_network_http_status(502);
            assert!(
                formatted.contains("502"),
                "missing status code in {locale:?}"
            );
            if matches!(
                locale,
                Locale::JaJp | Locale::KoKr | Locale::DeDe | Locale::FrFr
            ) {
                assert_ne!(
                    formatted, en_http,
                    "{locale:?} HTTP status fell back to en-US"
                );
            }
        }

        assert_eq!(
            managed_readonly_hint_for_locale(Locale::ZhTw),
            zh_tw.managed_readonly_hint
        );
        assert_ne!(
            managed_readonly_hint_for_locale(Locale::ZhTw),
            managed_readonly_hint_for_locale(Locale::ZhCn)
        );
    }

    #[test]
    fn all_seven_locales_error_summaries_are_distinct() {
        let cases = [
            UpdaterError::rate_limited("API rate limit exceeded", 429),
            UpdaterError::suspected_hijack(
                "expected JSON but got HTML",
                Some(200),
                Some(String::from("text/html")),
            ),
            UpdaterError::http_status("missing manifest", 404),
            UpdaterError::http_status("bad gateway", 502),
            UpdaterError::network("TLS handshake failed", None),
            UpdaterError::network("request timed out after 30s", None),
            UpdaterError::network("failed to lookup address information", None),
            UpdaterError::network("connection refused", None),
            UpdaterError::network("socket hang up", None),
            UpdaterError::RedirectLoop(String::from("too many redirects")),
            UpdaterError::InvalidConfig(String::from("bad config")),
            UpdaterError::Paused,
            UpdaterError::Cancelled,
            UpdaterError::ManagedReadOnlyInstall {
                target_dir: String::from("/opt/app"),
            },
            UpdaterError::Handoff(String::from("spawn failed")),
            UpdaterError::CoreUpdate(UpdateError::Signature(String::from("mismatch"))),
            UpdaterError::Io(std::io::Error::other("disk full")),
        ];

        for err in &cases {
            let en = format_friendly_error_summary_for_locale(err, Locale::EnUs);
            let zh_cn = format_friendly_error_summary_for_locale(err, Locale::ZhCn);
            let zh_tw = format_friendly_error_summary_for_locale(err, Locale::ZhTw);
            assert!(!en.is_empty());
            assert!(!zh_cn.is_empty());
            assert!(!zh_tw.is_empty());
            assert_ne!(
                zh_tw, zh_cn,
                "zh-TW must be script-isolated from zh-CN for {err:?}"
            );
            for locale in [Locale::JaJp, Locale::KoKr, Locale::DeDe, Locale::FrFr] {
                let localized = format_friendly_error_summary_for_locale(err, locale);
                assert!(
                    !localized.is_empty(),
                    "empty summary for {locale:?} {err:?}"
                );
                assert_ne!(
                    localized, en,
                    "{locale:?} must not fall back to en-US for {err:?}"
                );
            }
        }
    }
}
