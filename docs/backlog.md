# Backlog

Nada aqui está aprovado só por estar na lista: confirme com o usuário antes de começar.

## Pendente

Pedido pelo usuário para registrar e fazer depois:

- **Instalação de verdade.** Hoje o app roda de `target/release`, e um `cargo clean` apagaria o `.exe` em uso. Copiar para uma pasta fixa, com atalho no Menu Iniciar e a opção de abrir `.txt` com ele.

- **Atalhos de edição do VS Code** (selecionar ocorrências iguais com Ctrl+D, mover linha etc.). Proposta em avaliação com o usuário: trocar o RichEdit pelo Scintilla, que já traz vários cursores. O RichEdit só aceita um cursor.

## A conferir

Implementado, mas nunca testado no app real:

- Janelas de abrir, salvar como, fonte, imprimir e configurar página.
- Na barra de abas: "×", botão do meio e rolagem com touchpad.
- Arrastar arquivos a partir do Explorer (há teste automático simulando) e arrastar texto dentro do editor.
- Menu de arquivos recentes e nome sugerido ao salvar uma aba sem arquivo.
- Atalhos da barra de busca: Alt+C, Alt+W, Shift+Enter, Ctrl+Enter e Tab.
- Atalhos de teclado, menu do botão direito e zoom com Ctrl + roda.
- Monitores com escalas diferentes e modo de alto contraste.
- Desligar o Windows com o app aberto.

## Limitações conhecidas

- No tema escuro, avisos e diálogos (abrir, fonte, imprimir, ir para linha) continuam claros.
- Mudanças no disco só são notadas na aba ativa, e nunca em pastas de rede (nesse caso, o aviso vem ao salvar).
- Uma aba inativa cujo arquivo foi excluído só vira rascunho quando for ativada.
- O histórico de desfazer se perde ao fechar a aba ou o app; o texto volta, os passos não.
- Abas fechadas só podem ser reabertas enquanto a janela estiver aberta.
- "ANSI" é sempre Windows-1252, mesmo em Windows de outro idioma.
- UTF-16 sem BOM costuma ser recusado como binário.
- Arquivos com fim de linha misto são uniformizados ao salvar (a barra de status avisa).
- Programas que esperam o editor fechar (como o `git commit`) não funcionam se já houver uma janela aberta: o arquivo vira aba e o processo termina na hora.
- As margens e a impressora escolhidas não são lembradas ao fechar.
- As barras de abas e de status não são lidas por leitores de tela.

## Ideias

**Abas**
- Destaque ao passar o mouse e dica com o caminho completo.

**Notas**
- Busca em todas as notas, inclusive as fechadas.
- Histórico de versões.
- Atalho global para uma nota rápida.

**Interface**
- Diálogos no tema escuro.
- Contador de ocorrências na barra de busca.
- Opção de começar sem restaurar a sessão.

**Distribuição**
- Informações de versão no `.exe`.

**Plataformas**
- Linux e Mac: cada um precisa de interface própria sobre `document` e `store`.

**Desempenho**
- Processo em segundo plano, para abertura instantânea.
- Abertura mais rápida de arquivos grandes.
