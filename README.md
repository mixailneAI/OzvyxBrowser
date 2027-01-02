# OzvyxBrowser

![OzvyxBrowser logo](assets/ozvyx-browser.png)

![Version](https://img.shields.io/github/v/release/mixailneAI/OzvyxBrowser?include_prereleases&style=flat&color=8b5cf6)
![License](https://img.shields.io/badge/license-MIT-blue.svg)
![Platforms](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)
![Rust](https://img.shields.io/badge/rust-stable-orange.svg?logo=rust)

OzvyxBrowser is a lightweight desktop browser built with Rust, Tao, and WebView2/WebKitGTK. It provides a tabbed browsing experience, a local search index, web/image/video search, bookmarks, quick sites, customizable themes, and a movable navigation toolbar.

## Features

- Multiple tabs with a separate private WebView session for incognito tabs and a monochrome browser interface.
- Fast local start page with quick sites and search suggestions.
- Web, image, and video search through the local API.
- Bookmarks and a dedicated bookmarks page.
- Dark/light themes, accent colors, and reduced-motion support.
- Navigation toolbar positioning: top, bottom, left, or right.
- Local history, settings, and update checks.
- Windows, Linux, and macOS build/install scripts.

## Requirements

- Rust stable with Cargo.
- Windows: WebView2 Runtime and, for the GNU target, MinGW tools used by the resource/staging scripts.
- Linux: WebKitGTK 4.1 development files and the packages needed by `wry`.
- macOS: a WebKit-compatible runtime and `pkgbuild` for the installer script.

## Build and run

### Windows

```bat
Build.bat
Run.bat
```

`Build.bat` works from any current directory. Set `MINGW_BIN` if the MinGW tools are not already on `PATH`.

For a manual release build:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

The default build uses WebView and excludes the experimental native renderer and `fontdue`. To build the optional native renderer explicitly:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked --features native-renderer
```

### Linux

```bash
cargo build --release --locked
bash scripts/build-linux-installer.sh
```

The DEB is written to `dist/linux-artifacts/`.

### macOS

```bash
cargo build --release --locked
bash scripts/build-macos-installer.sh
```

The PKG is written to `dist/macos-artifacts/`.

## Tests

```bash
cargo test --locked
```

On Windows with the GNU target:

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
cargo +stable-x86_64-pc-windows-gnu fmt --all -- --check
cargo +stable-x86_64-pc-windows-gnu clippy --locked --all-targets -- -D warnings
```

See [TEST-REPORT.md](TEST-REPORT.md) for the checks performed for this source snapshot and [AUDIT-REPORT.md](AUDIT-REPORT.md) for remaining release considerations.

## GitHub Pages

The `pages/` directory contains the static download site. Build it locally with:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-pages.ps1
```

The output is written to `dist/pages`. CI also deploys the site and its installer files to GitHub Pages; see [pages/README.md](pages/README.md).

## Documentation

- [Русская документация](docs/README.ru.md)
- [Chinese documentation](docs/README.zh.md)
- [Ukrainian documentation](docs/README.uk.md)
- [Spanish documentation](docs/README.es.md)

## Project

- Repository: https://github.com/mixailneAI/OzvyxBrowser
- Issues: https://github.com/mixailneAI/OzvyxBrowser/issues
- License: [MIT](LICENSE)

OzvyxBrowser uses a loopback API for its internal pages. Server-side web fetching is restricted to public HTTP(S) destinations; users can still deliberately open ordinary intranet sites in WebView. Incognito tabs use a separate private WebView session; while active, history, the local index, bookmarks, secrets, quick-site data, and API logs are not exposed or written. On Windows, private secret files receive a protected DACL for the current user, SYSTEM, and Administrators before atomic replacement.
