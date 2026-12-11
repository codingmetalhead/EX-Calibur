![EX-Calibur](sources/excalibur.png)

<p align="center">
  <a href="README.md">English</a> · <b>Español</b> · <a href="README.pt.md">Português</a>
</p>

**EX-Calibur** es un compañero de escritorio ligero para Windows, escrito en **Rust**: un fondo
animado, una barra de tareas personalizable y un lanzador rápido en una sola app pequeña. Sin
Electron, sin WebView, sin reproductores externos. Usa solo APIs nativas de Windows (Media
Foundation para el video y Win32 puro para la interfaz).

- **Diminuto**: instalador de ~1 MB y un solo `.exe`.
- **Poca RAM**: 20 MB con un GIF de fondo, ~49 MB con video 720p.
- **Sin permisos de administrador**.
- **Vive en la bandeja del sistema** y puede iniciar con Windows.

## Funciones

### Fondo animado

Usa un **MP4, WebM o GIF** como fondo de pantalla. La animación se dibuja *detrás de los iconos
del escritorio*, así que el escritorio sigue funcionando como siempre.

- Shift + clic derecho sobre un video o GIF → **Establecer como fondo animado**.
- El fondo se restaura automáticamente al iniciar Windows.
- Los videos de más de 1440p usan decodificación por hardware para mantener la fluidez.

### Barra de tareas

Una barra limpia y moderna para moverte entre ventanas.

- Botones de inicio/menú y los iconos de tus **ventanas abiertas**, con la ventana activa
  resaltada.
- **Botón Apps**: abre una cuadrícula con todas las ventanas abiertas, justo junto al botón. Haz
  clic en una para ir a ella.
- **Botón de procesos (⌄)**: abre la lista de procesos para cerrar apps trabadas o que ya no
  necesitas.
- **Reloj** justo al lado, siempre visible.
- Totalmente **personalizable**: colores, tamaños, espaciado, esquinas redondeadas y posición de
  la barra, ya sea pegada a un borde de la pantalla o flotante.

### Lanzador

Un cuadro de búsqueda para abrir cualquier cosa rápidamente.

- Escribe para encontrar y abrir tus apps instaladas.
- Cambia a la **vista de procesos** para ver qué se está ejecutando y cerrarlo con un clic o con
  la tecla `Supr`.
- Se cierra solo al hacer clic fuera o al presionar `Esc`.

### Widgets de escritorio

Pequeños widgets de vidrio que viven en tu escritorio. Haz clic en el cuadrado **+** para elegir
un tipo:

- **Carpetas**: reúne archivos y accesos directos en un widget de carpeta (arrástralos
  adentro). Mientras estén dentro desaparecen del escritorio, y vuelven al quitarlos de la
  carpeta o al cerrar EX-Calibur.
- **Ajustes de wallpaper**: miniaturas de tus fondos, añade o quita, elige el actual y ajusta
  velocidad, opacidad y transición con sliders.
- **Multimedia**: anterior / reproducir-pausar / siguiente, barra de progreso y volumen de lo que
  esté sonando.
- **Reloj**.
- **Rendimiento**: barras de CPU, RAM y GPU; despliégalo para ver una gráfica de historial y los
  procesos que más consumen.

Muévelos donde quieras, cambia el tamaño de las carpetas desde las esquinas, o suéltalos cerca de
un borde de la pantalla para **acoplarlos** en una barra de vidrio que agranda el widget bajo el
cursor. Las posiciones se guardan y se restauran al iniciar.

### Bandeja del sistema

EX-Calibur vive en la bandeja. Haz clic derecho en el icono para abrir la **Configuración** o
**Salir** de la app por completo.

## Instalación

1. Descarga `EX-Calibur-Setup-x.y.z.exe` desde [Releases](../../releases).
2. Ejecútalo. Se instala en `%LOCALAPPDATA%\Programs\EX-Calibur` y no requiere permisos de
   administrador.
3. Abre EX-Calibur y usa el icono de la bandeja para entrar a la **Configuración**.

## Cerrar y desinstalar

- **Cerrarla por completo**: abre los iconos ocultos de la barra de Windows (el botón **˄** junto
  al reloj), haz clic derecho en el icono de EX-Calibur y elige **Salir**. Cierra toda la app y
  devuelve al escritorio los iconos que estaban ocultos dentro de las carpetas.
- **Desinstalar**: **Configuración de Windows → Aplicaciones → Aplicaciones instaladas →
  EX-Calibur → Desinstalar**. También quita la entrada del menú contextual y el inicio
  automático.
- Opcional: ejecuta antes `EX-Calibur.exe --stop` para detener la animación y olvidar el fondo.

## Uso

```
EX-Calibur.exe "C:\ruta\video.mp4"   # aplica ese fondo
EX-Calibur.exe                       # inicia la app / restaura el último fondo
EX-Calibur.exe --stop                # detiene y olvida el fondo
EX-Calibur.exe --register            # vuelve a registrar la entrada del menú contextual
EX-Calibur.exe --unregister          # quita la entrada del menú y el inicio automático
```

Configuración y registro: `%APPDATA%\EX-Calibur\config.json` y `log.txt`.

## Personalización

- **Tema y barra**: desde **Configuración** en el menú de la bandeja.
- **Icono**: reemplaza `assets\icon.ico` y ejecuta `EX-Calibur.exe --register`. El menú
  contextual apunta directamente a ese archivo, así que no hace falta recompilar.

## Rendimiento

Uso de memoria del fondo animado, medido en una pantalla 1080p:

| Contenido | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20.6 MB | 15 |
| MP4 720p | 48.8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

Para equipos con muy poca memoria se recomienda contenido en 720p o GIF.

## Licencia

[MIT](LICENSE.md) © 2026 Metal