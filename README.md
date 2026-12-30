# V-Shell

## Instalação

Use o V-Shell em uma sessão Wayland do Hyprland. Antes de compilar, instale
Git e uma versão estável atual do Rust com Cargo (`sudo pacman -S --needed
git rust` no Arch Linux, se ainda não tiver essas ferramentas). Adicione
`~/.cargo/bin` ao `PATH` na configuração do seu shell. Instale também o
driver Vulkan da sua GPU, como `vulkan-intel` ou `vulkan-radeon` no Arch Linux.

### Preparar o fork do Amane

Use a branch `main` do [fork GustavoCarmo11/amane](https://github.com/GustavoCarmo11/amane).
Ela deve incluir o commit `56d0097` ou um descendente. O V-Shell usa APIs do
fork para a repetição das setas no launcher, o registro de itens do tray, a
reprodução de wallpapers de vídeo e a transição do bloqueio de sessão.
O `install.sh` instala as bibliotecas de sistema em distribuições com
`pacman`, `apt` ou `dnf` e compila o CLI.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p ~/Projects
cd ~/Projects
git clone --branch main https://github.com/GustavoCarmo11/amane.git
sh ./amane/install.sh
command -v amane
```

O CLI instalado em `~/.cargo/bin/amane` leva uma cópia da biblioteca dentro do
binário. Ao rodar `amane compile` ou `amane dev`, ele extrai essa biblioteca
para `${XDG_CACHE_HOME:-$HOME/.cache}/amane/library` e gera os manifestos
necessários, já com `serde_json`. Confira o caminho impresso por
`command -v amane` para identificar o CLI em uso.

### Compilar e rodar o V-Shell

```sh
cd ~/Projects
git clone https://github.com/GustavoCarmo11/G-Shell.git V-Shell
cd V-Shell
cargo install --path color-worker
amane target "$PWD"
amane compile
```

Instale as fontes **Roboto**, **Adwaita Sans** e **Material Symbols Rounded**
para a interface. No Arch, as duas primeiras vêm de `ttf-roboto` e
`adwaita-fonts`. Para instalar Material Symbols Rounded manualmente, coloque
o TTF em `~/.local/share/fonts` e rode `fc-cache -f`. Confira as famílias
disponíveis com `fc-list : family`.

Além das dependências descritas nas seções abaixo, instale os componentes
que correspondem aos recursos que você usa. Os nomes dos pacotes abaixo
são do Arch Linux.

| Recurso | Dependência e configuração |
| --- | --- |
| Wi-Fi | `networkmanager`, com `NetworkManager.service` ativo |
| Bluetooth e bateria dos dispositivos | `bluez`, com `bluetooth.service` ativo. A carga aparece para dispositivos que a informam ao BlueZ |
| Volume, microfone e saídas de áudio | PulseAudio ou PipeWire com `pipewire-pulse` e WirePlumber. `libpulse` fornece o `pactl` usado para listar dispositivos |
| Perfis de energia | `power-profiles-daemon`, com `power-profiles-daemon.service` ativo |
| Visualizador e mídia | `cava` para o espectro e `curl` para capas remotas e letras |
| Brilho da tela interna | `brightnessctl` |
| Launcher de aplicativos de terminal | `kitty` |

Se acabou de instalar o BlueZ e quer ativá-lo agora e nos próximos boots,
use `sudo systemctl enable --now bluetooth.service`. Para iniciar o
V-Shell manualmente na sessão do Hyprland, use `amane run`. Durante o
desenvolvimento, `amane dev` recompila e reinicia o shell ao salvar.

### Atualizar ou desenvolver o fork

Para atualizar sua cópia do fork, confira `git status --short` em
`~/Projects/amane`, entre na branch `main` com `git switch main` e rode
`git pull --ff-only origin main`. O remoto `origin` aponta para o fork.
Se você já tem mudanças locais que quer testar, comece pela reinstalação
abaixo. Reinstale o CLI a cada mudança na biblioteca e encerre qualquer
`amane dev` em execução antes de iniciar uma instância nova.

```sh
cd ~/Projects/amane
cargo install --path cli --locked --force
cd ~/Projects/V-Shell
amane target "$PWD"
amane compile
```

Inicie o resultado com `amane run` ou use `amane dev` durante o desenvolvimento.
Se a compilação reclamar de um método como `repeat_vertical_arrows`, confira o
caminho do CLI com `command -v amane` e reinstale o CLI a partir do fork.

### Iniciar com o Hyprland

Depois de `amane compile`, adicione a linha abaixo ao callback
`hl.on("hyprland.start", function() ... end)` do seu `hyprland.lua`
(normalmente em `~/.config/hypr/`). Se ainda não houver um callback, use
o bloco completo. Desative a inicialização do Caelestia e do monitor de
paleta dele se for usar o V-Shell como shell da sessão.

```lua
hl.on("hyprland.start", function()
    hl.exec_cmd([["$HOME/.cargo/bin/amane" run]])
end)
```

O V-Shell inicia ao entrar no Hyprland. Para publicar uma alteração e
recarregar a instância iniciada dessa forma na sessão atual, use
`amane compile --restart`.

## Atalhos no Hyprland

No `hyprland.lua`, adicione as associações às ações IPC na seção de atalhos do V-Shell.

```lua
hl.bind("SUPER + R", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-launcher"))
hl.bind("SUPER + K", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-dashboard"))
hl.bind("SUPER + SHIFT + W", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-power-menu"))
hl.bind("SUPER + L", hl.dsp.exec_cmd("amane ipc call v-shell-lock"))
```

- **Launcher** — digite para buscar, pressione ou segure ↑/↓ para percorrer os resultados e use Enter para abrir. Os ícones são declarados nos atalhos `.desktop` e exibidos em espaços quadrados, incluindo os atalhos criados pelo Steam.
- **Dashboard** — Tab avança uma seção e Shift+Tab volta. O painel reabre na última seção. Na visão geral, ←/→ mudam o mês do calendário. Home e reabrir o painel voltam ao mês atual. Em Música, ←/→ selecionam os controles de reprodução e ↑/↓ pulam entre versos sincronizados ou rolam letras sem marcação de tempo. Clique em um verso sincronizado ou arraste a barra de progresso para mudar a posição, se o player permitir. Em Wallpapers, clique numa imagem ou use ←/→ para pré-visualizar o papel de parede e suas cores. **Aplicar wallpaper**, Enter ou Espaço confirmam a prévia. Trocar de seção ou fechar o painel descarta a prévia. A seção reabre com o wallpaper aplicado no centro.
- **Energia** — o atalho ou o último ícone da barra abre o menu de sessão. Use ↑/↓ para escolher e Enter para acionar.
- **Bloqueio de sessão** — Super+L abre a tela de bloqueio. O `grim` captura o desktop de cada monitor em memória para aplicar o desfoque. Se a captura falhar, a tela usa o papel de parede desfocado. Digite a senha da sessão e pressione Enter para desbloquear. Esc limpa o campo de senha. O bloqueio usa `ext-session-lock-v1` e o PAM `login` do sistema.
- **Esc** fecha o painel aberto e devolve o foco ao compositor.

O seletor percorre `~/Pictures/Wallpapers` e suas subpastas. Um arquivo em `~/Pictures/Wallpapers/Anim/wallpaper.mp4` aparece como `Anim/wallpaper.mp4`. Instale o FFmpeg para reproduzir MP4, M4V, MOV, WebM, MKV e GIF no desktop. Os vídeos rodam em loop, sem áudio, a até 24 quadros por segundo e 1920×1200. O seletor usa um quadro como miniatura, e o extrator usa esse quadro para gerar a paleta.

O painel de volume e brilho abre ao passar o cursor pelo centro da borda direita. As teclas de volume e brilho também podem exibi-lo por um instante com `amane ipc call v-shell-media-feedback volume` ou `amane ipc call v-shell-media-feedback brightness` após o ajuste. O brilho usa o backlight do sistema ou DDC/CI em monitores compatíveis com `ddcutil`.

Para aplicar o desfoque por trás do fundo translúcido do shell, habilite o blur da camada no Hyprland.

```lua
hl.layer_rule({
    name = "v-shell-blur",
    match = { namespace = "caelestia-rs-bar" },
    blur = true,
    ignore_alpha = 0.15,
})
```

## Integração da paleta com o desktop

O V-Shell publica o modo claro ou escuro e a paleta ativa em
`${XDG_STATE_HOME:-$HOME/.local/state}/v-shell/scheme.json`. A paleta muda
quando um wallpaper é confirmado ou o modo é alternado na barra.

O V-Shell inicia `scripts/v-shell-scheme-watch` a partir do diretório do projeto
e o encerra ao sair. O monitor requer
Python 3, `inotifywait` e `flock`. Ele aplica o esquema ao iniciar e sempre
que o V-Shell o atualiza. Na raiz do projeto, use
`./scripts/v-shell-apply-scheme` para aplicar a paleta uma vez. A integração atualiza as bordas e
cores das sombras do Hyprland, o cursor Bibata, a paleta `caelestia` do
Starship e o arquivo `kitty/caelestia-colors.conf` já usado pelo Kitty.
Execute apenas o monitor do shell ativo, pois os dois usam os mesmos destinos.

O V-Shell comunica a preferência por modo claro ou escuro via
`org.gnome.desktop.interface color-scheme` e ajusta
`gtk-application-prefer-dark-theme` no GTK 3 e 4. Um bloco gerenciado em cada
`gtk.css` aplica as cores do wallpaper aos acentos, fundos, barras de título
e seleções dos temas compatíveis, incluindo adw-gtk3 e libadwaita. O tema
escolhido, as demais regras CSS e a configuração do Qt são preservados.
Reabra aplicativos que ainda estiverem usando o CSS anterior.
Com o Papirus instalado, as pastas do Thunar acompanham o acento pela
variante mais próxima da paleta do V-Shell. O tema de ícones derivado fica em
`${XDG_DATA_HOME:-$HOME/.local/share}/icons` e usa um nome próprio. O monitor
restaura o Papirus original ao sair se a variante do V-Shell ainda estiver ativa.

### Foto de perfil

O botão de câmera no dashboard abre o Thunar na pasta de imagens. Clique com
o botão direito na foto e escolha **Enviar para → Foto de perfil do V-Shell**.
O botão instala essa ação em `${XDG_DATA_HOME:-$HOME/.local/share}/Thunar/sendto`.
O script usa Pillow (`python-pillow` no Arch) para ajustar a orientação e
recortar a imagem no centro, salva um PNG de até 768 × 768 em `~/.face` e
atualiza o dashboard e o próximo bloqueio. A imagem de origem permanece intacta.

### Cores do terminal

O extrator gera os 16 valores ANSI do Kitty nos modos claro e escuro com
harmonização HCT. Após atualizar o extrator com
`cargo install --path color-worker --force`, os caches antigos são
atualizados quando o V-Shell precisa de cada paleta.
