# Backlog

Nada aqui está aprovado só por estar na lista: confirme com o usuário antes de começar.

## Pendente

**Publicação** (plano aprovado pelo usuário em dezembro de 2026; o repositório vai ficar público, com o instalador baixado numa página estática). Feito: licença MIT e avisos de terceiros, metadados no `Cargo.toml`, README para quem chega, histórico reescrito sem o e-mail do usuário (agora o noreply do GitHub), instalador Inno Setup, versão 1.0.0 no `.exe`, menu Ajuda (Site do projeto, Sobre), aviso com `erro.log` quando o app falha, workflows de CI, Release e Pages, a página em `site/` (no mesmo molde da do yt-dlp-ui, outro projeto do usuário) com captura de tela, a Release v1.0.0, modelos de issue e `CONTRIBUTING.md`. As notas de cada versão são geradas pelo GitHub a partir dos commits, no lugar de um `CHANGELOG.md`. Falta:

- **Assinatura digital gratuita** (avaliada em dezembro de 2026; o usuário deixou para depois). Dois caminhos, ambos começando por um cadastro do usuário: (1) **Microsoft Store**, conta individual gratuita desde setembro de 2025; um pacote MSIX enviado à Store é assinado pela Microsoft, não tem aviso do SmartScreen e a Store faz as atualizações sozinha (resolveria também a atualização automática). Trabalho: empacotar como MSIX (tipos de arquivo no manifesto), gerar no CI e passar pela revisão a cada versão; os dados de um app da Store ficam numa pasta própria, então quem trocar o instalador pela Store começa sem as abas. Não assina o instalador do GitHub. (2) **SignPath Foundation**, grátis para código aberto: assina no CI o `.exe` e o instalador, com a fundação como editora (não o nome do usuário); exige pedido aprovado por eles, autenticação em dois fatores, uma página de política de assinatura no site e não ter componentes fechados. O aviso só some de vez com reputação, mas o certificado deles já tem. Recomendado: a Store primeiro, depois o SignPath. Pagos: Azure Artifact Signing (pessoa física só nos EUA e no Canadá) e certificado OV (US$ 150 a 300 por ano).
- **Atualização automática** (pendência futura, registrada a pedido do usuário em dezembro de 2026). O aviso de versão nova já existe; falta um "Atualizar agora" (no item da barra de menus ou na resposta de Ajuda > Procurar atualizações) que baixe o `BetterNotepad-Setup.exe` da última Release para a pasta temporária e o rode em modo silencioso: o instalador já atualiza com o app aberto. Cuidados: o arquivo não é assinado, então a confiança vem só do HTTPS do GitHub (conferir o tamanho anunciado pela API, e o hash se a Release passar a publicá-lo); tratar falha e interrupção do download; avisar que as outras janelas continuam na versão antiga até reabrir. Decidir com o usuário se a instalação pede confirmação ou acontece sozinha ao fechar o app.
- Depois do lançamento: o teste do amigo do usuário (o primeiro fora da máquina dele, talvez no Windows 10), pacote no winget (um pull request no repositório da Microsoft, em nome do usuário) e tradução da interface para o inglês (adiada pelo usuário).

## A conferir

Implementado, mas nunca testado no app real:

