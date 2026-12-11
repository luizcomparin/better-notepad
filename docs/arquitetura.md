# Arquitetura

## Visão geral

Cada janela é um processo, com uma única thread. Várias janelas compartilham o mesmo banco SQLite.

```
main.rs → win::run
            ├─ session ── store (SQLite)
            ├─ tabs ───── editor (um Scintilla por aba) ── scintilla
            │    ├─────── highlight (cores do Markdown) ── markdown
            │    ├─────── preview (um RichEdit por janela) ── markdown
            │    └─────── document (arquivos)
            ├─ image (imagens no texto) ── images, picture (GDI+), viewer (visualizador e miniatura)
            ├─ sidebar (barra lateral, favoritos) ── explorer (pastas fixadas)
            ├─ outline (sumário, à direita) ── outline (títulos), preview
            └─ pathbar (caminho), toolbar (barra do Markdown) ── markup, find, goto, prompt, drop, print, theme
```

`document`, `store`, `markdown`, `markup`, `images` e `outline` (o da raiz) não dependem do Windows, para servirem a outras plataformas. Mantenha assim.

O estado da interface fica em `thread_local!`, perto de quem o usa. `Ui` é uma cópia barata dos handles da janela, e `ui.edit()` devolve sempre o editor da aba ativa **naquele momento**, mesmo quando ele está escondido atrás da visão formatada. `ui.view()` devolve o que está à mostra: é o que recebe o foco.

## Fluxos

**Abertura** (`win::run`)
1. Com um arquivo na linha de comando, `session::forward` tenta entregá-lo a uma janela existente (`WM_COPYDATA`). Se ela aceitar, o processo termina. Uma janela com diálogo aberto também aceita: o arquivo espera o diálogo fechar (ver "Mandar abas para outra janela").
2. `session::start` abre o banco, registra a janela e herda as abas de janelas mortas.
3. A janela é criada na posição salva. Se já houver outra aberta, vai para a posição padrão.
4. As abas salvas entram na lista sem editor. Só a ativa é carregada; as demais, quando forem abertas (`Tab::pending`).

**Edição**
1. `SCN_MODIFIED` marca a aba como `dirty` e posta um único `WM_TEXT_CHANGED`, mesmo que a operação mude o texto milhares de vezes. Ele chama `tabs::touch`, que agenda a gravação.
2. Em 2 s (15 s em textos acima de 2 milhões de caracteres), `session::persist` grava as abas alteradas. O prazo conta da primeira mudança, então digitar sem parar não adia a gravação.

**Desfazer**
- O histórico é o do próprio Scintilla, sem limite de passos, e vale enquanto a aba estiver aberta (pedido do usuário). Salvar, recarregar do disco, mudar fonte ou tema não podem apagá-lo.
- **Alterado** quer dizer texto diferente do salvo, e não "houve edição": escrever e apagar tudo, ou desfazer até o salvamento, tira o "*" e não pergunta nada ao fechar. `editor::is_modified` só compara (tamanho e hash, guardados por `set_saved`) quando o Scintilla diz que houve edição. Alterações que não são de texto (codificação, rascunho restaurado, arquivo excluído) usam `editor::force_modified`.
- `editor::before_key`, chamado no loop de mensagens, separa a digitação em palavras e pausas de 1 s.
- Única exceção: quando as recargas do disco passam de 64 MB de histórico, ele é esvaziado.

**Arquivo alterado por outro programa** (`tabs::check_disk`)
- Só a aba ativa é verificada: a cada 2 s, ao voltar para o app e ao trocar de aba. Caminhos de rede ficam de fora.
- **Sem alterações locais:** recarrega sozinho, até 2 MB. A recarga entra no histórico de desfazer, como uma edição.
- **Com alterações locais, ou arquivo maior:** só avisa na barra de status. O usuário decide, em Arquivo > Recarregar do disco ou ao salvar.
- **Arquivo excluído:** depois de duas verificações, a aba é marcada como modificada e vira rascunho no banco, porque passa a ser a única cópia.

**Fechar e reabrir aba** (`tabs::close`, `tabs::reopen_closed`)
- As 10 últimas abas fechadas ficam na memória do processo, inclusive o texto que o usuário escolheu não salvar. Somem ao fechar a janela.

**Barras no topo**, de cima para baixo: a do caminho (`pathbar`), a de abas, a de formatação do Markdown e a de busca. `layout` soma as alturas; `tabs::bottom` diz onde termina a de abas. Dentro de `tabs`, as coordenadas verticais contam a partir do começo da barra de abas (`strip_top`).

