# OzvyxBrowser — Documentación (Español)

OzvyxBrowser es un navegador de escritorio escrito en Rust con pestañas, búsqueda local, marcadores, sitios rápidos e interfaz configurable.

## Funciones

- Pestañas y pestañas de incógnito con supresión de historial e indexación.
- Búsqueda web, de imágenes y de vídeos.
- Página de marcadores y botón de marcador en la barra.
- Temas claros/oscuros, color de acento y soporte de movimiento reducido.
- Barra de navegación superior, inferior, izquierda o derecha.

## Compilación y ejecución

### Windows

```bat
Build.bat
Run.bat
```

Compilación manual de release:

```powershell
cargo +stable-x86_64-pc-windows-gnu build --release --locked
```

Se requiere WebView2 Runtime. Para la compilación GNU pueden necesitarse herramientas MinGW; su directorio se puede indicar con `MINGW_BIN`.

### Linux

```bash
cargo build --release --locked
bash scripts/build-linux-installer.sh
```

El paquete DEB se crea en `dist/linux-artifacts/`.

### macOS

```bash
cargo build --release --locked
bash scripts/build-macos-installer.sh
```

El paquete PKG se crea en `dist/macos-artifacts/`.

## Pruebas

```bash
cargo test --locked
```

En Windows con el target GNU:

```powershell
cargo +stable-x86_64-pc-windows-gnu test --locked
```

Consulte [TEST-REPORT.md](../TEST-REPORT.md) para los resultados y [AUDIT-REPORT.md](../AUDIT-REPORT.md) para las limitaciones del release.

## Otros idiomas

- [English](../README.md)
- [Русский](README.ru.md)
- [Chinese](README.zh.md)
- [Ukrainian](README.uk.md)

Licencia: [MIT](../LICENSE).
