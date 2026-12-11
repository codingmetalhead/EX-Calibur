![EX-Calibur](sources/excalibur.png)

<p align="center">
  <a href="README.md">English</a> · <a href="README.es.md">Español</a> · <b>Português</b>
</p>

O **EX-Calibur** é um companheiro de desktop leve para Windows, escrito em **Rust**: um papel de
parede animado, uma barra de tarefas personalizável e um lançador rápido em um único app pequeno.
Sem Electron, sem WebView, sem players externos. Usa apenas APIs nativas do Windows (Media
Foundation para o vídeo e Win32 puro para a interface).

- **Minúsculo**: instalador de ~1 MB e um único `.exe`.
- **Pouca RAM**: 20 MB com um GIF de fundo, ~49 MB com vídeo 720p.
- **Sem permissões de administrador**.
- **Roda na bandeja do sistema** e pode iniciar com o Windows.

## Recursos

### Papel de parede animado

Use um **MP4, WebM ou GIF** como papel de parede. A animação é desenhada *atrás dos ícones da
área de trabalho*, então o desktop continua funcionando normalmente.

- Shift + clique direito em um vídeo ou GIF → **Definir como papel de parede animado**.
- O papel de parede é restaurado automaticamente ao iniciar o Windows.
- Vídeos acima de 1440p usam decodificação por hardware para manter a fluidez.

### Barra de tarefas

Uma barra limpa e moderna para alternar entre janelas.

- Botões de início/menu e os ícones das suas **janelas abertas**, com a janela ativa destacada.
- **Botão Apps**: abre uma grade com todas as janelas abertas, bem ao lado do botão. Clique em
  uma para ir até ela.
- **Botão de processos (⌄)**: abre a lista de processos para fechar apps travados ou que você não
  precisa mais.
- **Relógio** logo ao lado, sempre visível.
- Totalmente **personalizável**: cores, tamanhos, espaçamento, cantos arredondados e posição da
  barra, seja fixada em uma borda da tela ou flutuante.

### Lançador

Uma caixa de busca para abrir qualquer coisa rapidamente.

- Digite para encontrar e abrir seus apps instalados.
- Mude para a **visualização de processos** para ver o que está em execução e fechar com um
  clique ou com a tecla `Del`.
- Fecha sozinho ao clicar fora ou pressionar `Esc`.

### Widgets de área de trabalho

Pequenos widgets de vidro que ficam na sua área de trabalho. Clique no quadrado **+** para
escolher um tipo:

- **Pastas**: reúna arquivos e atalhos em um widget de pasta (arraste-os para dentro). Enquanto
  estiverem dentro, somem da área de trabalho, e voltam ao removê-los da pasta ou ao fechar o
  EX-Calibur.
- **Ajustes de papel de parede**: miniaturas dos seus fundos, adicione ou remova, escolha o atual
  e ajuste velocidade, opacidade e transição com sliders.
- **Multimídia**: anterior / reproduzir-pausar / próximo, barra de progresso e volume do que
  estiver tocando.
- **Relógio**.
- **Desempenho**: barras de CPU, RAM e GPU; expanda para ver um gráfico de histórico e os
  processos que mais consomem.

Mova-os para onde quiser, redimensione as pastas pelos cantos ou solte-os perto de uma borda da
tela para **acoplá-los** em uma barra de vidro que amplia o widget sob o cursor. As posições são
salvas e restauradas ao iniciar.

### Bandeja do sistema

O EX-Calibur fica na bandeja. Clique com o botão direito no ícone para abrir as **Configurações**
ou **Sair** do app por completo.

## Instalação

1. Baixe `EX-Calibur-Setup-x.y.z.exe` em [Releases](../../releases).
2. Execute-o. Ele instala em `%LOCALAPPDATA%\Programs\EX-Calibur` e não exige permissões de
   administrador.
3. Abra o EX-Calibur e use o ícone da bandeja para acessar as **Configurações**.

## Fechar e desinstalar

- **Fechar por completo**: abra os ícones ocultos da barra do Windows (o botão **˄** ao lado do
  relógio), clique com o botão direito no ícone do EX-Calibur e escolha **Sair**. Isso fecha todo
  o app e devolve à área de trabalho os ícones que estavam ocultos dentro das pastas.
- **Desinstalar**: **Configurações do Windows → Aplicativos → Aplicativos instalados →
  EX-Calibur → Desinstalar**. Também remove a entrada do menu de contexto e a inicialização
  automática.
- Opcional: execute antes `EX-Calibur.exe --stop` para parar a animação e esquecer o papel de
  parede.

## Uso

```
EX-Calibur.exe "C:\caminho\video.mp4"   # aplica esse papel de parede
EX-Calibur.exe                          # inicia o app / restaura o último papel de parede
EX-Calibur.exe --stop                   # para e esquece o papel de parede
EX-Calibur.exe --register               # registra novamente a entrada do menu de contexto
EX-Calibur.exe --unregister             # remove a entrada do menu e a inicialização automática
```

Configuração e log: `%APPDATA%\EX-Calibur\config.json` e `log.txt`.

## Personalização

- **Tema e barra**: em **Configurações**, no menu da bandeja.
- **Ícone**: substitua `assets\icon.ico` e execute `EX-Calibur.exe --register`. O menu de
  contexto aponta diretamente para esse arquivo, então não é preciso recompilar.

## Desempenho

Uso de memória do papel de parede animado, medido em uma tela 1080p:

| Conteúdo | RAM (Working Set) | FPS |
| --- | --- | --- |
| GIF | 20.6 MB | 15 |
| MP4 720p | 48.8 MB | 27 |
| MP4 1080p | 70 MB | 24 |
| WebM 1080p | 59 MB | 25 |
| MP4 4K60 | ~253 MB | 27 |

Para máquinas com muito pouca memória, recomenda-se conteúdo em 720p ou GIFs.

## Licença

[MIT](LICENSE.md) © 2026 Metal