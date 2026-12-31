# kurobe

Daemon e CLI de monitoramento de sistema multiplataforma para displays USB IPS TURZX / Turing 3.5" (320×480) no Linux e Windows.

## Destaques

- Binário nativo em Rust para Linux e Windows 10/11
- Driver serial USB Rev A com autodescoberta via sysfs no Linux e COM/USB no Windows
- Diff por retângulos sujos com orçamento de banda de 165 KB/s e coalescing do quadro mais recente
- Escala semântica de cores e alert tint configurável para pressão térmica e de carga
- Páginas e widgets declarativos em YAML com templates de formatação
- Presets de tema, sobrescritas personalizadas e hot reload com debounce
- Agenda noturna de escurecimento/desligamento e tela crítica de away em bloqueio, suspensão ou encerramento
- Preview e demo sintético headless pela CLI sem necessidade de hardware
- Canal de controle local via Unix socket no Linux ou loopback TCP com token no Windows, além de serviço user do systemd no Linux
- Painel de controle de tamanho fixo e ícone de bandeja opcionais (`kurobe-panel`), compilados separadamente via feature `panel`

## Pré-requisitos

- **Linux (x86_64 ou aarch64) ou Windows 10/11 (x86_64)** — Linux usa `/proc`, `/sys` e `/dev/ttyACM*`/`/dev/ttyUSB*`; Windows usa portas seriais USB `COMx` e telemetria via `sysinfo` (`preview` e `demo` funcionam sem display em ambos)
- **Rust 1.85+** — apenas para compilar a partir do código-fonte; a release Linux é um binário estaticamente linkado e a release Windows é `kurobe.exe`
- **make** — ponto de entrada para build, testes e instalação
- **mingw-w64 + `rustup target add x86_64-pc-windows-gnu`** — necessário apenas para cross-compilar o executável Windows no Linux (`make build-windows`)
- **dpkg-deb** — necessário apenas para `make deb`

## Instalação

### Compilar a partir do código-fonte

```bash
git clone https://github.com/carlosrabelo-ai/kurobe.git
cd kurobe
make build-linux       # Release Linux -> target/release/kurobe
make build-panel-linux # Painel de controle + bandeja opcionais -> target/release/kurobe-panel
make build-windows     # Release Windows -> target/release/kurobe.exe (requer toolchain cruzada)
make build-panel-windows # Painel Windows opcional -> target/release/kurobe-panel.exe
```

### Instalação

```bash
make install              # instalação local para o usuário em ~/.local/bin
make uninstall            # remove de ~/.local/bin
make install-system       # cópia global para /usr/local/bin (sudo apenas se necessário)
make uninstall-system     # remove de /usr/local/bin (sudo apenas se necessário)
make deb                  # gera dist/kurobe_<version>_<arch>.deb (binário em /usr/bin)
sudo dpkg -i dist/kurobe_*.deb
sudo dpkg -r kurobe
```

Rust 1.85+ e `make` são necessários apenas para compilar a partir do código-fonte; não há dependências de execução além das bibliotecas do sistema operacional e da porta serial do painel. No Windows, execute `target\release\kurobe.exe` diretamente.

## Início Rápido

```bash
make build
./target/debug/kurobe preview --mock --out target/preview
./target/debug/kurobe run
```

## Uso

Execute o daemon, gere previews PNG offline ou loops de demo sintéticos e controle o daemon em execução pela CLI:

```bash
# Daemon
kurobe run

# Preview headless (renderiza cada página em <out>/<page-id>.png)
kurobe preview --mock --out target/preview
kurobe preview --mock --theme nebula --rotate 0 --out target/preview

# Loop de demo sintético (grava <out>/frame-<6-digit>-<page-id>.png)
kurobe demo --frames 3 --interval-ms 100 --out target/demo
kurobe demo --theme ember --rotate 90 --out target/demo

# Controle do daemon ativo (endpoint local: control.sock no Linux, control.addr no Windows)
kurobe brightness 60
kurobe page gpu
kurobe page next
kurobe page prev
kurobe off
kurobe on
kurobe theme nebula
kurobe status

# Painel gráfico opcional e bandeja do sistema (após make build-panel)
make run-panel
```

Os comandos de controle nunca acessam o display diretamente; eles se conectam ao endpoint local do daemon (Unix socket `control.sock` no Linux, endereço TCP de loopback e token bearer de 32 caracteres hexadecimais em `control.addr` no Windows) e funcionam mesmo com o painel desconectado.

