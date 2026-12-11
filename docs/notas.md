# Notas: decisões e armadilhas

## Decisões

| Decisão | Motivo |
|---|---|
| Win32 nativo, e não egui ou Dear ImGui | Evita o custo de renderizar pela GPU e aproveita o editor de texto do Windows. O preço é uma interface por sistema. Não houve medição própria do egui |
| Rust, e não Go | Sem runtime nem coletor de lixo, e SQLite compilado junto |
| Scintilla, no lugar do RichEdit (usado até dezembro de 2026) | O usuário queria os atalhos do VS Code, e o RichEdit só aceita um cursor. Medido lado a lado, o Scintilla também abriu mais rápido (113 contra 138 ms), usou menos RAM (18,7 contra 20,6 MB) e abriu 10 MB em 0,2 s em vez de 1,4 s |
| Scintilla, e não Monaco (o editor do VS Code) | O Monaco exige um navegador embutido |
| Desenho por GDI, e não DirectWrite | É o padrão do Scintilla e o mais leve. Emojis ficam em preto e branco, como no RichEdit |
| `windows-sys`, e não `windows` | Bindings crus, sem camada extra. O Scintilla é falado por mensagens, declaradas em `scintilla.rs` |
| Barras de abas e de status desenhadas à mão | As do Windows não têm tema escuro |
| Grupos de abas mostrados na própria barra (contorno e pílula), sem atalhos de teclado | Pedido do usuário, com cores à moda do Chrome. A ordem dos grupos vem das abas, para não haver duas ordens para manter em acordo |
| Diálogos padrão do Windows (comdlg32) para abrir, salvar, fonte e impressão | Pouco código e já traduzidos. No tema escuro, os clássicos são escurecidos por nós (ver abaixo) |
| Diálogos escuros por um gancho WH_CBT só enquanto o diálogo está aberto (`theme::dark_dialogs`), e não diálogos próprios | Pedido do usuário. Funciona para as mensagens, fonte, configurar página e os diálogos de `prompt`, sem reescrevê-los. O gancho existe só durante a chamada, para não custar nada no resto do tempo. Abrir e salvar (IFileDialog) já saem escuros com o `SetPreferredAppMode` que o app chama |
| Barra de busca própria, no lugar do diálogo da comdlg32 | Pedido do usuário: fica dentro da janela, segue o tema e busca enquanto se digita. Usa controles nativos (botões owner-draw), para o teclado funcionar |
| Verificar o disco por timer, e não com notificações do sistema | Mais simples, e só consulta um arquivo por vez |
| Sem Copilot | O alvo é o Bloco de Notas clássico, com abas e sessão |
| Visão formatada do Markdown num RichEdit, e não num navegador embutido (WebView2) | O RichEdit já vem no Windows: +2,5 MB de RAM e abre na hora, contra 80 a 120 MB e meio segundo. O preço: imagens viram link e o layout é mais simples. Escolha do usuário |
| `pulldown-cmark` para ler o Markdown | Segue o CommonMark, sem dependências pesadas; acrescentou 0,25 MB ao `.exe` |
| Barra de formatação só funciona no Markdown; nos outros arquivos aparece desabilitada | Um `.txt` não guarda formatação: o negrito sumiria ao salvar. Decidido com o usuário; `.rtf` com texto rico de verdade ficou como ideia. Ela fica sempre à mostra, a pedido do usuário, para a janela não mudar de altura ao trocar de aba |
| Cores do Markdown feitas por nós, e não pelo Lexilla | O Lexilla traria todos os lexers do Scintilla por causa de um. O nosso é uma função testável em `markdown.rs` |
| Imagem no texto como selo (ícone e título), e não a imagem dentro da linha | O Scintilla só desenha texto, e não alteramos o código dele. O selo é o próprio `![título](caminho)` com partes invisíveis; a imagem aparece ao clicar (visualizador) ou ao parar o mouse (miniatura). Pedido do usuário |
| Imagens copiadas para a pasta `imagens`, ao lado do arquivo, com caminho relativo | Escolha do usuário: a pasta pode ser copiada inteira, e o Markdown abre igual no GitHub e no VS Code. Também nos `.txt`, onde outros programas mostram o texto da referência |
| GDI+ para ler e gravar imagens, e não o WIC | O GDI+ tem funções C comuns; o WIC exigiria declarar interfaces COM à mão. Vem no Windows e é carregado sob demanda. O preço: não lê WebP nem HEIC |
| Barra lateral desenhada à mão numa janela filha, e não uma lista do Windows (ListView, TreeView) | Segue o tema escuro e cabe no mesmo estilo das outras barras. Favoritos guardados como os recentes (uma configuração), sem tabela nova, porque são poucos caminhos. As pastas fixadas seguem a mesma ideia: desenhadas à mão, sem TreeView, e só as pastas abertas são lidas |
| Instalador Inno Setup, por usuário (`HKCU`), no lugar do script PowerShell que fazia tudo (até dezembro de 2026) | O app passou a ser distribuído para quem não compila. O Inno gera um `.exe` só, sem administrador, com desinstalador de verdade e em português; MSI (WiX) e MSIX dariam mais trabalho, e o MSIX exige assinatura. O `instalar.ps1` ficou para quem desenvolve e só chama o instalador, para o registro ser gravado num lugar só. Escolha do usuário |
| Sem assinatura digital, por enquanto | Assinar custa (certificado ou Azure Trusted Signing) ou exige aprovação (SignPath para código aberto). Sem ela, o Windows mostra "O Windows protegeu o computador" na primeira execução; o README explica como passar. A escolha mais simples, pedida pelo usuário |
| Distribuição por Releases do GitHub, geradas por Actions, e uma página estática no GitHub Pages (`site/`) | Igual ao yt-dlp-ui, outro projeto do usuário. Sem servidor nem custo, e o instalador baixado é sempre o compilado a partir do código público. A página fica fora de `docs/`, que é a documentação de desenvolvimento |
| Aviso de versão nova, e não atualização automática | Pedido do usuário: ligado por padrão, uma consulta por dia, discreto (um item no canto direito da barra de menus, sem mudar o layout). É o único acesso do app à internet, e só lê a versão publicada: não manda dados além do pedido em si (endereço IP e `User-Agent: BetterNotepad/versão`). Atualizar continua sendo rodar o instalador. A atualização automática ficou para depois |
| WinHTTP para a consulta, e não uma crate (`ureq`, `reqwest`) | Vem no Windows, cuida de proxy e certificados, e é carregado só na consulta (`/DELAYLOAD`). Uma crate traria TLS próprio e aumentaria o `.exe` |
| Gravar no próprio arquivo, sem arquivo temporário | Preserva permissões e links. O espaço é reservado antes, para disco cheio não destruir o conteúdo |