**Barra do caminho** (`pathbar`)
- O botão da ponta esquerda (ícone de menu) mostra ou esconde a barra lateral.
- Mostra o caminho do arquivo da aba ativa, encurtado no meio quando não cabe. Aba sem arquivo mostra "Arquivo ainda não salvo", sem botão. Fica sempre à mostra, para a janela não pular ao trocar de aba.
- O botão "Abrir pasta", e também Arquivo > Abrir pasta do arquivo, abre o Explorer com o arquivo selecionado. Se o arquivo ainda não existe (caminho novo ou excluído), abre só a pasta; sem a pasta, avisa.
- Ela é redesenhada junto com o título (`update_title`), que já é chamado ao trocar de aba, abrir e salvar.

**Barra lateral e favoritos** (`sidebar`)
- Fica à esquerda, abaixo das barras do topo e acima da de status; a barra de busca e o editor começam depois dela. `sidebar::place` devolve a largura ocupada (0 se escondida), e `layout` desloca o resto. É uma janela filha, com desenho próprio, criada na primeira vez que aparece.
- Mostra ou esconde: o botão na barra do caminho, Exibir > Barra lateral e Ctrl+Shift+B. A largura muda arrastando a borda direita, entre 140 e 600 px (a 96 dpi), e nunca passa de metade da janela. Visível, largura e seção recolhida ficam nas configurações (`sidebar`, `sidebar_width`, `favorites_collapsed`).
- **Favoritos** são caminhos de arquivo, na ordem em que foram marcados, guardados como a lista de recentes: uma configuração (`favorites`) com um caminho por linha, comum a todas as janelas. Só abas com arquivo podem ser favoritas; um rascunho não tem caminho para voltar.
- Marcar ou desmarcar: botão direito na aba, Arquivo > Favorito (marcado quando é) ou botão direito no item da barra ("Remover dos favoritos"). A aba de um favorito mostra uma estrela antes do nome.
- **Na barra:** o título da seção (clique recolhe ou expande), e cada favorito com estrela, nome e, apagada, a pasta, para distinguir arquivos de mesmo nome. A aba ativa aparece destacada. Clique abre o arquivo numa aba, ou vai para a que já o mostra. Botão direito: abrir, abrir pasta do arquivo e remover.
- **Grupos favoritos:** botão direito no nome ou na pílula do grupo > Adicionar aos favoritos. Ao contrário dos arquivos, é uma marca no próprio grupo (`Group::favorite`, coluna `groups.favorite`), porque o grupo só existe na sua janela. O grupo ganha uma estrela antes do nome, no contorno e na pílula (`STAR_WIDTH` entra na largura da pílula).
- Na barra lateral, os grupos (abertos e fechados, misturados) vêm antes dos arquivos, ordenados pela posição que o usuário escolheu (`rank`: `Group::rank`, coluna `groups.sidebar_rank`; nos fechados, guardada junto em `closed_groups`). Um grupo que entra nos favoritos vai para o fim; o fechado guarda a posição e a devolve ao reabrir. Cada um abre e fecha com um clique (`Group::listed`, coluna `groups.listed`, independente de recolher o grupo na barra de abas) e, aberto, lista as abas que estão nele naquele momento, com um traço da cor do grupo e, como nos arquivos, o nome da pasta. As abas do grupo não viram favoritas: só mostram a estrela as que também são arquivos favoritos; uma aba favorita que está no grupo aparece duas vezes, e as duas linhas ficam destacadas quando ela é a ativa. Clicar numa aba do grupo vai para ela (`tabs::go_to`), abrindo o grupo na barra de abas se estiver recolhido. Botão direito no grupo: Remover dos favoritos.
- **Grupo favorito fechado:** ao fechar o grupo (Fechar o grupo) ou a última aba dele, `remember_group` guarda nome, cor e os caminhos das abas que tinham arquivo numa configuração comum a todas as janelas (`closed_groups`, um grupo por linha, campos separados por tabulação). Pelo menu, entram todas as abas do grupo; fechando uma a uma, só a última, porque as outras o usuário fechou por escolha. Grupo só de rascunhos não é guardado. Desfazer o grupo ou tirar as abas dele não conta como fechar.
- Na barra lateral, os fechados vêm depois dos abertos, com o ícone de histórico e "fechado · N arquivos". Clique (ou Reabrir o grupo, no botão direito) chama `tabs::reopen_group`: abre os arquivos que ainda existem, traz para o grupo os que já estavam abertos, recria o grupo como favorito e o tira da lista de fechados. Os que sumiram são listados num aviso; se nenhum existir, oferece remover dos favoritos.
- **Arrastar na barra lateral** (`sidebar::slots`, `drop_row`): cada linha arrastada tem uma lista de lugares possíveis, e vale o mais perto do mouse. Uma linha mostra onde o item cai (recuada dentro de um grupo; um contorno no grupo fechado na lista, que recebe a aba no fim). Andar menos de 4 px é clique.
  - **Grupos** trocam de lugar só com grupos, levando as abas junto; as posições de todos são regravadas (0, 1, 2...).
  - **Abas e arquivos** vão para qualquer grupo aberto ou para a lista de arquivos. Dentro do mesmo bloco, só mudam de lugar: os arquivos mudam a ordem de `favorites`, e as abas, a ordem do grupo na barra lateral (`Group::order`, coluna `groups.sidebar_order`, ids separados por vírgula), sem mexer na barra de abas. Aba que entra no grupo por outro caminho vai para o fim (`sidebar_order`).
  - **Entre blocos, o item muda de lugar:** a aba levada a outro grupo entra nele (`tabs::move_to_group`); levada aos arquivos, vira favorita na posição solta e sai do grupo; o arquivo levado a um grupo abre numa aba dentro dele e continua favorito (pedido do usuário), aparecendo nos dois lugares. Com Ctrl, a aba levada aos arquivos fica também no grupo. Aba sem arquivo não vai para os arquivos.
