use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use unbound_platform::{
    ClipboardError, ClipboardFileDropEffect, ClipboardProvider, Extent, MAX_CLIPBOARD_BYTES,
    MemoryClipboard, PlatformEvent, PlatformState, PresentWaitPolicy, SystemClipboard,
    WindowConfig, apply, build_canonical_cf_hdrop_payload, decode_dib_to_rgba,
    decode_gnome_copied_files, decode_kde_cut_selection, decode_linux_clipboard_files,
    decode_png_to_rgba, encode_gnome_copied_files, encode_kde_cut_selection,
    encode_rgba_to_bottom_up_dib, encode_rgba_to_png, encode_uri_list,
    has_win32_extended_path_prefix, is_headless_clipboard_loopback_enabled,
    normalize_win32_cf_hdrop_path, parse_cf_hdrop_payload,
    register_clipboard_paste_completed_callback, set_headless_clipboard_injected_error,
    set_headless_clipboard_loopback,
};

static INTEGR_LOOPBACK_LOCK: Mutex<()> = Mutex::new(());

fn build_test_dib(
    header_size: u32,
    width: i32,
    height: i32,
    bit_count: u16,
    compression: u32,
    masks: Option<(u32, u32, u32, u32)>,
    pixel_bytes: &[u8],
) -> Vec<u8> {
    let mut buf = vec![0u8; header_size as usize];
    buf[0..4].copy_from_slice(&header_size.to_le_bytes());
    buf[4..8].copy_from_slice(&width.to_le_bytes());
    buf[8..12].copy_from_slice(&height.to_le_bytes());
    buf[12..14].copy_from_slice(&1u16.to_le_bytes());
    buf[14..16].copy_from_slice(&bit_count.to_le_bytes());
    buf[16..20].copy_from_slice(&compression.to_le_bytes());
    buf[20..24].copy_from_slice(&(pixel_bytes.len() as u32).to_le_bytes());

    if let Some((r, g, b, a)) = masks {
        if header_size >= 56 {
            buf[40..44].copy_from_slice(&r.to_le_bytes());
            buf[44..48].copy_from_slice(&g.to_le_bytes());
            buf[48..52].copy_from_slice(&b.to_le_bytes());
            buf[52..56].copy_from_slice(&a.to_le_bytes());
        } else {
            buf.extend_from_slice(&r.to_le_bytes());
            buf.extend_from_slice(&g.to_le_bytes());
            buf.extend_from_slice(&b.to_le_bytes());
            if compression == 6 {
                buf.extend_from_slice(&a.to_le_bytes());
            }
        }
    }
    buf.extend_from_slice(pixel_bytes);
    buf
}

#[test]
fn the_memory_clipboard_round_trips_and_clears() {
    let mut clipboard = MemoryClipboard::new();
    assert_eq!(clipboard.read_text(), Ok(None));
    clipboard.write_text("unbound").unwrap();
    assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("unbound"));
    clipboard.clear().unwrap();
    assert_eq!(clipboard.read_text(), Ok(None));
}

#[test]
fn the_byte_limit_is_enforced_before_storing() {
    let mut clipboard = MemoryClipboard::with_limit(4);
    let error = clipboard.write_text("12345").unwrap_err();
    assert_eq!(error, ClipboardError::TooLarge { bytes: 5, limit: 4 });
    assert_eq!(clipboard.peek(), None);
}

#[test]
fn the_system_clipboard_never_exceeds_the_limit() {
    let mut clipboard = SystemClipboard::new();
    match clipboard.read_text() {
        Ok(Some(text)) => assert!(text.len() <= MAX_CLIPBOARD_BYTES),
        Ok(None) | Err(ClipboardError::Unavailable) | Err(ClipboardError::Os) => {}
        Err(ClipboardError::TooLarge { limit, .. }) => assert_eq!(limit, MAX_CLIPBOARD_BYTES),
    }
}