## Scintilla

- **Uma thread só.** Ele guarda estado global; os testes rodam um por vez por causa disso (`.cargo/config.toml`).
- **"\r\n" no texto interno** faz com que o que se copia funcione em qualquer programa. Com "\n", alguns colariam tudo numa linha.
- **Ctrl+letra sem função insere um caractere de controle.** `before_key` descarta esses `WM_CHAR`.
- **Junta a digitação contínua num só passo de desfazer.** Um par vazio de `SCI_BEGINUNDOACTION` e `SCI_ENDUNDOACTION` separa.
- **`SCI_GETMODIFY` diz se houve edição desde o ponto salvo, não se o texto mudou.** Escrever e apagar deixa o editor "modificado"; por isso `is_modified` compara com o resumo do texto salvo.
- **Não há mensagem para marcar o texto como alterado.** `force_modified` usa o `GWLP_USERDATA` da janela, que o Scintilla não usa.
- **Ctrl+D e "todas as ocorrências"** usam o alvo e as opções de busca globais do editor: defina os dois antes.
- **O estilo dos números de linha (`STYLE_LINENUMBER`) não recebe o fundo do padrão** com `SCI_STYLECLEARALL`: sem `SCI_STYLESETBACK` próprio, a margem fica cinza clara no tema escuro. A largura da margem é recalculada pelos dígitos da última linha (`editor::set_line_numbers`) ao mudar o texto, a aba, a fonte ou o zoom.
- **Linhas enormes são lentas:** cerca de 2 ms por tecla numa linha de 40 mil caracteres.
- **Atualizar a versão:** troque `src`, `include` e `win32` (sem `ScintillaDLL.cxx`) pelos do pacote oficial. A licença precisa continuar junto.
- **`SCN_STYLENEEDED` chega de todos os editores,** não só dos de Markdown, porque nenhum tem lexer. Os outros recebem estilo 0, o que também faz o Scintilla parar de pedir.
- **Todas as linhas têm a mesma altura,** a do maior estilo. Por isso os títulos do Markdown são só negrito e cor no editor, sem letra maior.
- **Estilo invisível é protegido.** Com `SCI_STYLESETVISIBLE` desligado, o cursor pula o trecho, e Backspace, Delete, recortar, colar e digitar sobre uma seleção que o contenha não fazem nada, sem aviso (`Editor::RangeContainsProtected`). As trocas pelo alvo, `SCI_DELETERANGE` e o desfazer não são bloqueados. Os selos de imagem dependem disso; ver `editor::badge_key`.
- **`SCI_STYLESETINVISIBLEREPRESENTATION` mostra um só caractere** no lugar de cada trecho invisível. Um trecho longo (mais de uns 100 bytes) ou partido pela seleção pode mostrar o caractere mais de uma vez.
- **O texto que volta com o desfazer chega sem estilo**, até o próximo desenho. Em testes, chame `highlight::style_needed` antes de consultar estilos.
- **Fonte diferente num estilo muda a altura de todas as linhas.** O ícone do selo usa a Segoe MDL2 Assets a 85% do tamanho para não aumentá-la.
- **"\r" sozinho também é quebra de linha** para o Scintilla (arquivos antigos de Mac, ou um `WM_CHAR` 13 enviado por script). Quem conta linhas no texto interno, como o sumário, precisa contar igual, senão os números se desalinham.
- **`SCI_GETCHARACTERPOINTER` dá o texto inteiro sem copiar** (`editor::with_bytes`), mas junta o texto num bloco só e o ponteiro vale só até a próxima mudança: não mexa no editor dentro do `with_bytes`.
- **`SCI_SETIDENTIFIER` não serve de marcador:** é o ID da janela, e numa janela sem pai (como nos testes) ele não fica gravado. Use propriedade da janela.

