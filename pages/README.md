# OzvyxBrowser — GitHub Pages

Статический сайт для публикации и скачивания установщиков OzvyxBrowser. В папке нет фреймворков, внешних шрифтов и других runtime-зависимостей.

## Локальная сборка

Из корня репозитория в PowerShell:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/build-pages.ps1
```

Готовый сайт появится в `dist/pages`. Скрипт копирует `index.html`, `styles.css` и `app.js`, а также установщики из `installers/` и создаёт `downloads.json` с их размерами и ссылками. Папка `dist/` игнорируется Git.

Если установщиков нет, сайт показывает запасные ссылки на последний релиз и папку `installers` в GitHub.

## Публикация

GitHub Actions собирает `pages/` и загружает его как GitHub Pages artifact. Установщики добавляются в `_site/installers`, поэтому кнопки на странице ведут на статические файлы сайта, а не только на внешний репозиторий.

После настройки GitHub Pages в репозитории выберите source **GitHub Actions**. Адрес сайта будет `https://<owner>.github.io/<repository>/` для project site.