- As linhas da seção são montadas a cada desenho e clique (`sidebar::rows`), a partir dos favoritos e de `tabs::favorite_groups`. Por isso a barra só precisa ser redesenhada: `layout`, `update_title` e o arrasto de abas fazem isso.
- **Dica ao passar o mouse** (`sidebar::tip_at`), em todas as linhas, porque o texto pode não caber: no arquivo favorito, na aba de grupo e nos itens das pastas fixadas, o caminho completo (aba sem arquivo: o nome); no grupo, nome e quantidade de abas; nos botões, "Selecionar pasta".
- **Dicas flutuantes de texto variável** (`win::hover_tip`, usada pela barra lateral e pela de abas): um tooltip do Windows com uma só ferramenta, apagada e recriada com o retângulo e o texto do que está sob o mouse. Só chame quando o item sob o mouse muda: recriar esconde a dica.
- `sidebar` guarda uma cópia da lista (`reload`), usada também pelas abas para a estrela. Ela é relida ao abrir, ao mudar um favorito e ao voltar para a janela (`WM_ACTIVATEAPP`), porque outra janela pode ter mudado a lista. O arquivo que não existe mais aparece apagado; clicar nele oferece removê-lo. Caminhos de rede não são consultados.

**Pastas fixadas** (`explorer`, desenhado por `sidebar`)
- Seção "Pastas fixadas", abaixo dos favoritos, como o Explorer do VS Code com várias pastas: cada pasta fixada é uma raiz da árvore, na ordem em que foi fixada, com o nome e, apagado, o caminho da pasta de cima. Dentro delas, pastas primeiro e ordem alfabética sem diferenciar maiúsculas; ficam de fora itens ocultos ou do sistema e a pasta `.git`.
- **Selecionar pasta:** o botão no título da seção e o de cada pasta fixada (os dois com a dica "Selecionar pasta"), o aviso "Nenhuma pasta fixada", o botão direito e Arquivo > Selecionar pasta ou arquivo. O diálogo começa na pasta do botão; o do título e o do menu começam na pasta do arquivo da aba ativa. A pasta escolhida vira mais uma fixada (ou só abre, se já era) e mostra a barra, se escondida; o arquivo escolhido abre numa aba.
- **O diálogo** é o de abrir arquivo do Windows (`IFileOpenDialog`) com um botão a mais, "Selecionar pasta", ao lado de Abrir, porque o diálogo do Windows escolhe arquivos ou pastas, nunca os dois. O botão fecha o diálogo com a pasta selecionada na lista ou, sem uma, com a pasta em que ele está. Para saber do clique, o app entrega ao diálogo um objeto COM (`Sink`) com as tabelas de métodos montadas à mão, porque o `windows-sys` não traz interfaces COM. Os tipos de arquivo são os do Abrir do app.
- Clique numa pasta abre ou fecha; num arquivo, abre numa aba (ou vai para a que já o mostra), e a linha da aba ativa fica destacada. Clique no título recolhe a seção. Botão direito: no título, selecionar pasta e atualizar; numa pasta fixada, selecionar pasta, abrir no Explorador, atualizar e desafixar; numa subpasta, fixar ou abrir no Explorador; num arquivo, abrir, abrir a pasta dele e adicionar ou remover dos favoritos.
- **Aberta ou fechada:** as pastas fixadas começam abertas e guardam quais foram fechadas (`SHUT`); as subpastas guardam quais foram abertas (`OPEN`). São listas separadas porque uma pasta pode estar fixada e também dentro de outra fixada, e abrir uma não deve abrir a outra.
- **Leitura sob demanda:** só as pastas abertas são lidas, na primeira vez que aparecem, e o resultado fica guardado (`explorer::lines` monta a árvore a cada desenho a partir dessa cópia). A cópia é esquecida ao voltar para a janela (`WM_ACTIVATEAPP`), ao abrir uma pasta e em Atualizar. As pastas de rede não são relidas ao voltar para a janela, para não congelar.
- Pastas fixadas, seção recolhida, subpastas abertas e fixadas fechadas ficam nas configurações (`folders`, `folder_collapsed`, `folder_open`, `folders_shut`, uma pasta por linha), comuns a todas as janelas. A lista das fixadas (`folders`) é gravada assim que muda e relida quando a janela é ativada, como os favoritos: cada janela é um processo, e gravada ao fechar, a última janela a fechar apagaria as fixadas nas outras. As demais são gravadas ao fechar, como as outras da barra lateral. `folder`, da primeira versão (uma pasta só), é lida quando `folders` ainda não existe.
- As duas seções rolam juntas. **Arrastar um arquivo da árvore** para os favoritos usa os mesmos lugares de um arquivo favorito (`slots` com `None`): solto entre os arquivos, vira favorito naquela posição (ou muda de lugar, se já era); solto num grupo, abre numa aba dentro dele, sem virar favorito. Pastas não se arrastam. Soltar sobre a seção das pastas fixadas cancela qualquer arrasto.