- Instalador: as telas, com o mouse; desinstalar pelas Configurações; a recusa de desinstalar com o app aberto; o aviso do SmartScreen numa máquina que baixou o arquivo; o instalador num Windows 10. Foram vistos, na variante de teste em modo silencioso: o registro gravado (as 28 extensões), atalho, entrada em Aplicativos instalados, a atualização com o app aberto (o app continuou rodando e a cópia antiga foi apagada na instalação seguinte) e a desinstalação removendo pasta, chaves e atalho. Pelo usuário, com o script antigo: abrir um `.txt` com duplo clique e o atalho do Menu Iniciar.
- Diálogos no tema escuro: o de nome do grupo, o de imprimir (no Windows 11 ele abriu fora do alcance do script, talvez o diálogo novo do sistema) e uma mensagem aberta de dentro de outro diálogo (o aviso de linha inválida no ir para linha). Foram vistos, em capturas com o tema escuro: a mensagem do Sobre (com a faixa dos botões), ir para linha, fonte (lista de fontes redesenhada, cada nome na própria fonte) e configurar página (molduras redesenhadas). Abrir e salvar já saíam escuros.
- Prévia da fonte: trocar a fonte com o mouse e digitar um tamanho na caixa. Foi visto numa janela de teste, com a seleção trocada por script: o texto passando para Times New Roman 20 com o diálogo aberto e voltando à fonte anterior no Cancelar.
- Sumário: o clique de verdade com o mouse, a barra de rolagem com o mouse de verdade (vistos por mensagens de mouse enviadas ao app: o marcador arrastado e o clique no trilho), a dica e o destaque ao passar o mouse, arrastar a borda, a roda sobre ele, Ctrl+Shift+O pelo teclado, rolar a visão formatada pelo teclado e o tema claro. Foram vistos, numa janela de teste no tema escuro, por comandos e cliques enviados ao app: o botão ligando o sumário, os títulos de um `.md` (sem o do bloco de código e sem os `**`) e de um `.txt`, o clique levando o título ao topo no código e na visão formatada, a seção atual destacada e um título digitado aparecendo na lista.
- Números de linha e contador da busca: vistos numa janela de teste no tema escuro ("3 de 13" depois de dois Enter); faltam o tema claro, o zoom e desligar pelo menu com o mouse.
- Aviso de versão nova: clicar no item da barra de menus com o mouse de verdade e a aparência no tema claro. Foram vistos, numa janela de teste: o item aparecendo à direita da barra (tema escuro) a partir do banco, a consulta automática de verdade ao GitHub tirando-o e gravando a data e a versão, Procurar atualizações agora respondendo "Você já está na versão mais recente (1.0.0)" e Avisar sobre novas versões desligando.
- Aviso de erro (`report_panics`): nunca disparado; não há como provocar um pânico sem mudar o código. O "Sobre" foi visto, por comando enviado ao app.
- Arrastar na barra lateral com o mouse de verdade (a linha e o contorno que mostram onde o item cai), manter a aba no grupo com Ctrl e soltar num grupo fechado na lista. Foram vistos, por mensagens de mouse enviadas à barra: arquivos e abas de grupo trocando de lugar, um grupo indo para o topo, uma aba indo do grupo para os arquivos e um arquivo indo para dentro de outro grupo, com tudo gravado no banco.
- Dicas ao passar o mouse nas linhas da barra lateral (favoritos, grupos e pastas fixadas) e na pílula e no nome dos grupos de abas. Foram vistas, com o cursor movido por script numa janela de teste: a dica com o caminho completo numa aba e a do botão "Selecionar pasta".
- Pastas fixadas: os menus de botão direito (desafixar, fixar uma subpasta), recolher a seção e soltar um arquivo da árvore num grupo. Foram vistos, com cliques e o diálogo operados por script: a pasta antiga do banco virando a primeira fixada, o diálogo abrindo dentro da pasta do botão, um arquivo escolhido abrindo numa aba, "Selecionar pasta" fixando uma segunda pasta (aberta, sem abrir a mesma pasta dentro da primeira), abrir uma pasta e um arquivo na árvore e um arquivo arrastado da árvore virando favorito.
- Grupos favoritos fechados: Fechar o grupo pelo menu (todas as abas guardadas), o menu de botão direito do grupo fechado e o aviso de arquivos que sumiram. Foram vistos, por comandos enviados ao app: fechar as duas abas de um grupo favorito, o grupo aparecendo como fechado e o clique que o reabre com as abas.
- Grupos favoritos: o item do menu do grupo, abrir e fechar o grupo na barra lateral com o mouse, clicar numa aba do grupo e o menu do grupo na barra lateral. Foram vistos, com o grupo criado direto no banco de teste: a estrela no contorno e na pílula, o grupo aberto com as abas e a aba ativa destacada nos dois lugares.

