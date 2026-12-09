# Notas: decisões e armadilhas

## Decisões

| Decisão | Motivo |
|---|---|
| Win32 nativo, e não egui ou Dear ImGui | Evita o custo de renderizar pela GPU e aproveita o editor de texto do Windows. O preço é uma interface por sistema. Não houve medição própria do egui |
| Rust, e não Go | Sem runtime nem coletor de lixo, e SQLite compilado junto |
| RichEdit, e não o controle EDIT | Desfazer em vários níveis e zoom, por cerca de 3 MB a mais de RAM |
| `windows-sys`, e não `windows` | Bindings crus, sem camada extra. Falta o RichEdit, daí `richedit.rs` |
| Barras de abas e de status desenhadas à mão | As do Windows não têm tema escuro |
| Diálogos padrão do Windows (comdlg32) para abrir, salvar, fonte e impressão | Pouco código e já traduzidos. Ficam claros no tema escuro |
| Barra de busca própria, no lugar do diálogo da comdlg32 | Pedido do usuário: fica dentro da janela, segue o tema e busca enquanto se digita. Usa controles nativos (botões owner-draw), para o teclado funcionar |
| Verificar o disco por timer, e não com notificações do sistema | Mais simples, e só consulta um arquivo por vez |
| Sem Copilot, Markdown ou tabelas | O alvo é o Bloco de Notas clássico, com abas e sessão |
| Gravar no próprio arquivo, sem arquivo temporário | Preserva permissões e links. O espaço é reservado antes, para disco cheio não destruir o conteúdo |

## RichEdit

- **Altera alguns caracteres:** U+2028 vira `\u{b}`, U+2029 vira quebra de linha e BEL vira espaço. Por isso `tabs::read` compara o texto depois de carregar.
- **Linhas visuais:** com quebra automática, `EM_EXLINEFROMCHAR` conta as linhas da tela. `caret_position` conta as do arquivo, lendo o texto até o cursor. É O(n), daí o timer de 30 ms da barra de status.
- **Junta toda a digitação contínua num só passo de desfazer,** mesmo com pausas. `EM_STOPGROUPTYPING` é o que separa.
- **Limite de desfazer custa memória:** são 16 bytes por passo, reservados na criação de cada editor. `i32::MAX` derruba o processo.
- **"Substituir tudo"** monta o trecho inteiro e o insere de uma vez, para um só Ctrl+Z desfazer.
- **Tabulação padrão** só muda pela interface COM `ITextDocument`, chamada pela vtable em `set_tab_stop`.
- **Estruturas `packed(4)`:** é o alinhamento de `richedit.h`. Ao declarar outra, inclua a verificação de tamanho no fim de `richedit.rs`.

## Win32

- **Menu e barra de rolagem escuros** usam mensagens (`WM_UAHDRAWMENU`) e funções da uxtheme (ordinais 133, 135 e 136) não documentadas. Uma atualização do Windows pode quebrá-las.
- **`WM_SIZE` chega antes de haver abas,** durante a abertura. O que roda em `layout` ou nesse tratamento precisa aceitar a lista vazia; um pânico ali fecha o app sem nenhuma mensagem.
- **Não use `i32::MAX` em `InvalidateRect`.** O retângulo estoura ao ser convertido para a tela, e nada é redesenhado.
- **Janela criada já na posição salva.** Movê-la depois para um monitor com outra escala dispararia `WM_DPICHANGED`, e ela cresceria a cada abertura.
- **Janela ocupada com um diálogo** recusa arquivos de outros processos (`session::receive`). Nesse caso o arquivo abre em outra janela.
- **Ordem no loop de mensagens:** `find::key` vem antes dos atalhos. Do contrário, Ctrl+A no campo de busca selecionaria o texto do editor, e F5 inseriria a data nele.
- **Arrastar arquivos:** o RichEdit registra um receptor OLE próprio. `drop.rs` o troca por um nosso, que trata arquivos e repassa o resto, para continuar sendo possível arrastar texto. O original vem da propriedade `OleDropTargetInterface`, que não é documentada; sem ela, só arquivos funcionam. Fora do editor vale o `WM_DROPFILES`.
- **Disco de rede:** consultar um caminho fora do ar congela a thread por segundos. Não faça isso em timer.
- **Impressão** usa um segundo RichEdit, invisível, para que zoom e cores do tema não cheguem ao papel.

## Banco

- Fica em `%LOCALAPPDATA%\BetterNotepad\data.db`, em modo WAL. Os rascunhos ficam sem criptografia.
- **Ainda não há migração de esquema.** As tabelas usam `CREATE TABLE IF NOT EXISTS`, que não altera as já existentes. A primeira mudança de coluna precisa criar o mecanismo (por exemplo, `PRAGMA user_version`) sem perder os rascunhos do usuário.
- `encoding`, `eol` e a configuração `theme` guardam o índice em `ALL`. Não reordene essas listas.

## Build

- A comdlg32 e a shell32 são carregadas sob demanda (`/DELAYLOAD`). O ganho na abertura não foi comprovado.
- `LoadImageW` recebe o número do ícone como ponteiro, com `without_provenance(1)`. Trocar por `ptr::dangling::<u16>()`, como o clippy sugere para `1 as *const u16`, daria 2 e quebraria o ícone.
- **"Acesso negado" ao compilar em release:** o usuário está com o app aberto. Não o feche: mova `target/release/better-notepad.exe` para outra pasta (o Windows permite mover um `.exe` em uso) e compile de novo.
- Compilar exige o Build Tools da Microsoft, com o componente de C++ e o SDK do Windows.

## Desempenho

Medido em dezembro de 2026, num i7-13620H com Windows 11:

- O tempo se divide entre iniciar o processo (24 a 86 ms antes do `main`), criar a janela e o editor (cerca de 20 a 80 ms) e o `ShowWindow` (30 a 95 ms).
- A variação entre execuções é grande. Só compare versões medindo as duas de forma intercalada.
- Um arquivo de 10 MB leva cerca de 1 s para abrir.
- Se for preciso abrir mais rápido, a ideia é manter um processo já carregado em segundo plano, ao custo de RAM permanente.

## Testar o app de verdade

- **Não encha a tela do usuário de janelas.** Ele já reclamou disso. Prefira testes sem janela; se precisar abrir o app, use poucas janelas e avise antes quantas serão.
- **Abra o app ao menos uma vez antes do commit.** Os testes automáticos não passam por `win::run`.
- **Isole o teste** com a variável `BETTER_NOTEPAD_DATA` apontando para uma pasta temporária. Ela muda o banco e o nome da classe da janela, então o teste não toca nas abas do usuário.
- **O usuário pode estar com o app aberto.** Encerre só os processos que você iniciou, nunca pelo nome.
- **Automação:** envie `WM_COMMAND` com o ID do comando. Use `PostMessage` quando ele abrir um diálogo, porque `SendMessage` ficaria preso. Para preencher campos de outro processo use `WM_SETTEXT`; `SetDlgItemText` não funciona. Capture a janela com `PrintWindow` e a opção 2. Ele **força o redesenho**, então não serve para verificar se a tela se atualiza sozinha: nesse caso, deixe a janela por cima e copie a tela (`CopyFromScreen`) só na área dela.
- **Editor em testes automáticos:** crie um RichEdit invisível com `editor::create(null_mut(), WS_POPUP)`, como em `editor.rs`.
- **Impressão:** com `PDF_TESTE` apontando para um arquivo de saída, `cargo test -- --ignored` gera um PDF real.
