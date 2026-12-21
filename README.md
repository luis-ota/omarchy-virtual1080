# Omarchy Virtual 1080

Utilitário Rust para uma área de trabalho Full HD em um monitor HD,
usando o compositor do Omarchy/Hyprland 0.57 (configuração Lua).

```text
Aplicativos: 1920×1080 → VIRTUAL1080 → espelhamento GPU → Acer: 1366×768
Notebook:   1920×1080 → eDP-1 (área de trabalho independente)
```

Cria `VIRTUAL1080` em **1920×1080 a 60 Hz**, renderizado pelo compositor,
e usa o espelhamento da GPU para exibi-lo no Acer G185HV em seu modo
físico **1366×768 a 59,79 Hz**. O notebook continua independente.
A redução de escala aumenta a área útil; não aumenta os pixels físicos.

```sh
monitor-1080 on
monitor-1080 status
monitor-1080 off
```

## Instalação

Requisitos: Linux, Rust 1.89 ou superior, Cargo, Hyprland com API Lua,
`hyprctl` no PATH e uma sessão gráfica systemd de usuário (como no Omarchy).
Esta versão é específica para **Acer G185HV em HDMI-A-1** e notebook em
**eDP-1**. Não tenta enviar um sinal físico de 1080p ao Acer.

Execute dentro do repositório:

```sh
cargo build --release --locked
install -Dm755 target/release/monitor-1080 ~/.local/bin/monitor-1080
install -Dm644 systemd/monitor-1080.service ~/.config/systemd/user/monitor-1080.service
install -Dm644 hypr/virtual1080.lua ~/.config/hypr/virtual1080.lua
```

Adicione ao final de `~/.config/hypr/monitors.lua`, depois das suas regras:

```lua
require("hypr.virtual1080").configure({ external_left = true })
```

Use `false` se o monitor externo estiver à direita. Esse pequeno fragmento
de configuração nativa Lua evita sobreposições temporárias durante reloads;
o controlador permanece em Rust. Depois execute:

```sh
systemctl --user daemon-reload
omarchy hyprland monitor internal mirror off
monitor-1080 on
systemctl --user enable --now monitor-1080.service
```

## Funcionamento e reversão

O serviço de usuário `monitor-1080.service` reaplica a configuração após
recarregamentos e conexões. Só ativa para o modelo Acer G185HV na porta
`HDMI-A-1`, sem exigir um número de série específico.
O estado ativado/desativado fica em `~/.local/state/monitor-1080/enabled`.
As regras nativas existentes em `~/.config/hypr/monitors.lua` são usadas
ao desativar a tela virtual; o fragmento só atua enquanto ela está ativada.
O lado do notebook é preservado com base nas posições iniciais. O monitor
virtual recebe seu próprio bloco de workspaces do Omarchy.

Para voltar à resolução nativa, execute `monitor-1080 off`. A preferência
fica salva e o serviço não reativa o modo sozinho. Ao desconectar o Acer,
o serviço remove a tela virtual; ao reconectar, recria-a se estiver ativada.
Se a verificação da ativação falhar, desativa a preferência e tenta restaurar
a configuração nativa.

```sh
systemctl --user status monitor-1080.service
journalctl --user -u monitor-1080.service -n 30
```

## Desenvolvimento

```sh
cargo test --offline
cargo build --release --offline
install -m755 target/release/monitor-1080 ~/.local/bin/monitor-1080
```

O modo `--offline` exige dependências já presentes no cache do Cargo.
Os testes cobrem a ligação real de espelhamento, resolução lógica, modo
físico, identificação do monitor e monitores temporariamente adormecidos.
Também verificam que o notebook permanece independente, sem espelhamento.
O layout lógico é validado para rejeitar sobreposições. A ativação cria
a tela virtual fora da área ocupada antes de montar o layout final.
O teste real precisa ser feito dentro de uma sessão Hyprland.

### Espelhamento do notebook

O modo de espelhamento interno do Omarchy precisa estar desativado. Ele
salva uma regra que copia `eDP-1` para os monitores externos a cada reload,
conflitando com a tela virtual independente. O comando `on` detecta esse
conflito. A reversão desconecta o espelho antes de remover sua origem.
