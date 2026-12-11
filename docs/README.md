# Documentação de desenvolvimento

Ponto de partida para quem vai mexer no Better Notepad, pessoa ou agente. Nestes arquivos, "o usuário" é o autor do projeto, que decide o que entra; quem usa o app é chamado de outro jeito. Para contribuir de fora, veja também [CONTRIBUTING.md](../CONTRIBUTING.md).

**O código é a fonte da verdade.** Estes arquivos dizem onde procurar e por que as coisas são como são. Antes de corrigir ou criar algo, leia o código envolvido. Se ele contradisser a documentação, vale o código: corrija a documentação na mesma mudança.

**Mudou o app, atualize a documentação.** Features novas, mudanças de funcionamento, substituições e remoções precisam aparecer aqui. Veja [o que atualizar](#atualizar-a-documentação-obrigatório).

## Índice

| Arquivo | Leia quando |
|---|---|
| [arquitetura.md](arquitetura.md) | For mexer em qualquer parte: módulos, fluxos principais e regras que não podem ser quebradas |
| [notas.md](notas.md) | For tocar em Scintilla, Win32, banco, build ou testes: decisões e armadilhas já descobertas |
| [backlog.md](backlog.md) | For escolher o que fazer, ou quiser saber se uma limitação já é conhecida |

## O projeto

Substituto do Bloco de Notas do Windows, o mais leve possível. A leveza é a prioridade: ela decide empates entre soluções.

- **Stack:** Rust, Win32 nativo (`windows-sys`), editor [Scintilla](https://scintilla.org) compilado junto, SQLite embutido (`rusqlite`). Markdown lido com `pulldown-cmark` e mostrado formatado num RichEdit do próprio Windows. Imagens lidas e gravadas pelo GDI+ do Windows.
- **Plataforma:** Windows 11 x64. Linux e Mac são desejáveis no futuro.
- **Idioma:** interface, comentários, commits e documentação em português; identificadores em inglês.
- **Estado (dezembro de 2026):** v1 completa (paridade com o Bloco de Notas clássico, abas e sessão). Etapa 4, das modificações pedidas pelo usuário, em andamento: conforto nas abas, grupos de abas, arquivos e barra de busca, atalhos de edição do VS Code, Markdown (cores, visão formatada e barra de formatação), imagens no texto, instalação e barra lateral com favoritos e pastas fixadas, sumário das seções e abas passadas entre janelas, prontos (ver [backlog.md](backlog.md)). Publicado (página e Releases no GitHub); a versão atual é a do `Cargo.toml`. A 1.0.0 trouxe instalador (Inno Setup), licença MIT, menu Ajuda e aviso de erro; a 1.1.0, o aviso de versão nova; a 1.2.0, números de linha, contador na busca e diálogos no tema escuro; a 1.3.0, o sumário das seções; a 1.4.0, mandar abas para outra janela. O plano de publicação está em [backlog.md](backlog.md#pendente).

| | Meta | Última medição |
|---|---|---|
| Abertura | menos de 50 ms | cerca de 100 ms; 280 ms na primeira vez |
| RAM | menos de 20 MB | 19 MB, sendo uns 3 MB privados |
| `.exe` | até 3 MB | 2,8 MB |

O usuário achou a abertura rápida. A meta de 50 ms não foi atingida, e quase todo o tempo é do próprio Windows (ver [notas.md](notas.md#desempenho)).

## Mapa do repositório

| Caminho | Conteúdo |
|---|---|
| `src/document.rs` | Codificações, fim de linha, leitura e gravação de arquivos. Portátil |
| `src/store.rs` | Banco SQLite. Portátil |
| `src/markdown.rs` | Markdown: cores linha a linha para o editor e conversão para RTF. Portátil |
| `src/markup.rs` | Ações da barra de formatação do Markdown (negrito, títulos, listas...) sobre o texto das linhas. Portátil |
| `src/outline.rs` | Sumário: achar os títulos (`#`, `##`...) do texto e localizá-los na visão formatada. Portátil |
| `src/update.rs` | Aviso de versão nova: ler a versão na resposta do GitHub e comparar versões. Portátil |
| `src/images.rs` | Imagens no texto: reconhecer e montar `![título](caminho)` e reescrever caminhos. Portátil |
| `src/scintilla.rs` | Trecho de `Scintilla.h` declarado à mão |
| `src/win.rs` | Janela, mensagens, comandos, menus, salvar, barra de status |
| `src/win/editor.rs` | Operações sobre um editor: texto, desfazer, linhas, vários cursores, busca, estilo |
| `src/win/tabs.rs` | Lista de abas, abrir/trocar/fechar/reabrir, grupos, mudanças no disco, barra de abas |
| `src/win/session.rs` | Ligação com o banco, configurações, arquivos recentes, conversa entre janelas |
| `src/win/highlight.rs` | Cores do Markdown no editor (pinta o que o Scintilla pede) e aparência dos selos de imagem, em todos os arquivos |
| `src/win/preview.rs` | Visão formatada do Markdown (RichEdit só de leitura) e cliques em links |
| `src/win/pathbar.rs` | Barra do caminho, no topo: botão da barra lateral, caminho do arquivo da aba ativa e botão para abrir a pasta dele |
| `src/win/sidebar.rs` | Barra lateral, à esquerda do editor, com as seções "Favoritos" e "Pastas fixadas" |
| `src/win/explorer.rs` | Pastas fixadas da barra lateral: as pastas, a árvore lida sob demanda e o diálogo de selecionar pasta ou arquivo |
| `src/win/outline.rs` | Sumário, à direita do editor: lista dos títulos, seção atual e navegação |
| `src/win/toolbar.rs` | Barra de formatação do Markdown, abaixo das abas, e suas dicas |
| `src/win/find.rs` | Barra de localizar e substituir |
| `src/win/goto.rs` | Diálogo de ir para linha |
| `src/win/prompt.rs` | Diálogos de um campo montados na memória: o modelo usado pelo ir para linha e o que pede um texto (nome do grupo) |
| `src/win/drop.rs` | Arrastar arquivos para a janela; imagens soltas no editor viram selos |
| `src/win/image.rs` | Imagens no texto: copiar para `imagens/`, colar da área de transferência, inserir, levar junto ao salvar |
| `src/win/picture.rs` | Ler, desenhar e gravar imagens com o GDI+ |
| `src/win/viewer.rs` | Visualizador de imagens no lugar do editor e miniatura ao parar o mouse sobre um selo |
| `src/win/print.rs` | Impressão e configuração de página |
| `src/win/update.rs` | Aviso de versão nova: consulta ao GitHub numa thread (WinHTTP), item na barra de menus e menu Ajuda |
| `src/win/theme.rs` | Tema claro/escuro e menu escuro |
| `third_party/scintilla` | Código do Scintilla 5.7.0, sem alterações |
| `build.rs`, `app.rc`, `app.manifest`, `icon.ico` | Ícone, versão do `.exe` (vinda do `Cargo.toml`), manifesto e opções do linker |
| `.cargo/config.toml` | CRT estático, para o `.exe` rodar sem instalar nada |
| `instalador.iss` | Instalador (Inno Setup), por usuário: copia o `.exe`, cria o atalho, registra os tipos de arquivo e desinstala. Gera `target/instalador/BetterNotepad-Setup.exe` |
| `instalar.ps1` | Compila o app e o instalador e instala (ou atualiza, ou desinstala) na máquina de quem desenvolve |
| `LICENSE`, `THIRD_PARTY_NOTICES.md` | Licença MIT e licenças do Scintilla e das dependências |
| `site/` | Página de download (GitHub Pages): `index.html`, ícone, a captura principal (`screenshot.png`, também no README) e as da galeria |
| `ferramentas/capturas/` | Scripts que refazem as capturas de tela da página, cada uma numa janela de teste com banco e arquivos de exemplo |
| `CONTRIBUTING.md`, `.github/ISSUE_TEMPLATE/` | Como contribuir e os formulários de issue (problema, ideia) |
| `.github/workflows/` | `ci.yml` (testes e clippy a cada push), `release.yml` (versão publicada a cada tag `v*`) e `pages.yml` (publica `site/`) |

## Onde mexer

| Para | Comece por |
|---|---|
| Criar um comando de menu ou atalho | `win.rs`: constante do ID, `command`, `create_menu` e a lista `accels` em `run`; `update_menu` se ele puder ficar marcado ou desabilitado |
| Criar uma configuração lembrada | `session.rs`: `load_settings` e `save_settings` |
| Guardar algo novo por aba | `Tab` e `snapshot` em `tabs.rs`; `SavedTab` e a tabela `tabs` em `store.rs` (o banco do usuário já existe: ver [notas.md](notas.md#banco)) |
| Mexer nos grupos de abas | `tabs.rs`: seção "Grupos" (ações e menus de botão direito), `arrange` (posições na barra), `tab_step` e `group_step` (arrastar), todos com testes; `SavedGroup` e a tabela `groups` em `store.rs`; as cores em `theme::GROUP_COLORS`, sempre no fim |
| Criar um comando de edição | `editor.rs`, como um só passo de desfazer (`one_step`); depois, como qualquer comando de menu. Os IDs de `NEXT_MATCH` a `LINE_ABOVE` só agem com o foco no editor |
| Mudar a busca | `find.rs` para a barra e suas teclas; `Query` em `editor.rs` para a busca em si |
| Mudar cores | `theme.rs`: `DARK_COLORS` e `colors`; dos grupos de abas, `GROUP_COLORS`; do Markdown, `markdown_palette` (visão formatada) e `highlight::define_styles` (editor) |
| Mudar a aparência do Markdown formatado | `Writer` em `markdown.rs`, que gera o RTF; `preview.rs` para posição, zoom e links |
| Mudar o que conta como título no sumário | `outline::headings`, com testes; as regras são as de `markdown::style_line` |
| Mudar o que é colorido no Markdown | `markdown::style_line`, com testes; os estilos são `Kind` |
| Mexer nos selos de imagem | O que conta como selo: `images::parse`, com testes. Aparência: `highlight::define_badge`. Apagar e selecionar: seção "Selos de imagem" de `editor.rs`, com testes. Onde a imagem vai parar: `image.rs`. Visualizador e miniatura: `viewer.rs` |
| Criar um botão de formatação do Markdown | `Action` e `apply` em `markup.rs`, com teste; um ID `MD_*` em `win.rs` (dentro do intervalo `MD_BOLD..=MD_RULE`), em `format_markdown` e no submenu Formatar > Markdown; o botão em `BUTTONS`, em `toolbar.rs` |
| Registrar outro tipo de arquivo no "Abrir com" | A lista `Textos` (ou `Markdowns`) em `instalador.iss` |
| Suportar outra codificação | `document.rs`: `Encoding`, sempre no fim de `ALL` (o banco guarda o índice) |

## Comandos

```
cargo test
cargo clippy --all-targets
cargo build --release
powershell -ExecutionPolicy Bypass -File instalar.ps1
```

O build fica em `target/release/better-notepad.exe`. O usuário usa a cópia instalada em `%LOCALAPPDATA%\Programs\BetterNotepad`, então **depois de cada push com mudanças no app, rode `instalar.ps1`**: ele compila em release, gera o instalador (`target/instalador/BetterNotepad-Setup.exe`) e o roda em modo silencioso, o que troca o `.exe` instalado mesmo com o app aberto. Com `-SoGerar` ele só gera o instalador (é esse arquivo que vai para outras pessoas). Com `-Teste` tudo vale para uma variante de teste, com outro nome, pasta e chaves de registro: use para testar o instalador sem tocar na instalação do usuário, e `-Teste -Desinstalar` para removê-la. Se o `cargo` não for encontrado, ele está em `%USERPROFILE%\.cargo\bin`; o Inno Setup, em `%LOCALAPPDATA%\Programs\Inno Setup 6` (`winget install JRSoftware.InnoSetup`).

A versão fica só no `Cargo.toml`: o `build.rs` a passa para o `.exe`, e o `instalar.ps1` para o instalador.

### Publicar uma versão

Só quando o usuário pedir. Mude `version` no `Cargo.toml`, rode `cargo build` (atualiza o `Cargo.lock`), faça o commit e envie a tag:

```
git tag vX.Y.Z
git push origin main vX.Y.Z
```

O `release.yml` confere se a tag bate com o `Cargo.toml`, roda os testes, compila, gera o instalador e cria a Release no GitHub com `BetterNotepad-Setup.exe` e `better-notepad.exe` (portátil), com as notas geradas a partir dos commits. A página (`site/`) baixa sempre da última Release, por links que não mudam (`releases/latest/download/...`), e mostra versão, data e tamanho lendo a API do GitHub. Mudanças em `site/` vão ao ar sozinhas pelo `pages.yml`.

Antes de abrir o app para testar, leia [Testar o app de verdade](notas.md#testar-o-app-de-verdade).

## Atualizar a documentação (obrigatório)

**Uma mudança no app só está concluída quando a documentação reflete o novo estado.** Isso vale para tudo que acrescente, altere, substitua ou remova algo no funcionamento, e deve ir no mesmo commit do código.

| Mudança | Atualize |
|---|---|
| Feature nova | `arquitetura.md`, se criar fluxo, módulo ou regra; "Onde mexer", se abrir um novo ponto de extensão; `backlog.md`, tirando o item e incluindo o que faltou testar ou ficou limitado |
| Mudança de funcionamento | Todo trecho que descreve o comportamento antigo |
| Substituição de biblioteca, abordagem ou componente | "O projeto", neste arquivo, e as decisões em `notas.md`, com o motivo da troca |
| Remoção | Apague as menções; não deixe descrito o que não existe mais |
| Correção de bug | `notas.md`, se revelou uma armadilha; `backlog.md`, se resolveu uma limitação |
| Arquivo criado, movido ou renomeado | Mapa do repositório |
| Banco, build, comandos ou forma de testar | `notas.md` e "Comandos" |
| Nova medição ou etapa concluída | Estado e metas, em "O projeto" |

Antes de concluir:

1. Procure em `docs/`, `README.md` e `CLAUDE.md` os nomes de funções, arquivos, atalhos e comportamentos que você mudou, e corrija cada menção.
2. Se a mudança trouxe algo que o próximo agente precisa saber e ainda não está documentado, acrescente.
3. Se nada precisou mudar (uma refatoração interna, por exemplo), diga isso ao usuário no resumo.

Como escrever: registre o que o código não conta (motivos, armadilhas, limitações e planos), sem copiar código nem citar números de linha. Item concluído sai do backlog; o histórico fica no git.
