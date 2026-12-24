# V-Shell

## Atalhos no Hyprland

No `hyprland.lua`, adicione as associações às ações IPC na seção de atalhos do V-Shell.

```lua
hl.bind("SUPER + R", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-launcher"))
hl.bind("SUPER + K", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-dashboard"))
hl.bind("SUPER + SHIFT + W", hl.dsp.exec_cmd("amane ipc call v-shell-toggle-power-menu"))
hl.bind("SUPER + L", hl.dsp.exec_cmd("amane ipc call v-shell-lock"))
```

- **Launcher** — digite para buscar, use ↑/↓ para selecionar e Enter para abrir. Os ícones são declarados nos atalhos `.desktop` e exibidos em espaços quadrados, incluindo os atalhos criados pelo Steam.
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
`gtk-application-prefer-dark-theme` no GTK 3 e 4. O tema, os arquivos CSS e
as paletas e plugins do Qt continuam sob controle do usuário. Aplicativos
que ignoram a preferência de aparência do sistema ou usam um tema de
variante fixa podem manter a mesma aparência nos dois modos.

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

## V-Shell rail compile fix

This patch fixes the two Rust errors shown by `amane dev` after the rail update.

## 1. Replace `src/special_workspace.rs`

Copy the included `src/special_workspace.rs` into `~/Projects/V-Shell/src/special_workspace.rs`.

The fix removes the call to `Service::quiet()`, which is `pub(crate)` inside Amane. It now checks the current state with `Self::read()` and returns before acquiring the write guard when an event does not change anything. A write notification is therefore emitted only for an actual state change.

## 2. Add `serde_json` to the manifest Amane actually builds

The error path shows that `amane dev` is compiling the generated project at `~/.cache/amane/project`, not using only the manifest at the V-Shell root. Add the direct dependency to that generated manifest:

```bash
cargo add serde_json@1.0.154 --manifest-path ~/.cache/amane/project/Cargo.toml
```

The V-Shell root `Cargo.toml` already has `serde_json = "1.0.154"` in the rail-update package, but the generated manifest used by `amane dev` needs its own direct dependency declaration.

If `cargo add` is unavailable, add this under `[dependencies]` in `~/.cache/amane/project/Cargo.toml`:

```toml
serde_json = "1.0.154"
```

Then run:

```bash
cd ~/Projects/V-Shell
cargo fmt
amane dev
```

The `dead_code` warning for `focus::set` is unrelated and does not stop compilation.
