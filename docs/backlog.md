# Backlog

Nada aqui está aprovado só por estar na lista: confirme com o usuário antes de começar. As prioridades da etapa 4 virão do uso dele.

## A conferir

Implementado, mas nunca testado no app real:

- Janelas de abrir, salvar como, fonte, imprimir e configurar página.
- Cliques na barra de abas: trocar, "×", "+", botão do meio e roda.
- Atalhos de teclado, menu do botão direito e zoom com Ctrl + roda.
- Monitores com escalas diferentes e modo de alto contraste.
- Desligar o Windows com o app aberto.

## Limitações conhecidas

- No tema escuro, diálogos e avisos continuam claros.
- O arquivo aberto não é recarregado quando outro programa o altera; o aviso só aparece ao salvar.
- "ANSI" é sempre Windows-1252, mesmo em Windows de outro idioma.
- UTF-16 sem BOM costuma ser recusado como binário.
- Arquivos com fim de linha misto são uniformizados ao salvar (a barra de status avisa).
- Programas que esperam o editor fechar (como o `git commit`) não funcionam se já houver uma janela aberta: o arquivo vira aba e o processo termina na hora.
- As margens e a impressora escolhidas não são lembradas ao fechar.
- As barras de abas e de status não são lidas por leitores de tela.

## Ideias

**Abas**
- Arrastar para reordenar, destaque ao passar o mouse e dica com o caminho completo.
- Reabrir a última aba fechada.
- Usar a primeira linha do texto como nome das abas sem arquivo.

**Arquivos**
- Arrastar arquivos para a janela.
- Arquivos recentes.
- Recarregar quando o arquivo mudar no disco.

**Interface**
- Diálogos no tema escuro, ou uma barra de busca própria.
- Opção de começar sem restaurar a sessão.

**Distribuição**
- Instalador, ou ao menos uma pasta fixa fora de `target/`.
- Associação com `.txt`.
- Informações de versão no `.exe`.

**Plataformas**
- Linux e Mac: cada um precisa de interface própria sobre `document` e `store`.

**Desempenho**
- Processo em segundo plano, para abertura instantânea.
- Abertura mais rápida de arquivos grandes.