- Janelas de abrir, salvar como, fonte, imprimir e configurar página.
- Na barra de abas: "×", botão do meio e rolagem com touchpad.
- Arrastar arquivos a partir do Explorer (há teste automático simulando) e arrastar texto dentro do editor.
- Menu de arquivos recentes e nome sugerido ao salvar uma aba sem arquivo.
- Atalhos da barra de busca: Alt+C, Alt+W, Shift+Enter, Ctrl+Enter e Tab.
- Vários cursores e comandos de linha pelo teclado (as funções têm teste automático), Alt + arrastar para seleção em coluna e Ctrl + clique para novo cursor.
- Digitação por IME (japonês, chinês) e painel de emojis.
- Atalhos de teclado, menu do botão direito e zoom com Ctrl + roda.
- Monitores com escalas diferentes e modo de alto contraste.
- Markdown: menu do botão direito no "+" com o mouse de verdade; Ctrl+B, Ctrl+I, Ctrl+U e Ctrl+K pelo teclado, dicas e destaque dos botões da barra ao passar o mouse; clique de verdade no ícone da aba, Ctrl+Shift+V pelo teclado, link abrindo no navegador e arrastar arquivo sobre a visão formatada. Testados só por comandos enviados ao app; o clique em link para outro `.md` foi testado.
- Desligar o Windows com o app aberto.
- Botão "Abrir pasta" da barra do caminho e Arquivo > Abrir pasta do arquivo (abririam o Explorer na tela do usuário; o desenho da barra foi visto).
- Grupos de abas: arrastar com o mouse de verdade (testado com mensagens enviadas ao app, inclusive soltar na pílula e arrastar o grupo) e os menus abertos com o mouse (testados pelo teclado). Recolher, expandir, cores, diálogo de nome, Ctrl+Tab e a gravação no banco foram vistos funcionando.
- Imagens no texto: colar (print, imagem copiada do navegador, arquivo copiado no Explorer), para não mexer na área de transferência do usuário; a miniatura ao parar o mouse (criada no tamanho certo, mas some sem o mouse de verdade); arrastar uma imagem do Explorer (há teste automático simulando); Editar > Inserir imagem; salvar uma aba sem arquivo ou em outra pasta levando as imagens (testado sem janela, com arquivos de verdade); arrastar para mover e duplo clique no visualizador. Selos em `.md` e `.txt`, clique abrindo o visualizador, zoom pela roda, Esc, Backspace apagando o selo inteiro e Desfazer trazendo-o de volta foram vistos funcionando, por mensagens enviadas ao app.

- Mandar abas para outra janela: arrastar com o mouse de verdade e o menu com várias janelas abertas. Foram vistos, com a outra janela posta sob o cursor e o arrasto simulado por mensagens: a dica "Mover para: Sem título" junto ao mouse e a aba indo para lá ao soltar. Também foram vistos, em janelas de teste, pelo menu aberto por teclado: uma aba com alteração não salva indo para outra janela com o texto e o cursor, tomando o lugar da aba vazia de lá e fechando a janela de origem; Mover para nova janela; e um arquivo pedido por outro processo, com o diálogo de selecionar pasta aberto, abrindo na mesma janela quando o diálogo fechou.

## Limitações conhecidas

- Um grupo favorito aberto só aparece na janela dele; fechado, aparece em todas. Desfeito, deixa de ser favorito.
- Uma janela em segundo plano só vê favoritos mudados por outra quando volta a ser ativada.
- As pastas fixadas não acompanham o disco: arquivos criados ou apagados (inclusive por Salvar como) só aparecem ao voltar para a janela, ao reabrir a pasta na árvore ou em Atualizar. Uma pasta enorme aberta é lida toda de uma vez. As pastas fixadas não mudam de ordem.
- Sem atualização automática: o app só muda quando o instalador de uma versão nova roda. O `.exe` e o instalador não são assinados: o Windows avisa na primeira execução.
- A pasta dos dados (`%LOCALAPPDATA%\BetterNotepad`) fica depois de desinstalar.