**Sumário** (`outline` na raiz e em `win`)
- Fica à direita do editor, abaixo das barras do topo e acima da de status, como a barra lateral do outro lado: `outline::place` devolve a largura ocupada (0 se escondido), e `layout` encolhe a barra de busca, o editor e a visão formatada. Janela filha com desenho próprio, criada na primeira vez que aparece. A largura muda arrastando a borda esquerda (140 a 600 px a 96 dpi, nunca mais que metade do que sobra à direita da barra lateral).
- Mostra ou esconde: o botão da ponta direita da barra de formatação (ao lado do "Visualizar", marcado enquanto o sumário aparece), Exibir > Sumário e Ctrl+Shift+O. Começa escondido; visível e largura ficam nas configurações (`outline`, `outline_width`).
- **Vale para qualquer arquivo**, não só Markdown (pedido do usuário): título é a linha com até três espaços antes, de um a seis `#` e um espaço, fora de blocos de código (as mesmas regras das cores do Markdown). Títulos vazios ficam de fora. No Markdown, o texto aparece sem a formatação (`**Cuidados**` vira "Cuidados"), como na visão formatada; nos outros, como foi escrito. O recuo de cada linha conta a partir do menor nível do arquivo.
- **Leitura:** só com o sumário à mostra. Lê o texto do Scintilla sem copiar (`editor::with_bytes`). Ao digitar, relê 300 ms depois da última mudança (`READ_TIMER`); outra aba, ou a mesma aba mudando de tipo, relê na hora (`tab_changed`, chamado por `update_title`). As linhas são contadas como o Scintilla conta, inclusive "\r" sozinho.
- **Seção atual** (destacada, como no Notion): no editor, a do cursor, se ele está à vista, senão a da primeira linha visível; recalculada junto com a barra de status (`STATUS_TIMER`, depois de `SCN_UPDATEUI`). Na visão formatada, a do texto perto do topo, recalculada 120 ms depois de ela rolar (`FOLLOW_TIMER`: `EN_VSCROLL` pela barra e pela roda, e as teclas e a roda vistas no loop de mensagens). A linha da seção atual é rolada para dentro do sumário.
- **Clique num título:** no editor, põe o cursor no começo da linha e a leva ao topo. Na visão formatada, rola até o parágrafo do título: `outline::locate` procura, em ordem, o próximo parágrafo do RichEdit com o mesmo texto do título; se não achar (um título com link, por exemplo), usa a proporção da linha no texto. O título clicado continua marcado enquanto a rolagem não muda (`CLICKED`), porque perto do fim do arquivo o texto não chega a subir até ele.
- Cada título mostra à direita, apagado, o número da linha em que está, que o recuo e o tamanho do título não deslocam. Quando os títulos não cabem, uma barra de rolagem desenhada por nós aparece na direita, abaixo do título da seção (`scroll_bar`): o marcador tem a altura da proporção à mostra, engrossa e clareia sob o mouse, pode ser arrastado, e um clique no trilho rola uma página. A roda também rola. Sem títulos, mostra um aviso. Dica ao passar o mouse com o título inteiro e a linha (`win::hover_tip`).

