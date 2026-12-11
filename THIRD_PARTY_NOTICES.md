# Third-Party Notices

This repository (`unbound-ui`) incorporates or depends on the following third-party open-source assets and libraries. All attributions and license terms are listed below.

---

## 1. Embedded Icon Assets

### Microsoft Fluent UI System Icons

- **Upstream Repository**: https://github.com/microsoft/fluentui-system-icons
- **License**: MIT License
- **Copyright**: Copyright (c) 2020 Microsoft Corporation
- **Usage**: Selected `20×20` Regular and Filled SVG path data are extracted into the static read-only `FluentIcon` path table and `DuotonePreset` layered definitions (see ADR-0078).
- **Original Simplified MIT Vector Assets**: The 44 multicolor gradient icons in `FluentColorIcon` (`Settings` 21 + `FilesAndWorkspace` 23) and the extended `DuotonePreset` library (46 dual-layer presets across `LayoutAndPanes`, `CommandBar`, and `ViewerAndMedia`) are authored as original simplified geometric SVG/path assets released under the MIT License (zero proprietary OS or third-party artwork bundled).

```text
MIT License

Copyright (c) 2020 Microsoft Corporation

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## 2. Vector & SVG Rasterization Crates

The icon rasterization pipeline (`crates/unbound-icons`, see ADR-0078) depends on the following pure-Rust crates with permissive licenses:

### `resvg` & `usvg`

- **Upstream Repository**: https://github.com/linebender/resvg
- **License**: `Apache-2.0 OR MIT`
- **Usage**: SVG parsing (`usvg`) and physical-pixel CPU rendering (`resvg`, built with `default-features = false`).

### `tiny-skia` & `tiny-skia-path`

- **Upstream Repository**: https://github.com/linebender/tiny-skia
- **License**: `BSD-3-Clause`
- **Copyright**: Copyright (c) 2020, Yevhenii Reizner & Contributors
- **Usage**: Pure-Rust 2D CPU path rasterization and SIMD pixel buffer rendering (`default-features = false, features = ["std", "simd"]`).

---

## 3. Platform Runtime Assets — Non-Redistribution Notice

The following Microsoft Windows proprietary assets are **NOT** included in, statically extracted into, persisted to disk by, or redistributed with this repository or any of its release artifacts:

- **System Symbol Fonts**: `Segoe Fluent Icons` (`SegoeIcons.ttf`) and `Segoe MDL2 Assets` (`segmdl2.ttf`).
- **Windows Shell & System Icons**: Stock icons, file-extension association icons, and file/folder thumbnails accessed via public Win32 APIs (`SHGetStockIconInfo`, `SHGetFileInfoW`, `IShellItemImageFactory::GetImage`).

On Windows, `unbound-ui` queries these fonts and icons **strictly on demand at runtime** through public operating system APIs into ephemeral in-memory process atlases and immediately releases all GDI/USER handles. On non-Windows platforms or when system fonts/APIs are unavailable, `unbound-ui` deterministically falls back to the MIT-licensed `FluentIcon` vector set.