## RichEdit (visão formatada)

- **O RTF vai só em ASCII:** o resto como `\uN?`. Assim `EM_SETTEXTEX` aceita o texto como bytes, sem se preocupar com página de código.
- **As estruturas de `richedit.h` são empacotadas em 4 bytes,** também em 64 bits. `ENLINK` com o layout normal lê o intervalo errado.
- **O endereço de um link com nome** é texto oculto (`HYPERLINK "endereço"`) dentro do intervalo que o `EN_LINK` informa. Endereços soltos no texto são achados pelo próprio RichEdit e chegam sem esse trecho.
- **Borda de parágrafo não aparece.** A barra das citações, a linha horizontal e o fundo dos blocos de código são células de tabela. Célula sem borda definida ganha uma grade clara: `cell_borders` pinta da cor do fundo os lados que não devem aparecer.
- **Rolagem só é avisada com `ENM_SCROLL`** na máscara de eventos, como `EN_VSCROLL` num `WM_COMMAND` (com o handle no `lParam`), e só pela barra de rolagem e pela roda. O sumário também olha as teclas e a roda no loop de mensagens e espera a rolagem parar.
- **Posições de caractere contam cada fim de parágrafo como um caractere** ("\r"), e `EM_GETTEXTRANGE` devolve o texto assim. É por ele que o sumário acha os títulos (`preview::paragraphs`).
- **Arquivos grandes demoram:** 1 MB de Markdown cheio de tabelas e código leva uns 3 s no RichEdit (a conversão é 50 ms). Um README comum leva cerca de 0,1 s.