**Barra de abas**
- A roda do mouse só rola a barra, sem trocar de aba (pedido do usuário). A ativa pode sair de vista; trocar de aba ou redimensionar a janela a traz de volta.
- A rolagem é em pixels e animada: `SCROLL` é a posição do quadro atual e `TARGET`, a de destino. O timer da animação só roda enquanto há movimento.
- Quando as abas não cabem, surge embaixo delas uma faixa com o marcador de rolagem, que pode ser arrastado. Ela muda a altura da barra, e `layout` precisa rodar quando a quantidade de abas ou de grupos muda, ou quando um grupo abre ou recolhe.
- As posições não são mais `índice × largura`: `arrange` monta a lista do que está na barra (abas e pílulas, com posição e largura) e os contornos dos grupos. Desenho, clique, rolagem e arrasto usam essa lista.
- **Dica ao passar o mouse** (`tabs::set_tip`): na aba, o caminho completo (ou o nome, sem arquivo); na pílula, o texto dela; no nome do grupo, o nome. Vale para qualquer texto que pode não caber. Some ao apertar um botão e durante o arrasto.

**Grupos de abas** (`tabs`, seção "Grupos")
- Um grupo tem nome, cor, um estado (expandido ou recolhido) e pode ser favorito (ver Barra lateral e favoritos). Cada `Tab` guarda o grupo a que pertence. A ordem dos grupos é a das abas deles; não há uma segunda ordem guardada.
- **As abas de um grupo ficam sempre juntas na lista.** Toda mudança na ordem ou nos grupos passa por `rearrange`, que junta as abas de cada grupo logo depois da primeira, mantém a aba ativa pelo `id` e apaga os grupos que ficaram sem abas.
- **Na barra:** com algum grupo, surge em cima das abas uma linha para os nomes. O grupo expandido tem um contorno da cor dele, que engloba o nome e as abas. O recolhido vira uma pílula com o nome e a quantidade de abas.
- **Clique** no nome ou na pílula expande ou recolhe. **Botão direito** na aba: novo grupo com ela (pede o nome), mover para outro grupo, tirar do grupo, mover para outra janela (ver "Sessão e várias janelas"). No nome ou na pílula: expandir ou recolher, renomear, cor, nova aba no grupo, desagrupar, fechar o grupo (pergunta sobre as abas não salvas e para no "Cancelar").
- **A aba ativa nunca fica escondida:** recolher o grupo dela, ou pôr a aba num grupo recolhido, ativa a aba visível mais próxima. Ativar uma aba de um grupo recolhido (Ctrl+Shift+T, abrir um arquivo que já estava aberto) expande o grupo. Ctrl+Tab pula as abas escondidas.
- **Arrastar uma aba** (`tab_step`): troca com a vizinha quando a borda da frente passa do meio dela. Pelo centro da aba: sai do grupo ao cruzar o contorno, entra num grupo ao chegar no contorno dele e passa por uma pílula depois do meio dela. Antes do meio, a pílula ganha um anel, e soltar a aba ali a põe no grupo.
- **Arrastar um grupo** (`group_step`) pelo nome ou pela pílula leva o grupo inteiro para o outro lado da vizinha (aba, grupo ou pílula). A única aba de um grupo também leva o grupo, para que um arrasto não desfaça o grupo e perca nome e cor; para tirá-la, use o menu.
- Cada passo do arrasto refaz a barra, e um salto grande do mouse dá vários passos seguidos.

