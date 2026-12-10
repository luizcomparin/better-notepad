# Better Notepad

Substituto leve do Bloco de Notas para Windows 11, com abas (que podem ser agrupadas) e rascunhos que voltam ao reabrir, atalhos de edição do VS Code, Markdown com visão formatada, imagens no texto (arrastadas ou coladas, mostradas como um selo que abre a imagem) e barra lateral com os arquivos favoritos e pastas fixadas, navegáveis em árvore. Feito em Rust, com interface nativa e SQLite embutido.

Para instalar, ou atualizar depois de mudar o código (compila e copia para `%LOCALAPPDATA%\Programs\BetterNotepad`, cria o atalho no Menu Iniciar e registra o app no "Abrir com"):

    powershell -ExecutionPolicy Bypass -File instalar.ps1

Para torná-lo o leitor padrão de `.txt`: clique direito num `.txt` > Abrir com > Escolher outro aplicativo > Better Notepad > Sempre (ou Configurações > Aplicativos > Aplicativos padrão > Better Notepad). Para desinstalar, use Configurações > Aplicativos > Aplicativos instalados, ou rode o script com `-Desinstalar`. Os dados (abas, rascunhos) ficam em `%LOCALAPPDATA%\BetterNotepad` e não são apagados.

Sem instalar, `cargo build --release` gera `target/release/better-notepad.exe`, que roda direto.

Documentação de desenvolvimento: [docs/](docs/README.md).
