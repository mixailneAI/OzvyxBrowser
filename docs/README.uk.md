# OzvyxBrowser — Документація (Українська)

OzvyxBrowser — десктопний браузер на Rust із вкладками, локальним пошуком, закладками, швидкими сайтами та налаштованим інтерфейсом.

## Можливості

- Вкладки та інкогніто-вкладки з вимкненням запису історії й індексації.
- Пошук в інтернеті, зображення та відео.
- Закладки й панель швидкого доступу.
- Темна та світла теми, accent-кольори й reduced motion.
- Панель навігації зверху, знизу, зліва або справа.

## Збірка

### Windows

```bat
Build.bat
Run.bat
```

Ручне release-збирання:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

Потрібен WebView2 Runtime. Для GNU-збирання можуть знадобитися MinGW-інструменти; їх каталог можна вказати через `MINGW_BIN`.

### Linux

```bash
cargo build --release --locked
bash scripts/build-linux-installer.sh
```

DEB буде створено в `dist/linux-artifacts/`.

### macOS

```bash
cargo build --release --locked
bash scripts/build-macos-installer.sh
```

PKG буде створено в `dist/macos-artifacts/`.

## Тести

```bash
cargo test --locked
```

Для Windows із GNU target:

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
```

Деталі перевірок: [TEST-REPORT.md](../TEST-REPORT.md). Обмеження релізу: [AUDIT-REPORT.md](../AUDIT-REPORT.md).

## Інші мови

- [English](../README.md)
- [Русский](README.ru.md)
- [Chinese](README.zh.md)
- [Spanish](README.es.md)

Ліцензія: [MIT](../LICENSE).