**Markdown** (`tabs`, `highlight`, `preview`)
- Uma aba é Markdown pela extensão do arquivo (`markdown::is_markdown`). Aba sem arquivo só é se foi criada como Markdown (`Tab::markdown`, guardado no banco): botão direito no "+" ou Arquivo > Novo arquivo .md. Ela se chama "Sem título.md", e salvar sugere `.md`. Depois de salva, vale a extensão escolhida.
- O nome das abas sem arquivo vem da primeira linha, sem o `#` de título.
- **Cores no editor:** o Scintilla não tem lexer; ele envia `SCN_STYLENEEDED` com o trecho a pintar, e `highlight::style_needed` pinta linha a linha. Cada linha guarda (`SCI_SETLINESTATE`) se termina dentro de um bloco de código. Os editores de Markdown são marcados por uma propriedade da janela.
- **Visão formatada:** cada aba guarda `preview`, também no banco. Há um só RichEdit por janela, criado no primeiro uso. Ao mostrar uma aba formatada, o texto do editor vira RTF (`markdown::to_rtf`) e o editor é escondido. A visão abre na mesma proporção do texto em que o editor estava.
- A visão é refeita quando o texto muda sem digitação (recarga do disco, desfazer pelo menu), ao trocar tema ou zoom, e 150 ms depois de a janela parar de mudar de largura.
- Alternam a visão: Ctrl+Shift+V, Exibir > Visão formatada e o ícone ao lado do "×" nas abas de Markdown. Salvar com outra extensão volta a aba para o código.
- **Links:** endereços da web abrem no navegador; caminhos relativos à pasta do arquivo abrem numa aba. Nada é executado.
- **Barra de formatação** (`toolbar`): fica entre as abas e a barra de busca, sempre à mostra (pedido do usuário), para a janela não pular ao trocar de aba; `layout` soma a altura dela. Fora do Markdown, todos os botões ficam desabilitados, inclusive o "Visualizar", menos o do sumário, na ponta direita, que vale para qualquer arquivo. Cada botão é um comando `MD_*`, igual ao do menu Formatar > Markdown e dos atalhos (Ctrl+B, Ctrl+I, Ctrl+U, Ctrl+K).
- **Formatar** (`win::format_markdown`): pega as linhas inteiras da seleção principal, `markup::apply` devolve o novo texto e a nova seleção, e o editor troca as linhas num só passo de desfazer. Repetir a ação desfaz a formatação (negrito em texto já negrito tira os `**`).
- **Sublinhado** não existe no Markdown: vira `<u>`, que a visão formatada mostra sublinhado. Ctrl+U sublinha no Markdown e desfaz o último cursor nos outros arquivos (`CTRL_U`).
- A barra é desenhada por nós, como a de abas. As dicas são um tooltip do Windows (comctl32, carregada só quando uma aba de Markdown aparece pela primeira vez ou quando o mouse chega ao botão do sumário).

**Imagens no texto** (`images`, `image`, `editor`, `viewer`)
- Uma imagem é guardada como no Markdown, `![título](caminho)`, nos `.md` e também nos `.txt` (escolha do usuário). Só caminhos de arquivo viram selo; imagens da web continuam links.
- **Selo:** o editor mostra a referência como um ícone e o título sobre um fundo colorido. O `!` é um estilo invisível que aparece como o ícone; o `[` e o `](caminho)`, um estilo invisível que aparece como um espaço (`highlight::define_badge`). Nos Markdown, `markdown::style_line` pinta os selos fora do código; nos outros arquivos, `style_plain` só pinta os selos.
- **Selo como bloco:** o Scintilla protege texto invisível. O cursor pula o escondido, e apagar ou substituir uma seleção que o contenha não acontece, sem aviso. Por isso, no loop de mensagens, `editor::badge_key` faz Backspace e Delete encostados no selo o apagarem inteiro, e estende para o selo inteiro uma seleção que pegue parte dele, revelando os estilos só durante a tecla. Recortar, colar e excluir pelo menu passam por `around_badges`. Tudo entra no desfazer comum: Ctrl+Z traz o selo de volta. O título é texto comum e pode ser editado pelo teclado.
- **Entrada:** arrastar imagens para o editor (`drop`, no ponto onde caem), colar (Ctrl+V, Shift+Insert ou Editar > Colar) e Editar > Inserir imagem. A imagem é copiada para a pasta `imagens`, ao lado do arquivo, e o caminho fica relativo. A mesma imagem não é copiada duas vezes; nomes repetidos ganham " (2)".
- **Colar:** com texto na área de transferência, cola o texto (o Word põe texto e imagem). Senão, um print ou imagem copiada vira um PNG (`imagem-data-hora.png`, título "Imagem colada"), e arquivos de imagem copiados no Explorer são copiados como se arrastados.
- **Aba sem arquivo:** as imagens vão para `imagens` na pasta do app, com caminho absoluto. Ao salvar, `image::bring_along` as copia para junto do arquivo e reescreve os caminhos; faz o mesmo com as relativas quando o arquivo é salvo em outra pasta. A reescrita entra no desfazer.
- **Clique** no selo abre o visualizador (`viewer`): uma janela que cobre o editor (ou a visão formatada, quando o clique é num link de imagem nela), com a imagem ajustada à janela, zoom pela roda em torno do mouse, arrastar para mover, duplo clique para 100% e Esc ou clique fora para fechar. Qualquer comando e a troca de aba o fecham.
- **Miniatura:** parar o mouse 0,4 s sobre um selo (`SCN_DWELLSTART`) mostra a imagem reduzida logo abaixo, numa janela que não toma o foco. Mover o mouse ou digitar a esconde. A última miniatura fica guardada.
- O GDI+ (`picture`) só é carregado quando uma imagem é aberta, colada ou mostrada.

