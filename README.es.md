![Animated Wallpaper](sources/excalibur.png)

# EX-Calibur

<p align="center">
  <a href="README.md">English</a> · <b>Español</b> · <a href="README.pt.md">Português</a>
</p>

Wallpaper animado para Windows con **MP4, WebM y GIF**, escrito en **Rust**. Sin Electron, sin
WebView, sin reproductores externos: usa **Media Foundation** (los códecs que ya trae Windows) y
dibuja la animación en el `WorkerW`, es decir, *detrás de los iconos del escritorio*.

- **Instalador de ~1 MB** y un único `.exe` de ~275 KB.
- **RAM baja**: 20 MB con GIF, ~49 MB con video 720p, ~70 MB con 1080p (la versión anterior en
  Python + mpv usaba 150–170 MB).
- **Una sola entrada** en el menú contextual (Shift + clic derecho) para `.mp4`, `.webm` y `.gif`.
- Icono propio y reemplazable.
- Arranque con Windows opcional: el wallpaper se restaura al iniciar.

## Instalar

1. Descarga `AnimatedWallpaper-Setup-x.y.z.exe` desde [Releases](../../releases).
2. Ejecútalo (no requiere permisos de administrador, instala en `%LOCALAPPDATA%\Programs\AnimatedWallpaper`).
3. Shift + clic derecho sobre un video o GIF → **Poner como wallpaper animado**.

Para quitarlo, ejecuta `AnimatedWallpaper.exe --stop` (detiene la animación y olvida el wallpaper).

## Uso

```
AnimatedWallpaper.exe "C:\ruta\video.mp4"   # aplica ese wallpaper
AnimatedWallpaper.exe                       # restaura el último wallpaper guardado
AnimatedWallpaper.exe --stop                # detiene y olvida el wallpaper
AnimatedWallpaper.exe --register            # vuelve a registrar el menú contextual
AnimatedWallpaper.exe --unregister          # elimina menú y arranque automático
```

Configuración y log: `%APPDATA%\AnimatedWallpaper\config.json` y `log.txt`.

## Cambiar el icono

Reemplaza `assets\icon.ico` (o regenera el `.ico` desde tu logo con `tools\build-icon.ps1`) y
reinstala, o ejecuta `AnimatedWallpaper.exe --register`. El menú contextual apunta directamente a
ese archivo, así que no hay que recompilar.

## Consumo de memoria

Medido con el ejecutable instalado en pantalla 1080p:

| Contenido | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20,6 MB | 15 |
| MP4 720p | 48,8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

Los videos de más de 1440p usan automáticamente decodificación por hardware (escala en GPU y
mantiene los fps, a costa de más RAM). Para equipos con muy poca memoria conviene usar contenido
de 720p o GIF.

## Compilar

Requisitos:

- [Rust](https://rustup.rs/) (toolchain MSVC)
- [Inno Setup 6/7](https://jrsoftware.org/isinfo.php) (solo para el instalador)

```powershell
.\build.ps1
```

Genera `target\release\AnimatedWallpaper.exe` y `dist\AnimatedWallpaper-Setup-<version>.exe`.

## Estructura

```
src\main.rs    CLI, bucle de reproducción y ritmo de frames
src\win.rs     WorkerW, ventana hija y lienzo GDI (DIB/BitBlt)
src\media.rs   decodificadores (Media Foundation + GIF) y conversión NV12 -> BGRA
src\config.rs  config.json y log en %APPDATA%
src\reg.rs     menú contextual único y arranque con Windows
assets\         icon.ico
installer.iss   script de Inno Setup
build.ps1       compila exe + instalador
tools\          build-icon.ps1 (regenera el .ico desde el logo)
sources\        logos originales
```

## Licencia

[MIT](LICENSE.md) © 2026 Metal