Códigos de saída: `0` em sucesso, `1` em erros de execução ou do daemon (como daemon inativo ou resposta `ERR` do servidor) e `2` em erros de uso ou validação de argumentos.

No Linux, uma unidade systemd de usuário de exemplo está em [contrib/systemd/kurobe.service](contrib/systemd/kurobe.service) (altere para `ExecStart=/usr/bin/kurobe run` quando instalado via `.deb`). Consulte [docs/CLI.md](docs/CLI.md) e [docs/CONFIGURATION.md](docs/CONFIGURATION.md) para detalhes completos.

## Configuração

A configuração fica em dois arquivos YAML, `config.yaml` e `pages.yaml`, dentro do diretório de configuração:

- **Linux**: `$XDG_CONFIG_HOME/kurobe` ou `$HOME/.config/kurobe` (sobrescreva com `--config-dir`)
- **Windows**: `%APPDATA%\kurobe` (sobrescreva com `--config-dir`)

Os diretórios de estado e runtime armazenam o lock do daemon, a flag de recuperação após encerramento anormal e o endpoint de controle:

- `--state-dir` (`running.flag`, `daemon.lock`): `$XDG_STATE_HOME/kurobe` / `$HOME/.local/state/kurobe` no Linux; `%LOCALAPPDATA%\kurobe` no Windows
- `--runtime-dir` (`control.sock` no Linux, `control.addr` no Windows): `$XDG_RUNTIME_DIR/kurobe` / `/tmp/kurobe-<uid>` no Linux; `%LOCALAPPDATA%\kurobe\run` no Windows

Trecho de exemplo de `config.yaml`:

```yaml
refresh_s: 1.0
home_page: overview
display:
  rotate: 90
  brightness: 100
  mode: normal
  device:
    profile: turzx-rev-a
    vid: 0x1a86
    pid: 0x5722
night:
  enabled: false
  from: "23:00"
  to: "07:00"
  mode: dim
  brightness: 10
theme:
  preset: default
hot_reload: true
```

Quando `hot_reload` está ativado, edições em `config.yaml`, `pages.yaml`, `themes/*.yaml` e assets PNG são recarregadas após um debounce de 200 ms. YAML inválido mantém a configuração anterior com avisos em stderr, e arquivos ausentes usam os padrões embutidos. Consulte [docs/CONFIGURATION.md](docs/CONFIGURATION.md) e [docs/THEMING.md](docs/THEMING.md) para o esquema completo, definição de páginas, presets e regras de alert tint.

## Estrutura do Projeto

```text
Makefile                 # Orquestrador raiz (delega para kurobe/Makefile)
.make/                   # Scripts de build, teste, instalação e empacotamento
.cargo/config.toml       # target-dir = "target"
target/                  # Saída de build (target/debug/, target/release/, kurobe.exe), ignorada pelo git
kurobe/                  # Pacote Rust (src/, tests/, examples/, assets/)
contrib/systemd/         # Unidade systemd de usuário de exemplo para Linux
docs/                    # Guias públicos
specs/                   # Especificações arquiteturais
```

## Desenvolvimento

```bash
make build             # Build de debug em target/debug/kurobe
make build-linux       # Build de release em target/release/kurobe
make build-windows     # Cross-build de release Windows em target/release/kurobe.exe
make build-panel       # Build de debug de kurobe-panel em target/debug/kurobe-panel
make build-panel-linux # Build de release de kurobe-panel em target/release/kurobe-panel
make build-panel-windows # Cross-build de release Windows kurobe-panel.exe
make run-panel         # Executa o binário debug kurobe-panel
make test              # Executa cargo test
make quality           # Formatação, clippy e testes
make install           # Instala kurobe (e kurobe-panel se compilado) em ~/.local/bin
make uninstall         # Remove de ~/.local/bin
make install-system    # Instala o binário em /usr/local/bin
make uninstall-system  # Remove de /usr/local/bin
make deb               # Gera o pacote .deb em dist/ (binário em /usr/bin)
```

## Contribuição

1. Faça um fork do repositório
2. Crie uma branch de feature: `git checkout -b feat/descricao`
3. Faça commits com Conventional Commits: `git commit -m "feat: add X"`
4. Envie a branch e abra um pull request

## Licença

Este projeto está licenciado sob a Licença MIT — consulte [LICENSE](LICENSE) para mais detalhes.