**Números de linha, prévia da fonte e contador da busca**
- Números de linha: margem 0 do Scintilla, ligada por padrão (Exibir > Números de linha, configuração `line_numbers`). A largura acompanha os dígitos da última linha (no mínimo 3), recalculada em `WM_TEXT_CHANGED`, `update_title` e `theme::style_text` (fonte, zoom e tema).
- Prévia da fonte: com Formatar > Fonte aberto, trocar o nome, o estilo ou o tamanho já aplica a fonte a todas as abas (`font_preview`, gancho do `ChooseFontW`). Cancelar volta à anterior. O tamanho vem do texto da caixa de tamanho, porque o `LOGFONT` do diálogo só tem a altura em pixels, e a conversão de volta arredondaria (11 viraria 10,5).
- Contador da busca: depois de cada busca que acha algo, `Query::count` percorre o texto e mostra "3 de 12" no campo de resultado da barra. Para em 10.000 ocorrências ("mais de 10000"), para não pesar em arquivos enormes.

**Teclado** (loop em `win::run`)
- A ordem importa: teclas da barra de busca, roda sobre as abas, roda sobre a barra lateral, roda sobre o sumário, zoom com a roda, atalhos do app e, por fim, Tab entre os controles da barra.

**Salvar** (`win::save`)
1. Compara o `Stamp` (data e tamanho) com o do disco; se mudou, pergunta antes de sobrescrever.
2. Se o texto não couber em ANSI, oferece UTF-8.
3. Grava no próprio arquivo e atualiza o banco em seguida.

**Aviso de versão nova** (`update` e `win::update`)
- Ao abrir, `start` mostra o aviso guardado da última consulta, se ela achou uma versão mais nova que a do `.exe`, e agenda `UPDATE_TIMER` para 5 s depois. Se a última consulta foi há mais de um dia (configuração `update_checked`), consulta de novo.
- A consulta roda numa thread à parte (`fetch`, pelo WinHTTP), lê `tag_name` de `releases/latest` na API do GitHub e devolve o resultado à janela por `WM_UPDATE_CHECKED`. Só ela sai da thread principal: não toca em Scintilla nem no banco.
- Havendo versão nova, aparece o item "Nova versão: X" no canto direito da barra de menus (`MF_RIGHTJUSTIFY`, sem submenu), que abre a página do app. Uma consulta sem novidade tira o item.
- Ajuda > Procurar atualizações agora consulta na hora e sempre responde. Ajuda > Avisar sobre novas versões (`update_check`, ligado por padrão) desliga as consultas automáticas e tira o item. As três configurações são gravadas na hora, porque valem para todas as janelas.
- Nada é baixado nem instalado: quem atualiza é a pessoa, pelo instalador.

**Fechar a janela** (`win::close_window`)
- **Última janela:** grava tudo no banco e fecha sem perguntar.
- **Há outra aberta, ou o banco falhou:** pergunta sobre cada aba não salva e descarta a sessão desta janela.
- **Desligamento do Windows:** sempre tenta gravar no banco, seja qual for a janela.

## Sessão e várias janelas

