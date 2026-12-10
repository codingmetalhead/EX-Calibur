![Animated Wallpaper](sources/excalibur.png)

# Animated Wallpaper

<p align="center">
  <a href="README.md">English</a> · <a href="README.es.md">Español</a> · <b>Português</b>
</p>

Papel de parede animado para Windows com **MP4, WebM e GIF**, escrito em **Rust**. Sem Electron,
sem WebView, sem players externos: usa o **Media Foundation** (os codecs que o Windows já traz) e
desenha a animação no `WorkerW`, ou seja, *atrás dos ícones da área de trabalho*.

- **Instalador de ~1 MB** e um único `.exe` de ~275 KB.
- **Pouca RAM**: 20 MB com GIF, ~49 MB com vídeo 720p, ~70 MB com 1080p (a versão anterior em
  Python + mpv usava 150–170 MB).
- **Uma única entrada** no menu de contexto (Shift + clique direito) para `.mp4`, `.webm` e `.gif`.
- Ícone próprio e substituível.
- Início com o Windows opcional: o papel de parede é restaurado ao iniciar.

## Instalar

1. Baixe `AnimatedWallpaper-Setup-x.y.z.exe` em [Releases](../../releases).
2. Execute-o (não requer permissões de administrador, instala em `%LOCALAPPDATA%\Programs\AnimatedWallpaper`).
3. Shift + clique direito em um vídeo ou GIF → **Definir como papel de parede animado**.

Para removê-lo, execute `AnimatedWallpaper.exe --stop` (para a animação e esquece o papel de parede).

## Uso

```
AnimatedWallpaper.exe "C:\caminho\video.mp4"   # aplica esse papel de parede
AnimatedWallpaper.exe                          # restaura o último papel de parede salvo
AnimatedWallpaper.exe --stop                   # para e esquece o papel de parede
AnimatedWallpaper.exe --register               # registra novamente o menu de contexto
AnimatedWallpaper.exe --unregister             # remove o menu e a inicialização automática
```

Configuração e log: `%APPDATA%\AnimatedWallpaper\config.json` e `log.txt`.

## Trocar o ícone

Substitua `assets\icon.ico` (ou gere novamente o `.ico` a partir do seu logo com `tools\build-icon.ps1`)
e reinstale, ou execute `AnimatedWallpaper.exe --register`. O menu de contexto aponta diretamente
para esse arquivo, então não é preciso recompilar.

## Consumo de memória

Medido com o executável instalado em uma tela 1080p:

| Conteúdo | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20,6 MB | 15 |
| MP4 720p | 48,8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

Vídeos acima de 1440p usam automaticamente decodificação por hardware (escala na GPU e mantém os
fps, ao custo de mais RAM). Para computadores com pouca memória, convém usar conteúdo em 720p ou GIF.

## Compilar

Requisitos:

- [Rust](https://rustup.rs/) (toolchain MSVC)
- [Inno Setup 6/7](https://jrsoftware.org/isinfo.php) (apenas para o instalador)

```powershell
.\build.ps1
```

Gera `target\release\AnimatedWallpaper.exe` e `dist\AnimatedWallpaper-Setup-<version>.exe`.

## Estrutura

```
src\main.rs    CLI, laço de reprodução e ritmo de frames
src\win.rs     WorkerW, janela filha e tela GDI (DIB/BitBlt)
src\media.rs   decodificadores (Media Foundation + GIF) e conversão NV12 -> BGRA
src\config.rs  config.json e log em %APPDATA%
src\reg.rs     menu de contexto único e inicialização com o Windows
assets\         icon.ico
installer.iss   script do Inno Setup
build.ps1       compila exe + instalador
tools\          build-icon.ps1 (gera novamente o .ico a partir do logo)
sources\        logos originais
```

## Licença

[MIT](LICENSE.md) © 2026 Metal