## Win32

- **Diálogos escuros** (`theme::dark_dialogs`): toda chamada que abre um diálogo modal passa por ela (`message`, `goto`, `prompt`, fonte, configurar página, imprimir). Diálogo novo que não passar fica claro no tema escuro. Armadilhas descobertas: caixas de seleção, opções e molduras com o tema `DarkMode_Explorer` escrevem o texto escuro, ilegível; por isso ficam sem tema (`SetWindowTheme` com textos vazios) e usam a cor de `WM_CTLCOLORSTATIC`, e as molduras são redesenhadas (`group_box_proc`), porque sem tema têm uma borda branca em relevo. A moldura não pode pintar o próprio interior: os controles de dentro são irmãos dela e seriam apagados. A MessageBox pinta a faixa dos botões no próprio `WM_PAINT`, que trocamos inteiro. As listas do diálogo de fonte são desenhadas pelo diálogo com as cores claras do sistema; `draw_list_item` as redesenha, e uma fonte sem as letras do próprio nome (de símbolos) é escrita na fonte normal.

- **Prévia no diálogo de fonte** (`font_preview`): em `CBN_SELCHANGE` a caixa ainda mostra o texto antigo, então o gancho posta `WM_APP + 1` para si e lê o diálogo (`WM_CHOOSEFONT_GETLOGFONT` e o texto da caixa de tamanho, `0x472`) quando a troca já aconteceu. O gancho devolve 0 em tudo, para o diálogo seguir com o tratamento normal; o escurecimento de `dark_dialogs` continua valendo.