- Cada janela tem uma linha em `windows` e segura um mutex com esse número. Mutex inexistente significa janela morta, e a próxima que abrir herda as abas dela.
- O mutex é criado dentro da transação que registra a janela. Assim, nenhum outro processo a vê como morta.
- O ID de uma aba é `janela << 20` mais um contador, para não colidir entre processos.
- `tabs.content` só tem valor quando há alterações não salvas. Se for `NULL`, o texto vem do arquivo.
- `Store::save` apaga as abas da janela que não estão no `Arrangement` recebido e regrava todos os grupos dela (tabela `groups`; o grupo de cada aba fica em `tabs.group_id`). Grupos são herdados junto com as abas de janelas mortas. Uma aba fechada e reaberta com Ctrl+Shift+T volta ao grupo, se ele ainda existir.

**Mandar abas para outra janela** (`tabs::send_away`, `tabs::adopt`)
- Botão direito na aba > Mover para outra janela > uma das janelas abertas (pelo título) ou Nova janela; sem outra janela aberta, o item é "Mover para nova janela". Arrastar a aba e soltá-la sobre outra janela do app (`window_under_mouse`) também a manda para lá; enquanto ela está sobre outra janela, uma dica junto ao mouse diz "Mover para:" e o título dela (`drop_hint`, uma dica de rastreio, `TTF_TRACK`, que segue o cursor mesmo fora da janela).
- A aba vai inteira por `WM_COPYDATA` (`SavedTab::to_message`, em `store.rs`, com teste): arquivo, formato, posição do cursor, visão formatada e, se houver alterações não salvas, o texto. Não vão o grupo nem o histórico de desfazer. A janela que recebe dá um número novo à aba, põe no fim da barra, ativa, vem para a frente e grava no banco na hora, porque a outra já a esqueceu. Uma aba vazia e sem arquivo à mostra dá lugar a ela.
- Só depois da resposta da outra janela a aba sai desta, sem perguntar nada (o texto foi junto) e sem ir para as reabríveis do Ctrl+Shift+T. Era a única aba: a janela fecha.
- Recusas, com aviso: a outra janela está com um diálogo aberto, não respondeu, ou já tem o mesmo arquivo aberto e a aba enviada tem alterações não salvas (seriam duas abas do mesmo arquivo). Sem alterações, a outra janela só ativa a aba que já tinha.
- **Nova janela** (`session::new_window`): inicia o `.exe` sem argumentos, espera o processo ficar ocioso (`WaitForInputIdle`) e procura a janela dele, até 5 s.
- **Fila de entrada** (`session::receive`, `open_received`): o que chega fica em `INCOMING` e é aberto por `WM_RECEIVED`, depois de responder ao outro processo. Com um diálogo aberto (janela desabilitada), um caminho espera, e `WM_ENABLE` o abre quando o diálogo fecha; uma aba é recusada, para não ficar só na memória desta janela.

## Regras que não podem ser quebradas

1. **Nunca perder texto do usuário.** Na dúvida, perguntar ou recusar.
   - Arquivo binário é recusado.
   - Se a leitura das abas falhar, o banco é desligado naquela janela, porque gravar apagaria as que não foram lidas.
2. **Não segurar um `borrow` ao chamar a API do Windows.** `SendMessage` e caixas de mensagem reentram no `wndproc`, e o `RefCell` entraria em pânico. Copie o que precisa, solte e só então chame. Vale também dentro de `tabs::with`.
3. **Sempre existe ao menos uma aba** depois da abertura. `tabs::with` depende disso.
4. **'\n' fora do editor, "\r\n" dentro.** `editor.rs` converte nas bordas. Posições são em bytes UTF-8 do texto interno.
5. **Não guardar índice de aba através de uma caixa de mensagem.** Use o `id`, como em `tabs::activate`.
6. **Não altere o texto ao tratar `SCN_MODIFIED`.** O Scintilla está no meio da mudança; deixe para `WM_TEXT_CHANGED`.
7. **Formatação vale para todas as abas.** Fonte, zoom, quebra e tema percorrem `tabs::edits()`, e `create_editor` aplica o mesmo às novas. A visão formatada acompanha por `preview::restyle`.
8. **A visão formatada é só leitura.** Com ela à mostra, comandos que alteram o texto (desfazer, colar, data, linhas, cursores, formatação do Markdown) não fazem nada, porque mexeriam no editor escondido. Buscar e ir para linha voltam para o código antes.
9. **Selos de imagem são protegidos no editor.** Comando novo que apague ou substitua a seleção pelas mensagens do Scintilla (`SCI_CLEAR`, `SCI_REPLACESEL`, `SCI_PASTE`...) precisa passar por `editor::around_badges`, senão não faz nada quando a seleção pega um selo. Trocas pelo alvo (`SCI_REPLACETARGET`) e `SCI_DELETERANGE` não são bloqueadas.
