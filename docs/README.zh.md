# OzvyxBrowser — 使用文档（中文）

OzvyxBrowser是一个使用 Rust 构建的桌面浏览器，支持标签页、本地搜索、网页/图片/视频搜索、书签、快捷网站和可定制界面。

## 功能

- 多标签页和无痕标签页，无痕模式会抑制历史记录和索引写入。
- 网页、图片和视频搜索。
- 书签页面和工具栏书签按钮。
- 深色/浅色主题、强调色和减少动态效果支持。
- 可将导航栏放在顶部、底部、左侧或右侧。

## 构建与运行

### Windows

```bat
Build.bat
Run.bat
```

手动 release 构建：

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

Windows需要WebView2 Runtime。GNU构建可能需要MinGW工具，可通过`MINGW_BIN`指定工具目录。

### Linux

```bash
cargo build --release --locked
bash scripts/build-linux-installer.sh
```

DEB安装包将生成在`dist/linux-artifacts/`。

### macOS

```bash
cargo build --release --locked
bash scripts/build-macos-installer.sh
```

PKG安装包将生成在`dist/macos-artifacts/`。

## 测试

```bash
cargo test --locked
```

Windows GNU target：

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
```

详细检查结果见[TEST-REPORT.md](../TEST-REPORT.md)，发布限制见[AUDIT-REPORT.md](../AUDIT-REPORT.md)。

## 其他语言

- [English](../README.md)
- [Русский](README.ru.md)
- [Українська](README.uk.md)
- [Español](README.es.md)

许可证：[MIT](../LICENSE)。