- **Menu e barra de rolagem escuros** usam mensagens (`WM_UAHDRAWMENU`) e funções da uxtheme (ordinais 133, 135 e 136) não documentadas. Uma atualização do Windows pode quebrá-las.
- **`WM_SIZE` chega antes de haver abas,** durante a abertura. O que roda em `layout` ou nesse tratamento precisa aceitar a lista vazia; um pânico ali fecha o app sem nenhuma mensagem.
- **Não use `i32::MAX` em `InvalidateRect`.** O retângulo estoura ao ser convertido para a tela, e nada é redesenhado.
- **Janela criada já na posição salva.** Movê-la depois para um monitor com outra escala dispararia `WM_DPICHANGED`, e ela cresceria a cada abertura.
- **Janela ocupada com um diálogo** guarda os arquivos de outros processos e só os abre quando o diálogo fecha (`WM_ENABLE`). Antes ela os recusava, e cada arquivo abria uma janela nova: foi assim que o usuário acabou com duas janelas, ao colar o caminho de um `.pem` na barra de endereço do diálogo de selecionar pasta. A barra de endereço não abre o arquivo no diálogo: ela o manda ao programa padrão do Windows, que era o próprio app. Abas mandadas por outra janela continuam recusadas nesse caso (ver [arquitetura.md](arquitetura.md#sessão-e-várias-janelas)).
- **`GetMessageW` pode devolver -1 sem motivo nosso.** Com o navegador compartilhando a tela inteira, ele veio com o erro 1400 (handle de janela inválido) ao passar o mouse sobre o app. O loop `while GetMessageW(..) > 0` tratava isso como fim, e o app sumia com código de saída 0, sem registro de falha no Windows. Só o 0 (`WM_QUIT`) encerra o loop; o -1 é ignorado. Uma saída com código 0 que ninguém pediu aponta para cá.
- **Pânico fecha o app na hora** (`panic = "abort"`). O gancho de `report_panics`, em `win.rs`, grava o erro em `erro.log` na pasta dos dados e mostra uma mensagem antes de fechar. Sem símbolos no `.exe` (`strip`), não há rastro da pilha: o log traz a mensagem e o arquivo e a linha do pânico.
- **Item sem submenu na barra de menus** (o aviso de versão nova) manda `WM_COMMAND` direto ao ser clicado. `MF_RIGHTJUSTIFY` o leva para a direita, e o desenho escuro (`theme::draw_menu`) o pinta como os outros, no retângulo que o Windows dá.
- **API do GitHub sem token:** 60 consultas por hora por endereço IP. A consulta diária fica longe disso; a página do app usa a mesma API.
- **Ordem no loop de mensagens:** `find::key` vem antes dos atalhos. Do contrário, Ctrl+A no campo de busca selecionaria o texto do editor, e F5 inseriria a data nele.
- **Arrastar arquivos:** o Scintilla registra um receptor OLE próprio. `drop.rs` o troca por um nosso, que trata arquivos e repassa o resto, para continuar sendo possível arrastar texto. O original vem da propriedade `OleDropTargetInterface`, que não é documentada; sem ela, só arquivos funcionam. Fora do editor vale o `WM_DROPFILES`.
- **Disco de rede:** consultar um caminho fora do ar congela a thread por segundos. Não faça isso em timer.
- **Menus de botão direito com IDs próprios** (`TrackPopupMenu` com `TPM_RETURNCMD`) precisam de números fora da faixa dos comandos de `win.rs`. Ao abrir qualquer menu, `WM_INITMENUPOPUP` chama `update_menu`, que desabilita ou marca os itens pelo ID; foi assim que cores do grupo apareceram desabilitadas, por coincidirem com Desfazer, Refazer, Colar e Excluir. Os menus das abas usam de 1000 em diante.
- **Impressão** usa um segundo editor, invisível, para que zoom e cores do tema não cheguem ao papel.

## Banco

- Fica em `%LOCALAPPDATA%\BetterNotepad\data.db`, em modo WAL. Os rascunhos ficam sem criptografia.
- **Colunas novas:** as tabelas usam `CREATE TABLE IF NOT EXISTS`, que não altera as já existentes. `Store::prepare` consulta `pragma_table_info` e acrescenta as que faltam com `ALTER TABLE` (foi assim com `tabs.preview` e `tabs.markdown`). Coluna nova precisa de valor padrão (ou aceitar `NULL`, como `tabs.group_id`), e há um teste com um banco no formato antigo.
- `encoding`, `eol` e a configuração `theme` guardam o índice em `ALL`, e `groups.color` o índice em `theme::GROUP_COLORS`. Não reordene essas listas.

## Build

- A comdlg32, a shell32, a comctl32 e a gdiplus são carregadas sob demanda (`/DELAYLOAD`). Ao abrir, a gdiplus não aparece entre os módulos do processo. O ganho na abertura não foi comprovado. A comctl32 só é usada pelas dicas flutuantes (barra do Markdown, abas e barra lateral), carregada na primeira que aparece.
- `LoadImageW` recebe o número do ícone como ponteiro, com `without_provenance(1)`. Trocar por `ptr::dangling::<u16>()`, como o clippy sugere para `1 as *const u16`, daria 2 e quebraria o ícone.
- **"Acesso negado" ao compilar em release:** o usuário está com o app aberto. Não o feche: mova `target/release/better-notepad.exe` para outra pasta (o Windows permite mover um `.exe` em uso) e compile de novo.
- Compilar exige o Build Tools da Microsoft, com o componente de C++ e o SDK do Windows.

- **`WM_MOUSELEAVE` está em `Win32::UI::Controls`,** não em `WindowsAndMessaging`. Sem o `use`, o nome num `match` vira uma variável que captura tudo, e os braços seguintes nunca rodam (o compilador só avisa com "unreachable pattern").
- **Janela filha com desenho próprio precisa tratar `WM_PRINTCLIENT`,** senão sai em branco em capturas com `PrintWindow`. A barra lateral trata.

## Instalação

- **O app não pode se tornar o padrão sozinho.** Desde o Windows 8, a escolha fica guardada com um hash que só o próprio Windows gera (`UserChoice`). O instalador só registra o app (ProgIDs `BetterNotepad.Texto` e `BetterNotepad.Markdown`, `OpenWithProgids`, `Applications\better-notepad.exe` e `RegisteredApplications`); o usuário escolhe pelo "Abrir com" ou por Aplicativos padrão.
- **Atualizar com o app aberto:** o `.exe` em uso não pode ser sobrescrito, mas pode ser renomeado (`better-notepad.antigo-*.exe`). O `[Code]` do `instalador.iss` faz isso antes de copiar, e apaga essas cópias na instalação seguinte, quando já não estão em uso. Por isso `CloseApplications=no`: o instalador não pede para fechar o app. O caminho do `.exe` nunca muda, para a associação continuar valendo.
- **Não mude `AppId`, pasta, nome do `.exe` nem os ProgIDs** em `instalador.iss`: a associação escolhida pelo usuário e a entrada em Aplicativos instalados (`BetterNotepad_is1`) dependem deles.
- **Desinstalar com o app aberto é recusado** (`InitializeUninstall` procura a janela pela classe `BetterNotepad`), porque o `.exe` em uso não sairia da pasta. Em modo silencioso a recusa vira código de saída diferente de 0.
- **Instalação antiga:** até dezembro de 2026 o `instalar.ps1` gravava tudo sozinho, com a entrada `Uninstall\BetterNotepad` e uma cópia de si mesmo na pasta. O instalador apaga as duas; o resto do registro é o mesmo e é regravado.
- **Variante de teste** (`/DTeste` no ISCC, `-Teste` no `instalar.ps1`): troca nome, pasta, `.exe` (`better-notepad-teste.exe`) e todas as chaves (`BetterNotepadTeste`), para testar instalar, atualizar e desinstalar sem tocar na instalação do usuário. Ela não recusa desinstalar com o app aberto, porque a classe da janela é a mesma da instalação real. Abra o `.exe` de teste com `BETTER_NOTEPAD_DATA` definido, senão ele entra na sessão do usuário.
- **`instalar.ps1` precisa de BOM UTF-8.** O PowerShell 5.1 lê um script sem BOM como ANSI e estraga os acentos.
- **`app.rc` não pode ter acentos:** o `rc.exe` o lê como ANSI. A versão do `.exe` chega nele como macros (`VERSAO_MAIOR`...) passadas pelo `build.rs`.
- Abrir vários arquivos pelo Explorer inicia um processo por arquivo; cada um entrega o caminho à janela já aberta (`session::forward`).

## Desempenho

Medido em dezembro de 2026, num i7-13620H com Windows 11:

- O tempo se divide entre iniciar o processo (24 a 86 ms antes do `main`), criar a janela e o editor (cerca de 20 a 80 ms) e o `ShowWindow` (30 a 95 ms).
- A variação entre execuções é grande. Só compare versões medindo as duas de forma intercalada.
- Um arquivo de 10 MB leva cerca de 0,2 s para abrir.
- Se for preciso abrir mais rápido, a ideia é manter um processo já carregado em segundo plano, ao custo de RAM permanente.

## Testar o app de verdade

- **Não encha a tela do usuário de janelas.** Ele já reclamou disso. Prefira testes sem janela; se precisar abrir o app, use poucas janelas e avise antes quantas serão.
- **Abra o app ao menos uma vez antes do commit.** Os testes automáticos não passam por `win::run`.
- **`cargo test` e `cargo clippy` não refazem `target/debug/better-notepad.exe`.** Rode `cargo build` antes de abrir o app para testar.
- **A janela de teste toma o foco,** mesmo aberta com `SW_SHOWNOACTIVATE`. Se o usuário estiver digitando em outro programa, as letras vão parar nela. Avise antes de abrir.
- **Menus de botão direito** (`TrackPopupMenu`) podem ser testados por teclado: poste `WM_RBUTTONUP` na janela, ache o menu pela classe `#32768` e poste `WM_KEYDOWN` com setas e Enter, com uma pausa entre as teclas. Um submenu abre com Enter ou seta para a direita e já vem com o primeiro item destacado.
- **Isole o teste** com a variável `BETTER_NOTEPAD_DATA` apontando para uma pasta temporária. Ela muda o banco e o nome da classe da janela, então o teste não toca nas abas do usuário.
- **O usuário pode estar com o app aberto.** Encerre só os processos que você iniciou, nunca pelo nome.
- **Automação:** envie `WM_COMMAND` com o ID do comando. Use `PostMessage` quando ele abrir um diálogo, porque `SendMessage` ficaria preso. Para preencher campos de outro processo use `WM_SETTEXT`; `SetDlgItemText` não funciona. Capture a janela com `PrintWindow` e a opção 2. Ele **força o redesenho**, então não serve para verificar se a tela se atualiza sozinha: nesse caso, deixe a janela por cima e copie a tela (`CopyFromScreen`) só na área dela.
- **Testes no GitHub Actions** (`ci.yml`) rodam, inclusive os que criam janelas e soltam arquivos. Mas lá a pasta temporária vem no formato curto (`C:\Users\RUNNER~1\...`), e o Windows devolve caminhos longos: um teste que compare caminhos não deve criar arquivos em `temp_dir()`. Use a pasta do `.exe` de teste, como em `drop.rs`.
- **Editor em testes automáticos:** crie um editor invisível com `editor::create(null_mut(), WS_POPUP)`, como em `editor.rs`.
- **Teclas simuladas leem o teclado de verdade.** `badge_key` e o próprio Scintilla consultam Ctrl, Shift e Alt com `GetKeyState`. Um Ctrl preso no Windows fez Delete virar Ctrl+Delete e o teste dos selos falhar várias vezes seguidas. O `editor()` dos testes solta essas teclas no estado da thread (`SetKeyboardState`), sem mexer no teclado do usuário. Teste novo que simule teclas sem passar por ele deve fazer o mesmo.
- **Hover em testes:** `TrackMouseEvent` avisa na hora que o mouse saiu, porque o cursor de verdade não está na janela. O destaque dos botões ao passar o mouse não aparece em capturas feitas por script.
- **Capturas da página:** `ferramentas/capturas/capturar.ps1` monta cada cena direto no banco de teste (abas, grupos, favoritos, pastas fixadas, tema) com `cena.py`, e usa só mensagens sem ponteiros: `SCI_SETSELECTION` e `SCI_ADDSELECTION` para os vários cursores e `WM_SHOW_IMAGE` (editor e posição do selo) para o visualizador. Os arquivos ficam em `C:\Users\Public\Documents\Notas`, para o nome do usuário não aparecer na barra do caminho.
- **Não mande ponteiros para outro processo.** Mensagens como `EM_FINDTEXTW` e `EM_POSFROMCHAR` enviadas de um script levam um endereço que só existe no script: o app lê memória inválida e fecha (código 0xC000041D). Para clicar num link da visão formatada, use coordenadas da tela, ou teste dentro do processo, como em `preview.rs`.
- **Miniatura das imagens:** não dá para ver com mensagens enviadas ao app. A miniatura é criada, mas o mouse de verdade não está lá e o Scintilla encerra a pausa na hora (como no hover), escondendo-a.
- **Diálogo de salvar:** preencher o nome por script não funcionou nas tentativas (o campo não foi achado pela classe nem pelo ID 0x47C). A lógica de levar as imagens ao salvar é testada sem janela (`image::relocate`).
- **Diálogo de selecionar pasta ou arquivo** (`IFileOpenDialog`): ache-o entre as janelas `#32770` visíveis do processo de teste. O campo do nome é o `Edit` cujo pai é um `ComboBox` (há outro `Edit`, o da barra de endereço, dentro de `ComboBoxEx32`), e os botões são `Button` com o texto `&Abrir` e `Selecionar pasta`. Preencher com `WM_SETTEXT` e postar `BM_CLICK` funcionou; uma pasta no nome mais Abrir entra nela.
- **Área de transferência:** testar colar exige trocar o que o usuário copiou. Não faça sem perguntar.
- **Impressão:** com `PDF_TESTE` apontando para um arquivo de saída, `cargo test -- --ignored` gera um PDF real.
