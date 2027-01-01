# Changelog

## [1.0.0] - 2027-01-01

### Added

- Tabbed WebView browser with a local start page and quick sites.
- Separate private WebView session for incognito tabs, monochrome browser chrome, and colored web content.
- GitHub Pages download site with CI deployment and installer manifests.
- Local search index plus web, image, and video search APIs.
- Bookmarks page and toolbar bookmark toggle.
- Dark/light themes, accent colors, reduced-motion support, and movable navigation toolbar.
- Windows, Linux, and macOS build and installer scripts.
- English documentation with Russian, Chinese, Ukrainian, and Spanish guides.

### Fixed and hardened

- Removed the runtime PNG decoder dependency by embedding a raw RGBA window icon.
- Made the experimental native renderer an optional `native-renderer` feature; default WebView builds exclude `fontdue`.
- Added a protected Windows DACL for private secret files before atomic replacement.
- Added per-session HttpOnly authentication for the loopback API.
- Added OS-backed session tokens and constant-time token comparison.
- Added DNS-validated, redirect-disabled fetching for server-side requests.
- Blocked private, loopback, special-use, and IPv4-mapped IPv6 fetch destinations.
- Prevented native fetch failures from falling back to an unvalidated WebView load.
- Fixed UTF-8 boundary panic paths in HTML and search-result parsing.
- Added bounded JSON reads, serialized history/index budgets, and atomic writes.
- Added server connection limits, I/O timeouts, and API log rotation.
- Improved keyboard navigation, focus handling, safe URLs, and responsive layouts.
- Made build scripts repository-root independent and pinned WebView2 artifacts in CI.
- Passed rustfmt, clippy with warnings denied, actionlint, and a local Inno Setup installer build.

### Known limitations

- Automatic update discovery requires a published GitHub release or a changed update channel.
- Windows publisher signing and SmartScreen reputation require release infrastructure not present in this source snapshot.
- The experimental native renderer is available only through the optional `native-renderer` feature and has not received full interactive testing.

See [RELEASE-NOTES.md](RELEASE-NOTES.md) and [TEST-REPORT.md](TEST-REPORT.md).