- **Diálogos no tema escuro:** o "Exemplo" do diálogo de fonte continua claro; rótulos desabilitados (como "Origem:" em Configurar página) aparecem em relevo; opções e caixas de seleção têm o desenho clássico, sem tema. O contador da busca não se atualiza sozinho quando o texto muda; só na próxima busca.
- Mudanças no disco só são notadas na aba ativa, e nunca em pastas de rede (nesse caso, o aviso vem ao salvar).
- Uma aba inativa cujo arquivo foi excluído só vira rascunho quando for ativada.
- O histórico de desfazer se perde ao fechar a aba ou o app; o texto volta, os passos não.
- Abas fechadas só podem ser reabertas enquanto a janela estiver aberta.
- Aba mandada para outra janela perde o histórico de desfazer e o grupo, e vai sozinha: não dá para mandar um grupo inteiro de uma vez.
- "ANSI" é sempre Windows-1252, mesmo em Windows de outro idioma.
- Emojis aparecem em preto e branco.
- Editar texto da direita para a esquerda (hebraico, árabe) é limitado no Scintilla com GDI.
- UTF-16 sem BOM costuma ser recusado como binário.
- Arquivos com fim de linha misto são uniformizados ao salvar (a barra de status avisa).
- Programas que esperam o editor fechar (como o `git commit`) não funcionam se já houver uma janela aberta: o arquivo vira aba e o processo termina na hora.
- As margens e a impressora escolhidas não são lembradas ao fechar.
- As barras de abas e de status não são lidas por leitores de tela.
- **Markdown formatado:**
  - Imagens aparecem como link `[descrição]`; o clique abre o visualizador. Notas de rodapé e HTML aparecem como texto.
  - Só a citação mais interna tem a barra lateral.
  - Localizar e ir para linha voltam para o código; não há busca na visão formatada.
  - Imprimir uma aba formatada imprime o código.
  - A posição ao alternar é aproximada (proporção do texto), e só vale do código para o formatado.
  - Arquivos grandes demoram para formatar (ver [notas.md](notas.md#richedit-visão-formatada)).
- **Barra de formatação do Markdown:**
  - Age só na seleção principal; com vários cursores, os outros são descartados.
  - Não há tamanho de letra, fonte, cor nem alinhamento: o Markdown não tem.
  - Em janelas estreitas, os botões da direita ficam escondidos atrás do "Visualizar" e do botão do sumário.
- **Sumário:**
  - Só títulos com `#`; os sublinhados com `===` ou `---` não entram.
  - Na visão formatada, o título é achado pelo texto: um título com link ou imagem pode não ser achado, e o clique usa a proporção do texto. Um parágrafo comum idêntico a um título que vem antes dele confundiria a posição.
  - Fora do Markdown, uma linha de código que comece com `# ` (comentário de Python, por exemplo) vira título.
- **Grupos de abas:**
  - Não há atalhos de teclado para eles (decisão do usuário).
  - A única aba de um grupo não sai dele por arrasto, só pelo menu.
  - O contorno arredondado é desenhado por GDI, sem suavização.
- **Imagens no texto:**
  - Clicar no selo, inclusive no título, abre a imagem: para editar o título, use o teclado.
  - Um selo cuja imagem não existe tem a mesma aparência; o clique e a miniatura avisam.
  - WebP e HEIC não abrem (o GDI+ não lê); mesmo assim são copiados e viram selo.
  - Copiar um selo para um arquivo de outra pasta quebra o caminho relativo.
  - Apagar o selo não apaga o arquivo da imagem, e as imagens na pasta do app nunca são apagadas.
  - Com vários cursores, Backspace e Delete encostados num selo não fazem nada.
  - Imprimir mostra a referência `![título](caminho)`.
- **Cores do Markdown no editor:** títulos sublinhados com `===` ou `---` não são coloridos (só a linha de baixo), nem blocos de código feitos só com recuo.

## Ideias

**Abas**
- Destaque ao passar o mouse.

**Notas**
- Busca em todas as notas, inclusive as fechadas.
- Histórico de versões.
- Atalho global para uma nota rápida.

**Interface**
- Busca dentro da visão formatada do Markdown, e imagens nela.
- Arquivos `.rtf` com texto rico de verdade (negrito, tamanho, fonte, cor, alinhamento), com a mesma barra. Discutido com o usuário em dezembro de 2026; ficou para depois.
- Emojis coloridos, com DirectWrite; medir o custo antes.
- Opção de começar sem restaurar a sessão.

**Plataformas**
- Linux e Mac: cada um precisa de interface própria sobre `document`, `store` e `markdown`.

**Desempenho**
- Processo em segundo plano, para abertura instantânea.
