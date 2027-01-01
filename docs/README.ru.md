# OzvyxBrowser — Documentation (Russian)

OzvyxBrowser — десктопный браузер на Rust с вкладками, локальным поиском, закладками, быстрыми сайтами и настраиваемым интерфейсом.

## Возможности

- Вкладки и отдельная приватная WebView-сессия для инкогнито: монохромный интерфейс браузера, цветные сайты и отсутствие общих данных профиля.
- Поиск в интернете, картинки и видео.
- Закладки и панель быстрого доступа.
- Тёмная и светлая темы, accent-цвета и reduced motion.
- Панель навигации сверху, снизу, слева или справа.

## Сборка

### Windows

```bat
Build.bat
Run.bat
```

Для ручной release-сборки:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

Нужен WebView2 Runtime. Для GNU-сборки могут потребоваться MinGW-инструменты; их каталог можно указать через `MINGW_BIN`.

### Linux

```bash
cargo build --release --locked
bash scripts/build-linux-installer.sh
```

DEB появится в `dist/linux-artifacts/`.

### macOS

```bash
cargo build --release --locked
bash scripts/build-macos-installer.sh
```

PKG появится в `dist/macos-artifacts/`.

## Тесты

```bash
cargo test --locked
```

Под Windows с GNU target:

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
```

Подробности: [TEST-REPORT.md](../TEST-REPORT.md). Ограничения релиза: [AUDIT-REPORT.md](../AUDIT-REPORT.md).

## Документация

- [English](../README.md)
- [Chinese](README.zh.md)
- [Ukrainian](README.uk.md)
- [Spanish](README.es.md)

Лицензия: [MIT](../LICENSE).