#[test]
fn canonical_cf_hdrop_strips_verbatim_prefixes_and_emits_utf16le_double_nul() {
    assert!(has_win32_extended_path_prefix(Path::new(r"\\?\C:\foo.txt")));
    assert!(has_win32_extended_path_prefix(Path::new(
        r"\\?\UNC\srv\share\a.txt"
    )));
    assert!(!has_win32_extended_path_prefix(Path::new(r"C:\foo.txt")));
    assert!(!has_win32_extended_path_prefix(Path::new(
        r"\\srv\share\a.txt"
    )));

    assert_eq!(
        normalize_win32_cf_hdrop_path(r"\\?\C:\Users\dev/project\"),
        r"C:\Users\dev\project"
    );
    assert_eq!(normalize_win32_cf_hdrop_path(r"\\?\C:\"), r"C:\");
    assert_eq!(
        normalize_win32_cf_hdrop_path(r"\\?\UNC\filesrv\share/a/b.txt"),
        r"\\filesrv\share\a\b.txt"
    );

    let payload = build_canonical_cf_hdrop_payload(&[
        PathBuf::from(r"\\?\D:\alpha/beta.txt"),
        PathBuf::from(r"\\?\UNC\srv\vol/gamma.bin"),
    ])
    .unwrap();

    assert!(payload.len() >= 24);
    assert_eq!(
        u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
        20
    );
    assert_eq!(
        u32::from_le_bytes([payload[16], payload[17], payload[18], payload[19]]),
        1
    );
    assert_eq!(&payload[payload.len() - 4..], &[0, 0, 0, 0]);

    let decoded = parse_cf_hdrop_payload(&payload).unwrap();
    assert_eq!(
        decoded,
        vec![
            PathBuf::from(r"D:\alpha\beta.txt"),
            PathBuf::from(r"\\srv\vol\gamma.bin"),
        ]
    );
}

#[test]
fn image_codecs_cover_png_dibv5_bi_bitfields_top_down_bottom_up_and_alpha_semantics() {
    let rgba = vec![
        10, 20, 30, 0, 40, 50, 60, 128, 70, 80, 90, 255, 100, 110, 120, 0,
    ];
    let png_bytes = encode_rgba_to_png(2, 2, &rgba).unwrap();
    assert_eq!(
        decode_png_to_rgba(&png_bytes).unwrap(),
        (2, 2, rgba.clone())
    );

    let dib_bytes = encode_rgba_to_bottom_up_dib(2, 2, &rgba).unwrap();
    let bi_height = i32::from_le_bytes([dib_bytes[8], dib_bytes[9], dib_bytes[10], dib_bytes[11]]);
    assert!(bi_height > 0, "CF_DIB must be standard bottom-up");
    assert_eq!(
        decode_dib_to_rgba(&dib_bytes).unwrap(),
        (2, 2, rgba.clone())
    );

    let top_down_bgra = vec![
        30, 20, 10, 0, 60, 50, 40, 128, 90, 80, 70, 255, 120, 110, 100, 0,
    ];
    let top_down_dib = build_test_dib(40, 2, -2, 32, 0, None, &top_down_bgra);
    assert_eq!(decode_dib_to_rgba(&top_down_dib).unwrap(), (2, 2, rgba));

    let legacy_opaque_bgra = vec![11, 22, 33, 0, 44, 55, 66, 0];
    let legacy_dib = build_test_dib(40, 2, 1, 32, 0, None, &legacy_opaque_bgra);
    assert_eq!(
        decode_dib_to_rgba(&legacy_dib).unwrap(),
        (2, 1, vec![33, 22, 11, 255, 66, 55, 44, 255])
    );

    let r_mask = 0x0000_00FFu32;
    let g_mask = 0x0000_FF00u32;
    let b_mask = 0x00FF_0000u32;
    let a_mask = 0xFF00_0000u32;
    let mut dibv5_pixels = Vec::new();
    dibv5_pixels.extend_from_slice(&[12, 34, 56, 0, 78, 90, 123, 200]);
    let dibv5 = build_test_dib(
        124,
        2,
        -1,
        32,
        3,
        Some((r_mask, g_mask, b_mask, a_mask)),
        &dibv5_pixels,
    );
    assert_eq!(
        decode_dib_to_rgba(&dibv5).unwrap(),
        (2, 1, vec![12, 34, 56, 0, 78, 90, 123, 200])
    );

    let dib24_pixels = vec![1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0];
    let dib24 = build_test_dib(40, 2, 2, 24, 0, None, &dib24_pixels);
    assert_eq!(
        decode_dib_to_rgba(&dib24).unwrap(),
        (
            2,
            2,
            vec![9, 8, 7, 255, 12, 11, 10, 255, 3, 2, 1, 255, 6, 5, 4, 255,]
        )
    );

    assert_eq!(decode_dib_to_rgba(&[0u8; 12]), Err(ClipboardError::Os));
    assert_eq!(decode_png_to_rgba(b"not-a-png"), Err(ClipboardError::Os));
}

#[test]
fn linux_file_clipboard_codecs_cover_gnome_uri_list_kde_cutselection_and_priority() {
    let paths = vec![
        PathBuf::from("/tmp/first file.txt"),
        PathBuf::from("/tmp/second#2.png"),
    ];

    let gnome_cut = encode_gnome_copied_files(&paths, ClipboardFileDropEffect::Move);
    assert_eq!(
        decode_gnome_copied_files(&gnome_cut),
        Some((ClipboardFileDropEffect::Move, paths.clone()))
    );
    let gnome_copy = encode_gnome_copied_files(&paths, ClipboardFileDropEffect::Copy);
    let gnome_crlf_nul = format!("{}\0\0", gnome_copy.replace('\n', "\r\n"));
    assert_eq!(
        decode_gnome_copied_files(&gnome_crlf_nul),
        Some((ClipboardFileDropEffect::Copy, paths.clone()))
    );
    assert_eq!(decode_gnome_copied_files("invalid\nfile:///tmp/a"), None);

    assert_eq!(encode_kde_cut_selection(ClipboardFileDropEffect::Move), "1");
    assert_eq!(encode_kde_cut_selection(ClipboardFileDropEffect::Copy), "0");
    assert_eq!(
        decode_kde_cut_selection(b"  1\0"),
        Some(ClipboardFileDropEffect::Move)
    );
    assert_eq!(
        decode_kde_cut_selection(b"\n0\r\n"),
        Some(ClipboardFileDropEffect::Copy)
    );
    assert_eq!(decode_kde_cut_selection(b"x"), None);

    let uri_list = encode_uri_list(&paths);
    let alt_paths = vec![PathBuf::from("/tmp/only-gnome.txt")];
    let alt_gnome = encode_gnome_copied_files(&alt_paths, ClipboardFileDropEffect::Copy);
    assert_eq!(
        decode_linux_clipboard_files(Some(&alt_gnome), Some(&uri_list), Some(b"1")),
        (alt_paths, Some(ClipboardFileDropEffect::Copy))
    );
    assert_eq!(
        decode_linux_clipboard_files(None, Some(&uri_list), Some(b"1")),
        (paths.clone(), Some(ClipboardFileDropEffect::Move))
    );
    assert_eq!(
        decode_linux_clipboard_files(None, Some(&uri_list), None),
        (paths, Some(ClipboardFileDropEffect::Copy))
    );
    assert_eq!(
        decode_linux_clipboard_files(None, None, None),
        (Vec::new(), None)
    );
}

#[test]
fn unified_headless_loopback_error_injection_and_clipboard_changed_contract() {
    let _guard = INTEGR_LOOPBACK_LOCK.lock().unwrap();
    set_headless_clipboard_loopback(true);
    assert!(is_headless_clipboard_loopback_enabled());

    let mut clipboard = SystemClipboard::new();
    let seq0 = SystemClipboard::sequence_number();
    clipboard.write_text("alpha").unwrap();
    let seq1 = SystemClipboard::sequence_number();
    assert!(seq1 > seq0);
    assert_eq!(clipboard.read_text().unwrap().as_deref(), Some("alpha"));

    let files = vec![PathBuf::from("/tmp/cut-item.txt")];
    clipboard
        .write_file_paths(&files, ClipboardFileDropEffect::Move)
        .unwrap();
    assert_eq!(
        clipboard.read_files_with_effect(),
        Ok((files.clone(), Some(ClipboardFileDropEffect::Move)))
    );
    assert_eq!(clipboard.read_file_paths(), Ok(files));
    assert_eq!(
        clipboard.read_file_drop_effect(),
        Ok(Some(ClipboardFileDropEffect::Move))
    );

    let rgba = vec![1, 2, 3, 0, 4, 5, 6, 128];
    clipboard.write_image_rgba(2, 1, &rgba).unwrap();
    assert_eq!(clipboard.read_image_rgba(), Ok(Some((2, 1, rgba))));

    set_headless_clipboard_injected_error(Some(ClipboardError::Unavailable));
    assert_eq!(
        clipboard.read_files_with_effect(),
        Err(ClipboardError::Unavailable)
    );
    assert_eq!(
        clipboard.write_text("blocked"),
        Err(ClipboardError::Unavailable)
    );
    set_headless_clipboard_injected_error(Some(ClipboardError::Os));
    assert_eq!(clipboard.read_image_rgba(), Err(ClipboardError::Os));
    set_headless_clipboard_injected_error(None);

    let received_events = Arc::new(Mutex::new(Vec::new()));
    let received_clone = Arc::clone(&received_events);
    register_clipboard_paste_completed_callback(Some(Arc::new(move |ev| {
        received_clone.lock().unwrap().push(ev);
    })));
    clipboard
        .write_performed_drop_effect(ClipboardFileDropEffect::Move, true)
        .unwrap();
    clipboard
        .write_performed_drop_effect(ClipboardFileDropEffect::Copy, false)
        .unwrap();
    let events = received_events.lock().unwrap().clone();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].effect, ClipboardFileDropEffect::Move);
    assert!(events[0].is_paste_succeeded);
    assert_eq!(events[1].effect, ClipboardFileDropEffect::Copy);
    assert!(!events[1].is_paste_succeeded);
    register_clipboard_paste_completed_callback(None);

    SystemClipboard::flush_clipboard().unwrap();
    assert!(SystemClipboard::clear());
    assert_eq!(clipboard.read_text(), Ok(None));

    let mut state = PlatformState::new(
        &WindowConfig::default(),
        Extent::new(800, 600),
        PresentWaitPolicy::from_extensions(&[]),
    );
    let out = apply(
        &mut state,
        &PlatformEvent::ClipboardChanged {
            sequence_number: seq1,
        },
        Instant::now(),
    );
    assert_eq!(
        out,
        vec![PlatformEvent::ClipboardChanged {
            sequence_number: seq1
        }]
    );

    set_headless_clipboard_loopback(false);
    assert!(!is_headless_clipboard_loopback_enabled());
}

#[cfg(target_os = "windows")]
#[test]
fn win32_real_sta_ole_clipboard_round_trip_setdata_callbacks_flush_and_image_alpha() {
    use windows::Win32::System::Ole::{OleGetClipboard, OleInitialize, OleUninitialize};

    let _guard = INTEGR_LOOPBACK_LOCK.lock().unwrap();
    set_headless_clipboard_loopback(false);

    let handle = std::thread::spawn(|| {
        // SAFETY: 独立测试线程配对初始化与反初始化 STA OLE 套间。
        unsafe {
            OleInitialize(None).expect("OleInitialize must succeed on dedicated STA thread");
        }

        let clipboard = SystemClipboard::new();
        let received = Arc::new(Mutex::new(Vec::new()));
        let received_clone = Arc::clone(&received);
        register_clipboard_paste_completed_callback(Some(Arc::new(move |ev| {
            received_clone.lock().unwrap().push(ev);
        })));

        let seq_before = SystemClipboard::sequence_number();
        let files = vec![
            PathBuf::from(r"\\?\C:\Windows\System32\notepad.exe"),
            PathBuf::from(r"\\?\UNC\server\share\example.txt"),
        ];
        clipboard
            .write_file_paths(&files, ClipboardFileDropEffect::Move)
            .unwrap();
        let seq_after_write = SystemClipboard::sequence_number();
        assert!(
            seq_after_write > seq_before,
            "clipboard sequence number must advance after OleSetClipboard"
        );

        let ole_obj = unsafe { OleGetClipboard() }.expect("OleGetClipboard must succeed");
        let _ = ole_obj;
        let (read_paths, read_effect) = clipboard.read_files_with_effect().unwrap();
        assert_eq!(
            read_paths,
            vec![
                PathBuf::from(r"C:\Windows\System32\notepad.exe"),
                PathBuf::from(r"\\server\share\example.txt"),
            ]
        );
        assert_eq!(read_effect, Some(ClipboardFileDropEffect::Move));

        clipboard
            .write_performed_drop_effect(ClipboardFileDropEffect::Move, true)
            .unwrap();
        clipboard
            .write_performed_drop_effect(ClipboardFileDropEffect::Copy, false)
            .unwrap();
        let events = received.lock().unwrap().clone();
        assert!(
            events
                .iter()
                .any(|e| e.effect == ClipboardFileDropEffect::Move && e.is_paste_succeeded),
            "expected CFSTR_PASTESUCCEEDED Move callback, got {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|e| e.effect == ClipboardFileDropEffect::Move && !e.is_paste_succeeded),
            "optimized move must write CFSTR_PERFORMEDDROPEFFECT = DROPEFFECT_NONE, not Move: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| e.effect == ClipboardFileDropEffect::Copy && !e.is_paste_succeeded),
            "expected CFSTR_PERFORMEDDROPEFFECT Copy callback, got {events:?}"
        );
        register_clipboard_paste_completed_callback(None);

        SystemClipboard::flush_clipboard().unwrap();
        let (flushed_paths, flushed_effect) = clipboard.read_files_with_effect().unwrap();
        assert_eq!(flushed_paths.len(), 2);
        assert_eq!(flushed_effect, Some(ClipboardFileDropEffect::Move));

        let rgba = vec![
            255, 0, 0, 0, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 255, 64,
        ];
        clipboard.write_image_rgba(2, 2, &rgba).unwrap();
        assert_eq!(clipboard.read_image_rgba().unwrap(), Some((2, 2, rgba)));

        let _ = SystemClipboard::clear();

        // SAFETY: 与本线程 `OleInitialize` 严格配对。
        unsafe {
            OleUninitialize();
        }
    });

    handle.join().expect("STA clipboard test thread panicked");
}
